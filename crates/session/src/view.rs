//! What the UI sees. Everything here is plain data that is sent as JSON.

use crate::{DeckSlot, Mix, Settings, SoulseekView};
use core_model::{Cue, Grid, GridSource};
use engine::output::OutputStatus;
use engine::{ClockState, DECKS, DeckState, FX_PARAMS, FX_UNITS, FxKind, Side, SyncMode};
use library::TrackRow;
use midi::PortInfo;
use rekordbox::Device;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Knob and fader positions, 0..=1 with the neutral position at 0.5 where there is one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Controls {
    pub trim: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub filter: f32,
    pub fader: f32,
    pub pitch: f32,
    pub rate: f64,
    pub pitch_range: f64,
    pub keylock: bool,
    pub quantise: bool,
    pub pfl: bool,
    pub sync: SyncMode,
    pub fx: [FxUnit; FX_UNITS],
}

/// One of the effects of a deck.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FxUnit {
    pub kind: FxKind,
    pub on: bool,
    pub length: Length,
    pub wet: f32,
    pub params: [f32; FX_PARAMS],
    /// Where a double-click puts the amount and the knobs.
    pub defaults: (f32, [f32; FX_PARAMS]),
    /// Knobs of the other kinds, which come back when the kind does.
    #[serde(skip)]
    kept: Vec<(FxKind, f32, [f32; FX_PARAMS])>,
}

impl FxUnit {
    fn new(kind: FxKind) -> Self {
        let (wet, params) = kind.defaults();
        Self { kind, on: false, length: Length::Beats(1.0), wet, params, defaults: (wet, params), kept: vec![] }
    }

    pub(crate) fn choose(&mut self, kind: FxKind) {
        self.kept.retain(|k| k.0 != self.kind);
        self.kept.push((self.kind, self.wet, self.params));
        self.kind = kind;
        self.defaults = kind.defaults();
        (self.wet, self.params) = self.kept.iter().find(|k| k.0 == kind).map_or(self.defaults, |k| (k.1, k.2));
    }

    /// Amount the engine gets.
    pub(crate) fn heard(&self) -> f32 {
        if self.on { self.wet } else { 0.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "unit", content = "count")]
pub enum Length {
    Beats(f64),
    Bars(u32),
}

impl Controls {
    /// Puts the pitch fader where this speed is.
    pub(crate) fn show_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.pitch = ((rate - 1.0) / self.pitch_range / 2.0 + 0.5) as f32;
    }
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            trim: 0.5,
            low: 0.5,
            mid: 0.5,
            high: 0.5,
            filter: 0.5,
            fader: 1.0,
            pitch: 0.5,
            rate: 1.0,
            pitch_range: 0.08,
            keylock: true,
            quantise: true,
            pfl: false,
            sync: SyncMode::Off,
            fx: [FxUnit::new(FxKind::Echo), FxUnit::new(FxKind::Reverb)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixerView {
    pub crossfader: f32,
    /// Side of the crossfader each deck is on.
    #[serde(deserialize_with = "sides")]
    pub sides: [Side; DECKS],
    pub master: f32,
    pub cue_mix: f32,
    pub cue_level: f32,
}

/// Older versions saved fewer decks.
fn sides<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[Side; DECKS], D::Error> {
    let saved = Vec::<Side>::deserialize(d)?;
    Ok(std::array::from_fn(|i| saved.get(i).copied().unwrap_or(Side::usual(i))))
}

impl Default for MixerView {
    fn default() -> Self {
        Self { crossfader: 0.5, sides: std::array::from_fn(Side::usual), master: 0.8, cue_mix: 0.0, cue_level: 0.8 }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeckView {
    pub loading: bool,
    /// Changes with every load; fetch the waveform again when it does.
    pub serial: u64,
    pub controls: Controls,
    pub track: Option<LoadedView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadedView {
    pub row: TrackRow,
    pub duration: f64,
    pub grid: Grid,
    pub source: GridSource,
    pub check_meter: bool,
    pub drifting: bool,
    pub cues: Vec<Cue>,
    pub can_undo: bool,
    pub analysing: bool,
    /// Number of waveform columns, so the UI notices when they arrive.
    pub columns: usize,
}

impl DeckView {
    pub(crate) fn of(d: &DeckSlot) -> Self {
        Self {
            loading: d.loading,
            serial: d.serial,
            controls: d.controls.clone(),
            track: d.track.as_ref().map(|t| LoadedView {
                row: t.row.clone(),
                duration: t.pcm.duration(),
                grid: t.analysis.grid.clone(),
                source: t.analysis.source,
                check_meter: !t.analysing && library::unsure_meter(&t.analysis),
                drifting: t.analysis.drifting,
                cues: t.cues.clone(),
                can_undo: !t.undo.is_empty(),
                analysing: t.analysing,
                columns: t.waveform.columns.len(),
            }),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct OutputView {
    pub status: Option<OutputStatus>,
    pub error: Option<String>,
    /// Running on the default device because the chosen one is missing.
    pub degraded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordingView {
    pub paused: bool,
    pub file: Option<PathBuf>,
    pub bytes: u64,
    pub free: Option<u64>,
    pub tracks: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub decks: [DeckView; DECKS],
    pub mixer: MixerView,
    pub settings: Settings,
    pub output: OutputView,
    pub devices: Vec<Device>,
    pub recording: Option<RecordingView>,
    /// The playlist of the last recording.
    pub mix: Option<Mix>,
    pub midi: Vec<PortInfo>,
    pub folders: Vec<PathBuf>,
    pub waiting: u32,
    pub default_record_dir: PathBuf,
    pub default_download_dir: PathBuf,
    pub soulseek: SoulseekView,
}

/// Sent about 60 times a second. The renderer moves the waveforms on between frames.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Frame {
    pub decks: [DeckState; DECKS],
    pub leader: Option<usize>,
    /// Chosen as leader, but not playing yet.
    pub next_leader: Option<usize>,
    pub clock: ClockState,
    pub master: [f32; 2],
    pub load: f32,
    /// How far the speakers are behind the positions above.
    pub latency_ms: f32,
    pub recorded: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Event {
    Frame(Frame),
    Deck { deck: usize, view: Box<DeckView> },
    Mixer { mixer: MixerView },
    /// Track list, folders or playlists changed.
    Library,
    Analysis { waiting: u32 },
    Devices { devices: Vec<Device> },
    Output { output: OutputView },
    Settings { settings: Box<Settings> },
    Recording { recording: Option<RecordingView> },
    /// These files are complete.
    Recorded { files: Vec<PathBuf> },
    /// A recording was stopped; this is what was played in it.
    Mix { mix: Mix },
    Midi { ports: Vec<PortInfo> },
    Learned { action: String, control: String },
    /// A controller's browse knob moved.
    Browse { steps: i32 },
    Export { done: usize, total: usize, current: String },
    ExportDone { report: Option<cdj_export::Report>, error: Option<String> },
    Notice { text: String, error: bool },
    Soulseek { view: SoulseekView },
    /// What a search has found so far, best first.
    SoulseekHits { query: String, hits: Vec<soulseek::Hit>, searching: bool },
}
