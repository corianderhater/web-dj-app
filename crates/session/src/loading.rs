use crate::{Event, Loaded, Session};
use anyhow::{Context, Result, ensure};
use core_model::{Analysis, Cue, CueKind, Grid, GridSource, Waveform};
use engine::{Command, DECKS};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Loudness every track is brought to, in LUFS. Leaves headroom for two tracks at once.
const TARGET_LUFS: f32 = -11.0;

/// What is known about a track before analysing it.
pub(crate) struct Resolved {
    pub hash: String,
    pub path: PathBuf,
    pub stick: Option<PathBuf>,
    pub analysis: Option<Analysis>,
    pub waveform: Waveform,
    pub cues: Vec<Cue>,
}

/// What a deck does once its track is loaded.
#[derive(Clone, Copy)]
enum Then {
    Wait,
    /// Plays from the cue point, or from a place between 0 (start) and 1 (end).
    Play(Option<f64>),
}

fn stick_file(root: &Path, hash: &str, ext: &str) -> PathBuf {
    root.join(".offline-dj").join("analysis").join(format!("{hash}.{ext}"))
}

fn stick_read(root: &Path, hash: &str) -> (Option<(Analysis, Waveform)>, Option<Vec<Cue>>) {
    let json = |ext| std::fs::read(stick_file(root, hash, ext)).ok();
    let a = json("json").and_then(|b| serde_json::from_slice(&b).ok());
    let w = json("wave").map(|b| Waveform::from_bytes(&b));
    let cues = json("cues").and_then(|b| serde_json::from_slice(&b).ok());
    (a.zip(w), cues)
}

pub(crate) fn stick_forget(root: &Path, hash: &str) {
    for e in ["json", "wave"] {
        let _ = std::fs::remove_file(stick_file(root, hash, e));
    }
}

fn empty_analysis() -> Analysis {
    Analysis {
        grid: Grid::default(),
        source: GridSource::Analysed,
        meter_confidence: 1.0,
        drifting: false,
        key: None,
        loudness: None,
        peak: 0.0,
    }
}

impl Session {
    /// Loads a track in the background. A deck that the audience hears is protected.
    pub fn load(&self, d: usize, id: i64) {
        if d >= DECKS {
            return;
        }
        if self.shared().playing(d) && self.shared().gain(d) > 0.01 {
            return self.error(format!("Deck {} is playing. Stop it or close its fader before loading.", d + 1));
        }
        self.start_load(d, id, Then::Wait);
    }

    /// Plays a track on deck 1 for listening while browsing. `replace` says that what
    /// deck 1 plays now is itself a preview; anything else that is heard is protected.
    /// Returns whether the track will play.
    pub fn preview(&self, id: i64, at: Option<f64>, replace: bool) -> bool {
        let heard = |d: usize| self.shared().playing(d) && self.shared().gain(d) > 0.01;
        if let Some(d) = (0..DECKS).find(|&d| heard(d) && !(d == 0 && replace)) {
            self.error(format!("Deck {} is playing. Stop it before you preview tracks.", d + 1));
            return false;
        }
        let loaded = {
            let st = self.state();
            st.decks[0].track.as_ref().filter(|t| t.row.id == id && !st.decks[0].loading).map(|t| t.row.duration)
        };
        if let Some(duration) = loaded {
            if let Some(x) = at {
                self.send(Command::Seek(0, x.clamp(0.0, 1.0) * duration));
            }
            self.send(Command::Play(0, true));
            return true;
        }
        self.send(Command::Play(0, false));
        self.start_load(0, id, Then::Play(at));
        true
    }

    fn start_load(&self, d: usize, id: i64, then: Then) {
        let serial = self.0.serial.fetch_add(1, Relaxed) + 1;
        {
            let mut st = self.state();
            st.decks[d].serial = serial;
            st.decks[d].loading = true;
        }
        self.emit_deck(d);
        let s = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = s.load_now(d, id, serial, then) {
                let mut st = s.state();
                if st.decks[d].serial == serial {
                    st.decks[d].loading = false;
                }
                drop(st);
                s.error(format!("Could not load the track: {e:#}"));
                s.emit_deck(d);
            }
        });
    }

    fn load_now(&self, d: usize, id: i64, serial: u64, then: Then) -> Result<()> {
        let path = self.0.library.track(id)?.path;
        ensure!(path.exists(), "{} is not available", path.display());
        let (pcm, loader) = decode::load_progressive(&path)?;
        let r = self.resolve(id)?;
        let known = r.analysis.is_some();
        let analysis = r.analysis.unwrap_or_else(empty_analysis);
        let complete = known && (analysis.loudness.is_some() || analysis.peak > 0.0);
        let grid = Arc::new(analysis.grid.compile());
        let start = r
            .cues
            .iter()
            .filter(|c| c.kind == CueKind::Memory)
            .map(|c| c.time)
            .reduce(f64::min)
            .or(analysis.grid.sections.first().map(|s| s.start))
            .unwrap_or(0.0)
            .max(0.0);
        let row = self.0.library.row(id)?;
        let duration = row.duration;
        let hash = r.hash.clone();
        let old = {
            let mut st = self.state();
            if st.decks[d].serial != serial {
                return Ok(());
            }
            let gain = self.auto_gain(st.settings.auto_gain, &analysis);
            self.send(Command::Load { deck: d, track: pcm.clone(), grid, auto_gain: gain });
            self.send(Command::SetCue(d, start));
            self.send(Command::Seek(d, start));
            st.decks[d].loading = false;
            st.decks[d].fx_sent = Default::default();
            st.decks[d].track.replace(Loaded {
                row,
                hash: r.hash,
                stick: r.stick,
                analysis,
                waveform: Arc::new(r.waveform),
                cues: r.cues,
                undo: vec![],
                analysing: !known,
                pcm: pcm.clone(),
                _loader: loader,
            })
        };
        drop(old);
        self.emit_deck(d);
        if let Then::Play(at) = then {
            let from = at.map(|x| x.clamp(0.0, 1.0) * duration);
            // A place further on is silent until the decoder gets there.
            let need = (from.unwrap_or(start) * pcm.sample_rate as f64) as u64;
            let t = Instant::now();
            while pcm.decoded() < need && !pcm.is_complete() && t.elapsed() < Duration::from_secs(8) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let st = self.state();
            if st.decks[d].serial == serial {
                if let Some(s) = from {
                    self.send(Command::Seek(d, s));
                }
                self.send(Command::Play(d, true));
            }
        }
        if !complete {
            self.refresh_analysis(id, &hash);
        }
        Ok(())
    }

    /// Returns whether the deck let go of its track.
    pub(crate) fn eject(&self, d: usize) -> bool {
        if self.shared().playing(d) && self.shared().gain(d) > 0.01 {
            self.error(format!("Deck {} is playing.", d + 1));
            return false;
        }
        let old = {
            let mut st = self.state();
            // Also cancels a load that is still running.
            st.decks[d].serial = self.0.serial.fetch_add(1, Relaxed) + 1;
            st.decks[d].loading = false;
            st.decks[d].track.take()
        };
        self.send(Command::Unload(d));
        drop(old);
        self.emit_deck(d);
        true
    }

    fn auto_gain(&self, on: bool, a: &Analysis) -> f32 {
        match a.loudness {
            Some(l) if on => {
                let g = 10f32.powf((TARGET_LUFS - l) / 20.0);
                // Do not push a quiet track's peaks into the limiter.
                let room = if a.peak > 0.0 { 1.25 / a.peak } else { 1.0 };
                g.min(room.max(1.0)).clamp(0.25, 4.0)
            }
            _ => 1.0,
        }
    }

    /// The track's outline in `n` steps; zeros while it is not known. Never analyses.
    pub fn outline(&self, id: i64, n: usize) -> Vec<u8> {
        let lib = &self.0.library;
        let own = lib.track(id).ok().and_then(|t| lib.analysis(&t.hash?)).map(|(_, w)| w).filter(|w| !w.columns.is_empty());
        let wave = own.or_else(|| {
            let (root, rb) = lib.rekordbox_track(id)?;
            rekordbox::read_anlz(&root, &rb).ok()?.waveform
        });
        wave.unwrap_or_default().outline(n)
    }

    /// Collects what is stored about a track: on this laptop, on its stick, by Rekordbox.
    pub(crate) fn resolve(&self, id: i64) -> Result<Resolved> {
        let lib = &self.0.library;
        let t = lib.track(id)?;
        let hash = match t.hash {
            Some(h) => h,
            None => {
                let bytes = std::fs::read(&t.path).with_context(|| format!("cannot read {}", t.path.display()))?;
                let h = analysis::hash_bytes(&bytes);
                lib.set_hash(id, &h)?;
                h
            }
        };
        let mut own = lib.analysis(&hash);
        let mut cues = lib.cues(&hash);
        let Some((root, rb)) = lib.rekordbox_track(id) else {
            let (analysis, waveform) = own.map_or((None, Waveform::default()), |(a, w)| (Some(a), w));
            return Ok(Resolved { hash, path: t.path, stick: None, analysis, waveform, cues: cues.unwrap_or_default() });
        };
        let (stick_own, stick_cues) = stick_read(&root, &hash);
        own = own.or(stick_own);
        cues = cues.or(stick_cues);
        let mut out = Resolved {
            hash,
            path: t.path.clone(),
            stick: Some(root.clone()),
            analysis: None,
            waveform: Waveform::default(),
            cues: vec![],
        };
        // Our own grid counts only if the user made it; otherwise Rekordbox knows better.
        let edited = own.as_ref().is_some_and(|(a, _)| a.source == GridSource::User);
        let rb = if edited && cues.is_some() { None } else { rekordbox::read_anlz(&root, &rb).ok() };
        if let Some((a, w)) = own {
            (out.analysis, out.waveform) = (Some(a), w);
        }
        if let Some(mut rb) = rb {
            let mp3 = t.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
            if mp3 {
                let extra = self.state().settings.rekordbox_mp3_offset_ms / 1000.0;
                rb.shift(extra - decode::rekordbox_lag(&t.path));
            }
            out.cues = rb.cues;
            if let (false, Some(grid)) = (edited, rb.grid) {
                let mut a = out.analysis.take().unwrap_or_else(empty_analysis);
                (a.grid, a.source, a.meter_confidence, a.drifting) = (grid, GridSource::Rekordbox, 1.0, false);
                a.key = t.key.or(a.key);
                out.analysis = Some(a);
            }
            if let (true, Some(w)) = (out.waveform.columns.is_empty(), rb.waveform) {
                out.waveform = w;
            }
        }
        if let Some(c) = cues {
            out.cues = c;
        }
        Ok(out)
    }

    /// Analyses a track if needed and updates the list and the decks that show it.
    pub(crate) fn refresh_analysis(&self, id: i64, hash: &str) {
        let r = self.analyse(id).and_then(|()| self.resolve(id));
        let failed = r.as_ref().err().map(|e| format!("{e:#}"));
        if let Ok(Resolved { analysis: Some(a), waveform, .. }) = r {
            let wave = Arc::new(waveform);
            for d in 0..DECKS {
                let mut st = self.state();
                let gain = self.auto_gain(st.settings.auto_gain, &a);
                let Some(t) = st.decks[d].track.as_mut().filter(|t| t.hash == hash) else { continue };
                t.waveform = wave.clone();
                t.analysing = false;
                // A level jump in front of an audience is worse than a quiet track.
                if !self.shared().playing(d) {
                    self.send(Command::AutoGain(d, gain));
                    let first = a.grid.sections.first().map_or(0.0, |s| s.start.max(0.0));
                    if self.shared().position(d) == 0.0 && first > 0.0 {
                        self.send(Command::SetCue(d, first));
                        self.send(Command::Seek(d, first));
                    }
                }
            }
            self.apply_analysis(hash, &a);
        } else {
            for d in 0..DECKS {
                if let Some(t) = self.state().decks[d].track.as_mut().filter(|t| t.hash == hash) {
                    t.analysing = false;
                }
                self.emit_deck(d);
            }
            if let Some(e) = failed {
                self.error(format!("Analysis failed: {e}"));
            }
        }
        self.emit(Event::Library);
    }

    /// Makes sure our own analysis of a track exists. Known files are only looked up.
    pub(crate) fn analyse(&self, id: i64) -> Result<()> {
        let lib = &self.0.library;
        let t = lib.track(id)?;
        let bytes = std::fs::read(&t.path).with_context(|| format!("cannot read {}", t.path.display()))?;
        let hash = analysis::hash_bytes(&bytes);
        drop(bytes);
        lib.set_hash(id, &hash)?;
        let stick = t.device.as_deref().and_then(|k| lib.device_root(k));
        if lib.analysis(&hash).is_none() {
            let from_stick = stick.as_ref().and_then(|r| stick_read(r, &hash).0);
            let (a, w) = match from_stick {
                Some(x) => x,
                None => {
                    let (min_bpm, max_bpm) = {
                        let s = &self.state().settings;
                        (s.min_bpm, s.max_bpm)
                    };
                    let (_, r) = analysis::analyse_with_tags(&t.path, analysis::Options { min_bpm, max_bpm })?;
                    if let Some(root) = &stick {
                        self.stick_save(root, &hash, Some((&r.analysis, &r.waveform)), None);
                    }
                    (r.analysis, r.waveform)
                }
            };
            // The user may have edited the grid while this was running.
            if lib.analysis(&hash).is_none() {
                lib.save_analysis(&hash, &a, &w)?;
            }
        }
        // The list shows the grid that will be used, which may be Rekordbox's.
        if let Some(a) = self.resolve(id)?.analysis {
            lib.show_analysis(id, &hash, &a)?;
        }
        Ok(())
    }

    /// Keeps our work on the stick too, so it follows the stick to another laptop.
    /// A full or write-protected stick is no problem; the laptop has its own copy.
    pub(crate) fn stick_save(&self, root: &Path, hash: &str, a: Option<(&Analysis, &Waveform)>, cues: Option<&[Cue]>) {
        let dir = root.join(".offline-dj").join("analysis");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        #[cfg(windows)]
        hide(&root.join(".offline-dj"));
        if let Some((a, w)) = a {
            let _ = std::fs::write(stick_file(root, hash, "wave"), w.to_bytes());
            let _ = serde_json::to_vec(a).map(|j| std::fs::write(stick_file(root, hash, "json"), j));
        }
        if let Some(c) = cues {
            let _ = serde_json::to_vec(c).map(|j| std::fs::write(stick_file(root, hash, "cues"), j));
        }
    }

    pub(crate) fn save_cues(&self, d: usize) {
        let Some((hash, cues, stick)) =
            self.state().decks[d].track.as_ref().map(|t| (t.hash.clone(), t.cues.clone(), t.stick.clone()))
        else {
            return;
        };
        self.report(self.0.library.save_cues(&hash, &cues));
        for other in 0..DECKS {
            if let Some(t) = self.state().decks[other].track.as_mut().filter(|t| t.hash == hash) {
                t.cues.clone_from(&cues);
            }
            if other != d {
                self.emit_deck(other);
            }
        }
        if let Some(root) = stick {
            self.stick_save(&root, &hash, None, Some(&cues));
        }
    }
}

/// A leading dot hides a folder on macOS; Windows needs the attribute.
#[cfg(windows)]
fn hide(dir: &Path) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    if dir.join(".hidden").exists() {
        return;
    }
    let _ = std::process::Command::new("attrib").arg("+h").arg(dir).creation_flags(NO_WINDOW).status();
    let _ = std::fs::write(dir.join(".hidden"), b"");
}
