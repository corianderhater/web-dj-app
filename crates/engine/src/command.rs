use crate::FX_PARAMS;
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
    Phaser,
    Chorus,
    /// Repeats the last beat, in time.
    Roll,
    Drive,
    Crush,
}

impl FxKind {
    pub const ALL: [Self; 11] = [
        Self::None,
        Self::Echo,
        Self::Reverb,
        Self::Flanger,
        Self::Gate,
        Self::Filter,
        Self::Phaser,
        Self::Chorus,
        Self::Roll,
        Self::Drive,
        Self::Crush,
    ];

    /// Name in actions, the same as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Echo => "echo",
            Self::Reverb => "reverb",
            Self::Flanger => "flanger",
            Self::Gate => "gate",
            Self::Filter => "filter",
            Self::Phaser => "phaser",
            Self::Chorus => "chorus",
            Self::Roll => "roll",
            Self::Drive => "drive",
            Self::Crush => "crush",
        }
    }

    /// Amount and knobs an effect starts with. The UI names the knobs in ui/src/lib/fx.ts.
    pub fn defaults(self) -> (f32, [f32; FX_PARAMS]) {
        match self {
            Self::None => (0.5, [0.5; FX_PARAMS]),
            // Feedback, tone, spread.
            Self::Echo => (0.5, [0.55, 0.5, 0.25]),
            // Decay, tone, pre-delay.
            Self::Reverb => (0.5, [0.5, 0.6, 0.3]),
            // Feedback, depth, spread.
            Self::Flanger => (0.6, [0.5, 0.6, 0.25]),
            // Open share, soft edges, swing.
            Self::Gate => (1.0, [0.5, 0.2, 0.0]),
            // Depth, resonance, low/band/high.
            Self::Filter => (1.0, [0.7, 0.4, 0.0]),
            // Feedback, depth, spread.
            Self::Phaser => (0.8, [0.5, 0.7, 0.25]),
            // Depth, tone, spread.
            Self::Chorus => (0.6, [0.5, 0.8, 0.5]),
            // Fading, tone, length of each repeat.
            Self::Roll => (1.0, [0.0, 1.0, 1.0]),
            // Drive, tone, clean bass.
            Self::Drive => (0.6, [0.4, 0.75, 0.4]),
            // Fewer bits, tone, fewer samples.
            Self::Crush => (0.6, [0.5, 0.9, 0.4]),
        }
    }
}

/// The side of the crossfader a deck is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    A,
    /// Heard wherever the crossfader is.
    #[default]
    Thru,
    B,
}

impl Side {
    /// Odd decks on the left, even ones on the right.
    pub fn usual(deck: DeckId) -> Self {
        if deck.is_multiple_of(2) { Self::A } else { Self::B }
    }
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
    /// The other decks follow this one, from when it plays until it stops.
    /// Sent again while it waits: do not take over after all.
    Leader(DeckId),
    /// The clock leads instead of a deck, or no longer does.
    ClockLeader(bool),
    /// Tempo of the clock, which leads from then on.
    ClockBpm(f64),
    /// Level matching gain of the loaded track.
    AutoGain(DeckId, f32),
    Trim(DeckId, f32),
    Eq(DeckId, EqBand, f32),
    /// -1 (low-pass) .. 0 (off) .. 1 (high-pass).
    Filter(DeckId, f32),
    Fader(DeckId, f32),
    Pfl(DeckId, bool),
    /// Effects are addressed by deck and unit.
    Fx(DeckId, usize, FxKind),
    /// Effect length in the track's own pulses.
    FxBeats(DeckId, usize, f64),
    FxWet(DeckId, usize, f32),
    /// Deck, unit, knob, value.
    FxParam(DeckId, usize, usize, f32),
    /// -1 (side A) .. 1 (side B).
    Crossfader(f32),
    Side(DeckId, Side),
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
