use crate::{Event, Mix, MixTrack, RecordingView, Session, Tracklist};
use anyhow::{Context, Result, ensure};
use engine::Command;
use engine::record::{RecordOptions, Recorder};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) struct Active {
    pub recorder: Recorder,
    pub tracklist: Tracklist,
    pub sample_rate: u32,
    pub title: String,
    pub free: Option<u64>,
    pub dir: PathBuf,
    /// What was recorded before the sound device changed.
    pub before: Option<Mix>,
}

impl Active {
    pub fn view(&self) -> RecordingView {
        RecordingView {
            paused: self.recorder.paused(),
            file: self.recorder.current_file(),
            bytes: self.recorder.bytes(),
            free: self.free,
            tracks: self.tracklist.entries.len(),
        }
    }
}

impl Session {
    /// Starts recording the master to `dir`, or to the folder from the settings.
    pub fn start_recording(&self, dir: Option<PathBuf>) -> Result<()> {
        self.record(dir, None)
    }

    fn record(&self, dir: Option<PathBuf>, before: Option<Mix>) -> Result<()> {
        let laptop = self.0.paths.music.join("Recordings");
        let (dir, format, rate) = {
            let st = self.state();
            ensure!(st.recording.is_none(), "already recording");
            let rate = st.output.status.as_ref().context("there is no sound output to record")?.sample_rate;
            let dir = dir.or_else(|| st.settings.record_dir.clone()).unwrap_or_else(|| laptop.clone());
            (dir, st.settings.record_format, rate)
        };
        std::fs::create_dir_all(&laptop).with_context(|| format!("cannot create {}", laptop.display()))?;
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let title = free_name(&dir, &cdj_export::now().format("%Y-%m-%d %H.%M Set").to_string());
        let (recorder, tap) = Recorder::start(RecordOptions {
            dir: dir.clone(),
            fallback: laptop,
            name: title.clone(),
            format,
            sample_rate: rate,
        })?;
        let free = rekordbox::free_space(&dir);
        self.send(Command::Record(Some(tap)));
        let view = {
            let mut st = self.state();
            let a = Active { recorder, tracklist: Tracklist::default(), sample_rate: rate, title, free, dir, before };
            let v = a.view();
            st.recording = Some(a);
            v
        };
        self.emit(Event::Recording { recording: Some(view) });
        Ok(())
    }

    pub fn toggle_record_pause(&self) {
        let st = self.state();
        let Some(r) = &st.recording else { return };
        r.recorder.pause(!r.recorder.paused());
        let v = r.view();
        drop(st);
        self.emit(Event::Recording { recording: Some(v) });
    }

    /// Stops recording, shows the playlist and writes the track list. Blocks until
    /// everything is on disk.
    pub fn finish_recording(&self) {
        self.stop_recording(|mix| self.show_mix(mix));
    }

    /// Keeps the playlist, so that it can be exported later too.
    fn show_mix(&self, mix: Mix) {
        if mix.tracks.is_empty() {
            return;
        }
        if let Err(e) = self.library().set_setting("last_mix", &mix) {
            self.error(format!("The playlist could not be kept: {e:#}"));
        }
        self.emit(Event::Mix { mix });
    }

    fn stop_recording(&self, playlist: impl FnOnce(Mix)) {
        let Some(a) = self.state().recording.take() else { return };
        self.send(Command::Record(None));
        // Let the audio thread let go of the queue before it is read to its end.
        self.wait(Duration::from_millis(60));
        self.emit(Event::Recording { recording: None });
        let Active { recorder, tracklist, sample_rate, title, dir, before, .. } = a;
        // Converting to FLAC takes a while; the playlist does not have to wait for it.
        let mix = Mix {
            title: title.clone(),
            dir: recorder.current_file().and_then(|f| f.parent().map(Path::to_path_buf)).unwrap_or(dir),
            seconds: recorder.seconds(),
            tracks: tracklist.entries.iter().map(|e| MixTrack::of(e, self.library())).collect(),
        };
        playlist(match before {
            Some(b) => b.join(mix),
            None => mix,
        });
        match recorder.stop() {
            Ok((files, problem)) => {
                if let Some(p) = problem {
                    self.notice(p);
                }
                let Some(last) = files.last() else { return self.error("The recording is empty.") };
                let dir = last.path.parent().unwrap_or(Path::new("")).to_path_buf();
                let sheet = tracklist.cue_sheet(&title, &files, sample_rate);
                let written = std::fs::write(dir.join(format!("{title}.cue")), sheet)
                    .and_then(|()| std::fs::write(dir.join(format!("{title}.txt")), tracklist.text()));
                let mut all: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
                all.extend(["cue", "txt"].map(|e| dir.join(format!("{title}.{e}"))));
                self.emit(Event::Recorded { files: all });
                match written {
                    // A page shows its recordings in a list; where they are means nothing to the user.
                    Ok(()) if cfg!(target_os = "wasi") => self.notice(format!("Recording finished: {title}")),
                    Ok(()) => self.notice(format!("Recording saved: {}", last.path.display())),
                    Err(e) => self.error(format!("The recording is saved, but its track list is not: {e}")),
                }
            }
            Err(e) => self.error(format!("Recording problem: {e:#}")),
        }
    }

    /// A new sound device may run at another rate; one file cannot hold both.
    pub(crate) fn recording_rate_changed(&self, rate: u32) {
        let dir = match &self.state().recording {
            Some(r) if r.sample_rate != rate => r.dir.clone(),
            _ => return,
        };
        let mut before = None;
        self.stop_recording(|mix| before = Some(mix));
        match self.record(Some(dir), before.clone()) {
            Ok(()) => self.notice("The sound device changed, so the recording continues in a new file."),
            Err(e) => {
                self.error(format!("Recording stopped: {e:#}"));
                if let Some(mix) = before {
                    self.show_mix(mix);
                }
            }
        }
    }
}

fn free_name(dir: &Path, base: &str) -> String {
    let taken = |n: &str| ["wav", "flac", "cue", "txt"].iter().any(|e| dir.join(format!("{n}.{e}")).exists());
    (1..).map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") }).find(|n| !taken(n)).expect("endless")
}
