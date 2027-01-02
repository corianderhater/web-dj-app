use crate::DECKS;
use core_model::Ratio;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

#[derive(Default)]
pub struct AtomicF64(AtomicU64);
impl AtomicF64 {
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
}

#[derive(Default)]
pub struct AtomicF32(AtomicU32);
impl AtomicF32 {
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    /// Keeps the maximum until [`take`](Self::take).
    pub fn raise(&self, v: f32) {
        if v > self.get() {
            self.set(v);
        }
    }
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

#[derive(Default)]
pub(crate) struct DeckShared {
    pub position: AtomicF64,
    pub rate: AtomicF64,
    /// Speed without pitch bend, also while stopped.
    pub tempo: AtomicF64,
    pub pulse: AtomicF64,
    pub cue: AtomicF64,
    pub loop_start: AtomicF64,
    pub loop_end: AtomicF64,
    pub loop_active: AtomicBool,
    pub playing: AtomicBool,
    pub level: AtomicF32,
    pub gain: AtomicF32,
    /// Numerator in the high half, denominator in the low half.
    pub ratio: AtomicU32,
}

/// Written by the audio thread, read by everyone else.
#[derive(Default)]
pub struct Shared {
    pub(crate) decks: [DeckShared; DECKS],
    pub(crate) leader: AtomicU32,
    pub(crate) next_leader: AtomicU32,
    pub(crate) clock_bpm: AtomicF64,
    pub(crate) clock_beat: AtomicF64,
    pub(crate) clock_beats: AtomicU32,
    pub(crate) clock_leads: AtomicBool,
    pub(crate) master_l: AtomicF32,
    pub(crate) master_r: AtomicF32,
    pub(crate) load: AtomicF32,
    pub(crate) record_dropped: AtomicU64,
    pub(crate) underruns: AtomicU64,
    pub(crate) latency_ms: AtomicF32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DeckState {
    /// Seconds.
    pub position: f64,
    /// Current speed including sync and pitch bend. 0 when stopped.
    pub rate: f64,
    pub pulse: f64,
    pub cue: f64,
    pub playing: bool,
    pub loop_start: f64,
    pub loop_end: f64,
    pub loop_active: bool,
    pub level: f32,
    /// Fader times crossfader: how much of this deck reaches the master.
    pub gain: f32,
    /// Ratio in effect while synced.
    pub ratio: Ratio,
}

/// The clock decks can follow instead of a master deck.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ClockState {
    /// While a deck leads, the tempo of that deck.
    pub bpm: f64,
    /// Beats since the bar started.
    pub beat: f64,
    /// Beats in a bar.
    pub beats: u32,
    pub leads: bool,
}

impl Shared {
    pub fn clock(&self) -> ClockState {
        ClockState {
            bpm: self.clock_bpm.get(),
            beat: self.clock_beat.get(),
            beats: self.clock_beats.load(Relaxed),
            leads: self.clock_leads.load(Relaxed),
        }
    }

    /// Reading resets the peak meters, so only one place should poll this.
    pub fn deck(&self, i: usize) -> DeckState {
        let d = &self.decks[i];
        let r = d.ratio.load(Relaxed);
        DeckState {
            position: d.position.get(),
            rate: d.rate.get(),
            pulse: d.pulse.get(),
            cue: d.cue.get(),
            playing: d.playing.load(Relaxed),
            loop_start: d.loop_start.get(),
            loop_end: d.loop_end.get(),
            loop_active: d.loop_active.load(Relaxed),
            level: d.level.take(),
            gain: d.gain.get(),
            ratio: Ratio { num: (r >> 16).max(1) as u8, den: (r & 0xffff).max(1) as u8 },
        }
    }

    /// Position without touching the meters.
    pub fn position(&self, i: usize) -> f64 {
        self.decks[i].position.get()
    }

    pub fn playing(&self, i: usize) -> bool {
        self.decks[i].playing.load(Relaxed)
    }

    /// Current speed, 0 when stopped.
    pub fn rate(&self, i: usize) -> f64 {
        self.decks[i].rate.get()
    }

    /// Speed without pitch bend, also while stopped.
    pub fn tempo(&self, i: usize) -> f64 {
        self.decks[i].tempo.get()
    }

    pub fn cue(&self, i: usize) -> f64 {
        self.decks[i].cue.get()
    }

    /// Active or last loop as start and end in seconds.
    pub fn loop_range(&self, i: usize) -> (f64, f64, bool) {
        let d = &self.decks[i];
        (d.loop_start.get(), d.loop_end.get(), d.loop_active.load(Relaxed))
    }

    pub fn gain(&self, i: usize) -> f32 {
        self.decks[i].gain.get()
    }

    pub fn leader(&self) -> Option<usize> {
        (self.leader.load(Relaxed) as usize).checked_sub(1)
    }

    /// A stopped deck that takes the lead as soon as it plays.
    pub fn next_leader(&self) -> Option<usize> {
        (self.next_leader.load(Relaxed) as usize).checked_sub(1)
    }

    pub fn master_peaks(&self) -> [f32; 2] {
        [self.master_l.take(), self.master_r.take()]
    }

    /// Share of the buffer time spent rendering, 1.0 = no headroom left.
    pub fn load(&self) -> f32 {
        self.load.take()
    }

    pub fn record_dropped(&self) -> u64 {
        self.record_dropped.load(Relaxed)
    }

    pub fn underruns(&self) -> u64 {
        self.underruns.load(Relaxed)
    }

    pub fn latency_ms(&self) -> f32 {
        self.latency_ms.get()
    }
}
