//! Background threads: the 60 Hz tick, slow polling, folder scans, analysis and export.

use crate::{Event, Frame, Inner, Length, Session, TICK, lock};
use anyhow::{Result, ensure};
use cdj_export::{ExportOptions, ExportPlaylist, ExportTrack};
use engine::{Command, DECKS};
use library::FolderWatcher;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

pub(crate) fn alive(w: &Weak<Inner>) -> Option<Session> {
    w.upgrade().filter(|i| !i.closing.load(Relaxed)).map(Session)
}

impl Session {
    pub(crate) fn start_work(&self, scans: mpsc::Receiver<PathBuf>) -> Result<()> {
        let weak = || Arc::downgrade(&self.0);
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f);

        let w = weak();
        spawn("tick", Box::new(move || {
            let mut n = 0u32;
            while let Some(s) = alive(&w) {
                s.tick(n);
                drop(s);
                n = n.wrapping_add(1);
                std::thread::sleep(TICK);
            }
        }))?;

        let w = weak();
        spawn("poll", Box::new(move || {
            while let Some(s) = alive(&w) {
                s.poll();
                drop(s);
                std::thread::sleep(Duration::from_secs(2));
            }
        }))?;

        let w = weak();
        spawn("scan", Box::new(move || {
            low_priority();
            while let Ok(folder) = scans.recv() {
                let Some(s) = alive(&w) else { return };
                if !folder.is_dir() {
                    // An offline cloud drive is not a reason to mark its tracks missing.
                    continue;
                }
                match s.0.library.scan(&folder) {
                    Ok(r) => {
                        if r != Default::default() {
                            s.emit(Event::Library);
                        }
                        if r.online_only > 0 {
                            s.notice(format!(
                                "{} files in {} are only in the cloud. Make them available offline to use them.",
                                r.online_only,
                                folder.display()
                            ));
                        }
                    }
                    Err(e) => s.error(format!("Could not read {}: {e:#}", folder.display())),
                }
                s.0.analysis_wanted.store(true, Relaxed);
            }
        }))?;

        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let busy: Arc<Mutex<HashSet<i64>>> = Default::default();
        // A page has less memory, and its threads cannot give way to the music.
        let most = if cfg!(target_os = "wasi") { 1 } else { 6 };
        for i in 0..(cores / 3).clamp(1, most) {
            let (w, busy) = (weak(), busy.clone());
            spawn("analysis", Box::new(move || {
                low_priority();
                while let Some(s) = alive(&w) {
                    let worked = s.analyse_next(i, &busy);
                    drop(s);
                    if !worked {
                        std::thread::sleep(Duration::from_millis(700));
                    }
                }
            }))?;
        }
        self.rescan();
        self.watch_folders();
        Ok(())
    }

    pub(crate) fn scan(&self, folder: PathBuf) {
        let _ = lock(&self.0.scans).send(folder);
    }

    pub(crate) fn watch_folders(&self) {
        let folders = self.0.library.folders().unwrap_or_default();
        let w = Arc::downgrade(&self.0);
        let watcher = FolderWatcher::new(folders, move |f| {
            if let Some(s) = alive(&w) {
                s.scan(f);
            }
        });
        *lock(&self.0.watcher) = watcher.ok();
    }

    /// Returns false when there is nothing to do right now.
    fn analyse_next(&self, worker: usize, busy: &Mutex<HashSet<i64>>) -> bool {
        // While music plays, one worker is enough.
        if !self.0.analysis_wanted.load(Relaxed) || (worker > 0 && (0..DECKS).any(|d| self.shared().playing(d))) {
            return false;
        }
        let lib = &self.0.library;
        let next = {
            let mut b = lock(busy);
            let todo = lib.unanalysed(b.len() as u32 + 1).unwrap_or_default();
            let Some(id) = todo.into_iter().find(|id| !b.contains(id)) else {
                if b.is_empty() {
                    self.0.analysis_wanted.store(false, Relaxed);
                    self.emit(Event::Analysis { waiting: 0 });
                }
                return false;
            };
            b.insert(id);
            id
        };
        if self.analyse(next).is_err() {
            // Not a playable file, or it went away; a changed file is tried again.
            let _ = lib.mark_failed(next);
        }
        lock(busy).remove(&next);
        self.emit(Event::Analysis { waiting: lib.count_unanalysed() });
        true
    }

    fn tick(&self, n: u32) {
        self.0.engine.collect();
        let sh = self.shared();
        let decks: [_; DECKS] = std::array::from_fn(|i| sh.deck(i));
        let mut guard = self.state();
        let st = &mut *guard;
        for (i, d) in st.decks.iter_mut().enumerate() {
            let Some(grid) = d.track.as_ref().map(|t| &t.analysis.grid).filter(|g| !g.is_empty()) else { continue };
            let bar = grid.sections[grid.section_at(decks[i].position)].meter.beats as f64;
            for (u, (fx, sent)) in d.controls.fx.iter().zip(&mut d.fx_sent).enumerate() {
                if let Length::Bars(bars) = fx.length
                    && bar * bars as f64 != *sent
                {
                    *sent = bar * bars as f64;
                    self.send(Command::FxBeats(i, u, *sent));
                }
            }
        }
        let moved = st.lead(sh.leader(), |d| sh.tempo(d));
        let mut recorded = None;
        let mut view = None;
        let mut notice = None;
        if let Some(r) = &mut st.recording {
            let now = r.recorder.seconds();
            recorded = Some(now);
            if !r.recorder.paused() {
                for (i, d) in st.decks.iter().enumerate() {
                    let heard = decks[i].playing && decks[i].gain > 0.02;
                    let track = d.track.as_ref().filter(|t| heard && decks[i].position < t.pcm.duration());
                    r.tracklist.update(i, now, track.map(|t| (t.row.id, t.row.artist.as_str(), t.row.title.as_str())));
                }
            }
            notice = r.recorder.take_notice();
            if n.is_multiple_of(30) {
                view = Some(r.view());
            }
        }
        drop(guard);
        if let Some(d) = moved {
            self.emit_deck(d);
        }
        // A MIDI callback locks its mapping first and the state second, so the state
        // must be free here.
        if n.is_multiple_of(4) {
            self.0.midi.lights(|a| self.lit(a));
        }
        self.emit(Event::Frame(Frame {
            decks,
            leader: sh.leader(),
            next_leader: sh.next_leader(),
            clock: sh.clock(),
            master: sh.master_peaks(),
            load: sh.load(),
            latency_ms: sh.latency_ms(),
            recorded,
        }));
        if view.is_some() {
            self.emit(Event::Recording { recording: view });
        }
        if let Some(t) = notice {
            self.error(t);
        }
    }

    fn poll(&self) {
        if self.0.midi.refresh().unwrap_or(false) {
            self.emit(Event::Midi { ports: self.0.midi.ports() });
        }
        if lock(&self.0.audio).take_lost() {
            self.error("The sound device was disconnected.");
            self.start_audio();
        } else if self.state().output.degraded && !(0..DECKS).any(|d| self.shared().playing(d)) {
            let want = self.state().settings.output.clone();
            let there = engine::output::devices();
            let has = |id: &str| there.iter().any(|d| d.id == id);
            let cue_there = match &want.cue {
                engine::output::CueOutput::Device { id } => has(id),
                _ => true,
            };
            // A setting that can never work is not tried again every two seconds.
            if want.main.as_deref().is_none_or(has) && cue_there && want.main.is_some() {
                self.start_audio();
                self.state().output.degraded = false;
            }
        }
        let dir = self.state().recording.as_ref().map(|r| r.recorder.current_file().unwrap_or(r.dir.clone()));
        if let Some(dir) = dir {
            let free = rekordbox::free_space(&dir);
            let mut st = self.state();
            if let Some(r) = &mut st.recording {
                let low = |f: Option<u64>| f.is_some_and(|f| f < 500_000_000);
                let warn = low(free) && !low(r.free);
                r.free = free;
                drop(st);
                if warn {
                    self.error("Less than 500 MB left on the disk you are recording to.");
                }
            }
        }
        let now = rekordbox::find_devices();
        let key = |v: &[rekordbox::Device]| v.iter().map(|d| (d.id.clone(), d.root.clone(), d.has_library)).collect::<Vec<_>>();
        let old = std::mem::replace(&mut self.state().devices, now.clone());
        if key(&old) == key(&now) {
            return;
        }
        for d in now.iter().filter(|d| d.has_library && !old.iter().any(|o| o.id == d.id && o.root == d.root && o.has_library)) {
            self.import_stick(d);
        }
        let ids: Vec<String> = now.iter().map(|d| d.id.clone()).collect();
        self.report(self.0.library.set_connected(&ids));
        self.emit(Event::Devices { devices: now });
        self.emit(Event::Library);
    }

    fn import_stick(&self, d: &rekordbox::Device) {
        if let Err(e) = self.0.library.import_device(&d.id, &d.name, &d.root) {
            self.error(format!("Could not read the Rekordbox library on {}: {e:#}", d.root.display()));
        }
    }

    // Export -----------------------------------------------------------------

    /// Writes playlists to a stick in the background.
    pub fn export(&self, root: PathBuf, playlists: Vec<i64>, opts: ExportOptions) -> Result<()> {
        ensure!(!playlists.is_empty(), "choose at least one playlist");
        ensure!(!self.0.exporting.swap(true, Relaxed), "an export is already running");
        self.0.export_cancel.store(false, Relaxed);
        let s = self.clone();
        std::thread::spawn(move || {
            let r = s.export_now(&root, &playlists, opts);
            s.0.exporting.store(false, Relaxed);
            // Show the new content of the stick.
            let device = s.state().devices.iter().find(|d| d.root == root).cloned();
            if let Some(d) = device.filter(|_| r.is_ok()) {
                s.import_stick(&d);
                s.emit(Event::Library);
            }
            let (report, error) = match r {
                Ok(r) => (Some(r), None),
                Err(e) => (None, Some(format!("{e:#}"))),
            };
            s.emit(Event::ExportDone { report, error });
        });
        Ok(())
    }

    pub fn cancel_export(&self) {
        self.0.export_cancel.store(true, Relaxed);
    }

    fn export_now(&self, root: &std::path::Path, ids: &[i64], opts: ExportOptions) -> Result<cdj_export::Report> {
        let lib = &self.0.library;
        let all = lib.playlists()?;
        let groups = lib.playlist_folders()?;
        let folders = |mut at: Option<i64>| {
            let mut path = vec![];
            while let Some(f) = groups.iter().find(|f| Some(f.id) == at) {
                path.insert(0, f.name.clone());
                at = f.parent;
            }
            path
        };
        let (mut tracks, mut lists, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        let mut index: HashMap<i64, Option<usize>> = HashMap::new();
        let total: usize = ids.iter().filter_map(|id| all.iter().find(|p| p.id == *id)).map(|p| p.tracks as usize).sum();
        let mut done = 0;
        for id in ids {
            let Some(p) = all.iter().find(|p| p.id == *id) else { continue };
            let mut list = ExportPlaylist { name: p.name.clone(), folders: folders(p.folder), tracks: vec![] };
            for t in lib.playlist_tracks(*id)? {
                ensure!(!self.0.export_cancel.load(Relaxed), "the export was cancelled");
                done += 1;
                let at = match index.get(&t) {
                    Some(i) => *i,
                    None => {
                        let row = lib.row(t)?;
                        self.emit(Event::Export { done, total, current: format!("Preparing {}", row.title) });
                        let got = self.export_track(t);
                        if let Err(e) = &got {
                            notes.push(format!("{} was left out: {e:#}", row.title));
                        }
                        let i = got.ok().map(|t| {
                            tracks.push(t);
                            tracks.len() - 1
                        });
                        index.insert(t, i);
                        i
                    }
                };
                list.tracks.extend(at);
            }
            lists.push(list);
        }
        ensure!(!tracks.is_empty(), "none of the tracks in these playlists can be exported");
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut report = cdj_export::export(root, &tracks, &lists, opts, |p| {
            if last.elapsed() > Duration::from_millis(80) || p.done == p.total {
                last = Instant::now();
                self.emit(Event::Export { done: p.done, total: p.total, current: p.current });
            }
            !self.0.export_cancel.load(Relaxed)
        })?;
        report.notes.extend(notes);
        Ok(report)
    }

    fn export_track(&self, id: i64) -> Result<ExportTrack> {
        let t = self.0.library.track(id)?;
        ensure!(t.path.exists(), "the file is not available");
        let mut r = self.resolve(id)?;
        if r.analysis.is_none() || r.waveform.columns.is_empty() {
            self.analyse(id)?;
            r = self.resolve(id)?;
        }
        let a = r.analysis.ok_or_else(|| anyhow::anyhow!("it could not be analysed"))?;
        Ok(ExportTrack { source: r.path, meta: t.meta, key: a.key.or(t.key), grid: a.grid, cues: r.cues, waveform: r.waveform })
    }
}

#[cfg(target_os = "wasi")]
fn low_priority() {}

#[cfg(not(target_os = "wasi"))]
fn low_priority() {
    use thread_priority::{ThreadPriority, set_current_thread_priority};
    let _ = set_current_thread_priority(ThreadPriority::Min);
}
