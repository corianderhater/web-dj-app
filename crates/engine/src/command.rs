use core_model::{CompiledGrid, Ratio};
use decode::PcmTrack;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type DeckId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "mode")]
pub enum SyncMode {
    #[default]
    Off,
    /// Pulses line up; bars are free.
    Beat,
    /// Pulses line up and the bars start together.
    Bar,
    /// A chosen number of this deck's pulses per leader pulses.
    Ratio { ratio: Ratio },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EqBand {
    Low,
    Mid,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FxKind {
    #[default]
    None,
    Echo,
    Reverb,
    Flanger,
    Gate,
    Filter,
}

pub enum Command {
    Load { deck: DeckId, track: Arc<PcmTrack>, grid: Arc<CompiledGrid>, auto_gain: f32 },
    Unload(DeckId),
    SetGrid(DeckId, Arc<CompiledGrid>),
    Play(DeckId, bool),
    TogglePlay(DeckId),
    CuePress(DeckId),
    CueRelease(DeckId),
    SetCue(DeckId, f64),
    /// Jump to a time in seconds. Keeps the beat phase if the deck plays with quantise on.
    Jump(DeckId, f64),
    /// Jump to a time exactly, for clicks in the waveform.
    Seek(DeckId, f64),
    BeatJump(DeckId, f64),
    BarJump(DeckId, i32),
    LoopBeats(DeckId, f64),
    LoopBars(DeckId, u32),
    LoopIn(DeckId),
    LoopOut(DeckId),
    LoopSet { deck: DeckId, start: f64, end: f64 },
    LoopToggle(DeckId),
    LoopExit(DeckId),
    LoopScale(DeckId, f64),
    LoopAddBeats(DeckId, f64),
    LoopAddBars(DeckId, i32),
    /// Playback speed, 1.0 = original.
    Rate(DeckId, f64),
    /// Temporary speed offset while a pitch-bend button is held, for example 0.03.
    Nudge(DeckId, f64),
    /// Jog wheel movement in seconds of audio.
    Jog(DeckId, f64),
    JogTouch(DeckId, bool),
    Keylock(DeckId, bool),
    Quantise(DeckId, bool),
    Sync(DeckId, SyncMode),
    Leader(DeckId),
    /// Level matching gain of the loaded track.
    AutoGain(DeckId, f32),
    Trim(DeckId, f32),
    Eq(DeckId, EqBand, f32),
    /// -1 (low-pass) .. 0 (off) .. 1 (high-pass).
    Filter(DeckId, f32),
    Fader(DeckId, f32),
    Pfl(DeckId, bool),
    Fx { deck: DeckId, kind: FxKind },
    /// Effect length in the track's own pulses.
    FxBeats(DeckId, f64),
    FxWet(DeckId, f32),
    FxParam(DeckId, f32),
    /// -1 (deck 1) .. 1 (deck 2).
    Crossfader(f32),
    /// Use the steep curve for cutting.
    CrossfaderCut(bool),
    Master(f32),
    CueLevel(f32),
    /// 0 = only pre-listen, 1 = only master.
    CueMix(f32),
    /// Delays the headphone cue to match a slow main output such as Bluetooth.
    CueDelay(f32),
    Record(Option<rtrb::Producer<[f32; 2]>>),
}
