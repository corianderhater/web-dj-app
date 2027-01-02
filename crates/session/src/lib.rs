//! The state of the running app. The UI, MIDI controllers and the keyboard all talk to
//! [`Session`]; it is the only thing that sends commands to the audio engine.

mod actions;
mod convert;
mod edits;
mod grid;
mod loading;
mod mix;
mod recording;
mod soulseek;
mod tracklist;
mod view;
mod work;

pub use convert::{AudioFormat, Ffmpeg};
pub use edits::{FolderEdit, PlaylistEdit, TagEdit};
pub use grid::GridEdit;
pub use mix::{Cell, Mix, MixTrack, Table, TableFormat};
pub use soulseek::*;
pub use tracklist::{Entry, Tracklist};
pub use view::*;

use anyhow::{Context, Result};
use core_model::{Analysis, Cue, Grid, GridSource, Waveform};
use decode::{Loader, PcmTrack};
use engine::output::{AudioOutput, OutputConfig};
use engine::{Command, DECKS, EngineHandle, Shared, SyncMode, new_engine};
use library::{FolderWatcher, Library, TrackRow};
use midi::{Input, Midi};
use rekordbox::Device;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub output: OutputConfig,
    /// How much later the main speakers sound than the headphones, in milliseconds.
    pub main_delay_ms: f32,
    pub crossfader_cut: bool,
    /// Pitch fader range, 0.08 = ±8 %.
    pub pitch_range: f64,
    /// Bring tracks to the same loudness when they are loaded.
    pub auto_gain: bool,
    /// Loop buttons, in beats or bars.
    pub loop_buttons: Vec<f64>,
    /// `None` = a Recordings folder in the user's music folder.
    pub record_dir: Option<PathBuf>,
    pub record_format: engine::record::RecordFormat,
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// Shifts grids that Rekordbox made for MP3s, if they sound early or late here.
    pub rekordbox_mp3_offset_ms: f64,
    pub soulseek: SoulseekSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            output: OutputConfig::default(),
            main_delay_ms: 0.0,
            crossfader_cut: false,
            pitch_range: 0.08,
            auto_gain: true,
            loop_buttons: [1, 2, 3, 4, 5, 6, 7, 8, 12, 16].map(f64::from).to_vec(),
            record_dir: None,
            record_format: Default::default(),
            min_bpm: 70.0,
            max_bpm: 180.0,
            rekordbox_mp3_offset_ms: 0.0,
            soulseek: Default::default(),
        }
    }
}

/// Where the app keeps its own files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub data: PathBuf,
    pub music: PathBuf,
}

/// Everything known about the track on a deck.
pub(crate) struct Loaded {
    pub row: TrackRow,
    pub hash: String,
    /// Root of the stick the track is on.
    pub stick: Option<PathBuf>,
    pub analysis: Analysis,
    pub waveform: Arc<Waveform>,
    pub cues: Vec<Cue>,
    pub undo: Vec<(Grid, GridSource)>,
    pub analysing: bool,
    pub pcm: Arc<PcmTrack>,
    pub _loader: Loader,
}

#[derive(Default)]
pub(crate) struct DeckSlot {
    pub controls: Controls,
    pub track: Option<Loaded>,
    pub loading: bool,
    /// Rises with every load, so a slow load cannot replace a newer one.
    pub serial: u64,
    /// Effect lengths in beats that the engine knows, where they were chosen in bars.
    pub fx_sent: [f64; engine::FX_UNITS],
}

pub(crate) struct State {
    pub decks: [DeckSlot; DECKS],
    pub mixer: MixerView,
    pub selected: Option<i64>,
    pub settings: Settings,
    pub recording: Option<recording::Active>,
    pub output: OutputView,
    pub devices: Vec<Device>,
    pub taps: Vec<f64>,
    /// As the last frame had it.
    pub leader: Option<usize>,
}

impl State {
    /// A synced deck that takes the lead keeps its tempo. The pitch fader has to show it,
    /// or the next touch would make the tempo jump. Returns the deck whose fader moved.
    fn lead(&mut self, leader: Option<usize>, tempo: impl Fn(usize) -> f64) -> Option<usize> {
        if std::mem::replace(&mut self.leader, leader) == leader {
            return None;
        }
        let d = leader.filter(|&d| self.decks[d].controls.sync != SyncMode::Off)?;
        self.decks[d].controls.show_rate(tempo(d));
        Some(d)
    }
}

pub(crate) struct Inner {
    pub library: Arc<Library>,
    pub engine: EngineHandle,
    pub state: Mutex<State>,
    pub audio: Mutex<AudioOutput>,
    pub midi: Midi,
    pub paths: Paths,
    pub emit: Box<dyn Fn(Event) + Send + Sync>,
    pub scans: Mutex<mpsc::Sender<PathBuf>>,
    pub watcher: Mutex<Option<FolderWatcher>>,
    pub analysis_wanted: AtomicBool,
    pub export_cancel: AtomicBool,
    pub exporting: AtomicBool,
    pub serial: AtomicU64,
    pub closing: AtomicBool,
    pub online: Online,
}

#[derive(Clone)]
pub struct Session(pub(crate) Arc<Inner>);

struct MidiBridge(Weak<Inner>);

impl midi::Handler for MidiBridge {
    fn action(&self, action: &str, input: Input) {
        if let Some(i) = self.0.upgrade() {
            Session(i).act(action, input);
        }
    }
    fn value(&self, action: &str) -> Option<f32> {
        Session(self.0.upgrade()?).value(action)
    }
    fn learned(&self, action: &str, control: &str) {
        if let Some(i) = self.0.upgrade() {
            (i.emit)(Event::Learned { action: action.into(), control: control.into() });
            (i.emit)(Event::Midi { ports: i.midi.ports() });
        }
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    /// Opens the library and starts background work. `emit` is called from many threads
    /// and must not call back into the session.
    pub fn open(paths: Paths, emit: impl Fn(Event) + Send + Sync + 'static) -> Result<Self> {
        let library = Arc::new(Library::open(&paths.data.join("library.db"))?);
        let settings: Settings = library.setting("settings").unwrap_or_default();
        let (engine, handle) = new_engine(48_000);
        let audio = AudioOutput::new(engine, handle.shared.clone());
        let (scan_tx, scan_rx) = mpsc::channel();
        let mut decks: [DeckSlot; DECKS] = Default::default();
        for d in &mut decks {
            d.controls.pitch_range = settings.pitch_range;
        }
        let state = State {
            decks,
            mixer: library.setting("mixer").unwrap_or_default(),
            selected: None,
            settings,
            recording: None,
            leader: None,
            output: OutputView::default(),
            devices: vec![],
            taps: vec![],
        };
        let inner = Arc::new_cyclic(|weak| Inner {
            library,
            engine: handle,
            state: Mutex::new(state),
            audio: Mutex::new(audio),
            midi: Midi::new(&paths.data.join("controllers"), Arc::new(MidiBridge(weak.clone()))),
            paths,
            emit: Box::new(emit),
            scans: Mutex::new(scan_tx),
            watcher: Mutex::new(None),
            analysis_wanted: AtomicBool::new(true),
            export_cancel: AtomicBool::new(false),
            exporting: AtomicBool::new(false),
            serial: AtomicU64::new(0),
            closing: AtomicBool::new(false),
            online: Online::default(),
        });
        let s = Self(inner);
        s.send_controls();
        s.start_work(scan_rx)?;
        s.start_soulseek();
        Ok(s)
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    pub(crate) fn emit(&self, e: Event) {
        (self.0.emit)(e);
    }

    pub(crate) fn notice(&self, text: impl Into<String>) {
        self.emit(Event::Notice { text: text.into(), error: false });
    }

    pub(crate) fn error(&self, text: impl Into<String>) {
        self.emit(Event::Notice { text: text.into(), error: true });
    }

    pub(crate) fn send(&self, c: Command) {
        self.0.engine.send(c);
    }

    pub(crate) fn shared(&self) -> &Shared {
        &self.0.engine.shared
    }

    pub fn library(&self) -> &Library {
        &self.0.library
    }

    /// Everything the UI needs when it starts.
    pub fn snapshot(&self) -> Snapshot {
        let midi = self.0.midi.ports();
        let st = self.state();
        Snapshot {
            decks: std::array::from_fn(|i| DeckView::of(&st.decks[i])),
            mixer: st.mixer.clone(),
            settings: st.settings.clone(),
            output: st.output.clone(),
            devices: st.devices.clone(),
            recording: st.recording.as_ref().map(|r| r.view()),
            mix: self.0.library.setting("last_mix"),
            midi,
            folders: self.0.library.folders().unwrap_or_default(),
            waiting: self.0.library.count_unanalysed(),
            default_record_dir: self.0.paths.music.join("Recordings"),
            default_download_dir: self.0.paths.music.join("Soulseek"),
            soulseek: self.soulseek_view(),
        }
    }

    pub fn playing(&self) -> bool {
        (0..DECKS).any(|d| self.shared().playing(d))
    }

    pub fn waveform(&self, deck: usize) -> Vec<u8> {
        self.state().decks.get(deck).and_then(|d| d.track.as_ref()).map(|t| t.waveform.to_bytes()).unwrap_or_default()
    }

    pub fn audio_devices(&self) -> Vec<engine::output::DeviceInfo> {
        engine::output::devices()
    }

    pub fn set_selected(&self, id: Option<i64>) {
        self.state().selected = id;
    }

    // Settings ---------------------------------------------------------------

    pub fn set_settings(&self, new: Settings) -> Result<()> {
        let old = std::mem::replace(&mut self.state().settings, new.clone());
        self.0.library.set_setting("settings", &new)?;
        if new.pitch_range != old.pitch_range {
            for d in &mut self.state().decks {
                // The speed stays; only the fader's scale changes.
                d.controls.pitch_range = new.pitch_range;
                d.controls.pitch = ((d.controls.rate - 1.0) / new.pitch_range / 2.0 + 0.5) as f32;
            }
            for i in 0..DECKS {
                self.emit_deck(i);
            }
        }
        self.send(Command::CrossfaderCut(new.crossfader_cut));
        self.send(Command::CueDelay(new.main_delay_ms / 1000.0));
        self.emit(Event::Settings { settings: Box::new(new.clone()) });
        if new.output != old.output {
            self.start_audio();
        }
        if new.soulseek.share != old.soulseek.share {
            self.share_changed(new.soulseek.share);
        }
        Ok(())
    }

    /// Opens the chosen sound devices, or the system default if they are not there.
    pub fn start_audio(&self) {
        let cfg = self.state().settings.output.clone();
        let mut audio = lock(&self.0.audio);
        let mut view = OutputView::default();
        let status = audio.start(&cfg).or_else(|e| {
            view.error = Some(format!("{e:#}"));
            view.degraded = true;
            audio.start(&OutputConfig { buffer: cfg.buffer, ..Default::default() })
        });
        match status {
            Ok(s) => view.status = Some(s),
            Err(e) => view.error = Some(format!("No sound output: {e:#}")),
        }
        drop(audio);
        if let Some(e) = &view.error {
            self.error(e.clone());
        }
        let rate = view.status.as_ref().map(|s| s.sample_rate);
        self.state().output = view.clone();
        self.emit(Event::Output { output: view });
        if let Some(r) = rate {
            self.recording_rate_changed(r);
        }
    }

    /// Times taps against the playing deck to measure how late the speakers sound.
    /// Returns the delay in milliseconds once there are enough taps.
    pub fn calibration_tap(&self, reset: bool) -> Result<Option<f32>> {
        let sh = self.shared();
        let mut st = self.state();
        if reset {
            st.taps.clear();
            return Ok(None);
        }
        let i = (0..DECKS).find(|&i| sh.playing(i) && sh.gain(i) > 0.05).context("Play a track with a clear beat first.")?;
        let grid = st.decks[i].track.as_ref().context("Play a track with a clear beat first.")?.analysis.grid.compile();
        anyhow::ensure!(!grid.is_empty(), "This track has no beatgrid yet.");
        let pulse = grid.pulse_at(sh.position(i));
        let bpm = grid.bpm_at(sh.position(i)) * sh.rate(i);
        anyhow::ensure!(bpm < 185.0, "Use a track in 4/4 for this.");
        st.taps.push(pulse.rem_euclid(1.0) * 60.0 / bpm);
        if st.taps.len() < 8 {
            return Ok(None);
        }
        let period = 60.0 / bpm;
        // Circular mean: 1 ms before the beat and 1 ms after it average to the beat.
        let (s, c) = st.taps.iter().fold((0.0, 0.0), |(s, c), t| {
            let a = t / period * std::f64::consts::TAU;
            (s + a.sin(), c + a.cos())
        });
        let delay = f64::atan2(s, c).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU * period * 1000.0;
        // Tapping just ahead of a fast output would otherwise read as nearly a full beat.
        Ok(Some(if delay > period * 900.0 { 0.0 } else { delay as f32 }))
    }

    // Library ----------------------------------------------------------------

    pub fn add_folder(&self, path: &Path) -> Result<()> {
        self.0.library.add_folder(path)?;
        self.scan(path.to_path_buf());
        self.watch_folders();
        self.emit(Event::Library);
        Ok(())
    }

    pub fn remove_folder(&self, path: &Path) -> Result<()> {
        self.0.library.remove_folder(path)?;
        self.watch_folders();
        self.emit(Event::Library);
        Ok(())
    }

    pub fn rescan(&self) {
        for f in self.0.library.folders().unwrap_or_default() {
            self.scan(f);
        }
    }

    // MIDI -------------------------------------------------------------------

    pub fn midi_learn(&self, action: Option<String>) {
        self.0.midi.learn(action);
    }

    /// Loads a mapping file (our TOML or a Mixxx XML) for a connected controller.
    /// Returns the controls that could not be converted.
    pub fn midi_import(&self, port: &str, file: &Path) -> Result<Vec<String>> {
        let text = std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
        let (mapping, skipped) = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) {
            (midi::Mapping::from_toml(&text)?, vec![])
        } else {
            midi::import_mixxx(&text)?
        };
        self.0.midi.install(port, mapping)?;
        self.emit(Event::Midi { ports: self.0.midi.ports() });
        Ok(skipped)
    }

    /// Finishes a running recording and stops the sound.
    pub fn close(&self) {
        if self.0.closing.swap(true, Relaxed) {
            return;
        }
        self.0.export_cancel.store(true, Relaxed);
        self.soulseek_disconnect();
        self.finish_recording();
        lock(&self.0.audio).stop();
        let mixer = self.state().mixer.clone();
        let _ = self.0.library.set_setting("mixer", &mixer);
    }

    pub(crate) fn emit_deck(&self, i: usize) {
        let view = DeckView::of(&self.state().decks[i]);
        self.emit(Event::Deck { deck: i, view: Box::new(view) });
    }
}

pub(crate) const TICK: Duration = Duration::from_millis(16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pitch_fader_follows_a_deck_that_takes_the_lead() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { data: dir.path().join("data"), music: dir.path().join("music") };
        let s = Session::open(paths, |_| {}).unwrap();
        let mut st = s.state();
        st.decks[1].controls.sync = SyncMode::Beat;
        st.decks[1].controls.pitch_range = 0.08;
        assert_eq!(st.lead(Some(1), |_| 1.04), Some(1));
        let c = &st.decks[1].controls;
        assert!(c.rate == 1.04 && (c.pitch - 0.75).abs() < 1e-6);
        // It is the DJ's from then on, and a deck on its own has the right one already.
        assert_eq!(st.lead(Some(1), |_| 1.0), None);
        assert_eq!(st.lead(Some(2), |_| 1.04), None);
        assert_eq!(st.decks[2].controls.rate, 1.0);
    }
}
