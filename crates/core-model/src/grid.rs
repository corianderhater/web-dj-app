//! Meter-aware beatgrid.
//!
//! A [`Grid`] is a list of sections. Each section has a start time, a pulse rate
//! and a [`Meter`]. The *pulse* is whatever the meter counts: the quarter note in
//! 3/4, the eighth note in 7/8. Everything bar-based in the app goes through
//! [`CompiledGrid`], which answers time <-> pulse <-> bar questions without
//! allocating, so the audio thread can use it directly.

use serde::{Deserialize, Serialize};

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 999.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    /// Pulses per bar.
    pub beats: u8,
    /// Note value of one pulse (4 = quarter, 8 = eighth).
    pub unit: u8,
    /// Optional accent grouping, for example 2+2+3. Empty means ungrouped.
    #[serde(default)]
    pub grouping: Vec<u8>,
}

impl Meter {
    pub fn new(beats: u8, unit: u8) -> Self {
        Self { beats: beats.max(1), unit, grouping: Vec::new() }
    }

    pub fn grouped(beats: u8, unit: u8, grouping: &[u8]) -> Self {
        Self { beats: beats.max(1), unit, grouping: grouping.to_vec() }.sanitized()
    }

    pub fn is_common_time(&self) -> bool {
        self.beats == 4 && self.unit == 4
    }

    /// Drops a grouping that does not add up to the bar length.
    pub fn sanitized(mut self) -> Self {
        self.beats = self.beats.clamp(1, 32);
        if !matches!(self.unit, 1 | 2 | 4 | 8 | 16 | 32) {
            self.unit = 4;
        }
        let sum: u32 = self.grouping.iter().map(|&g| g as u32).sum();
        if sum != self.beats as u32 || self.grouping.contains(&0) {
            self.grouping.clear();
        }
        self
    }

    /// True when `beat` (0-based) starts a group. Beat 0 always does.
    pub fn is_accent(&self, beat: u32) -> bool {
        if beat == 0 {
            return true;
        }
        let mut at = 0u32;
        for &g in &self.grouping {
            if at == beat {
                return true;
            }
            at += g as u32;
        }
        false
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new(4, 4)
    }
}

impl std::fmt::Display for Meter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.beats, self.unit)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridSection {
    /// Time of the section's first pulse, in seconds.
    pub start: f64,
    /// Pulses per minute.
    pub bpm: f64,
    pub meter: Meter,
    /// Position of the first pulse inside its bar, 0-based.
    #[serde(default)]
    pub phase: u8,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Grid {
    pub sections: Vec<GridSection>,
}

impl Grid {
    pub fn constant(start: f64, bpm: f64, meter: Meter) -> Self {
        Self { sections: vec![GridSection { start, bpm, meter, phase: 0 }] }
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    /// Sorts sections and clamps values so that compiling can never divide by
    /// zero or go backwards. Grids arrive from files and from the UI.
    pub fn sanitized(mut self) -> Self {
        self.sections.retain(|s| s.start.is_finite() && s.bpm.is_finite() && s.bpm > 0.0);
        self.sections.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.sections.dedup_by(|b, a| (b.start - a.start).abs() < 1e-3);
        for s in &mut self.sections {
            s.bpm = s.bpm.clamp(MIN_BPM, MAX_BPM);
            s.meter = std::mem::take(&mut s.meter).sanitized();
            s.phase %= s.meter.beats;
        }
        self
    }

    /// Builds a 4/4 grid from explicit beat times (`(seconds, beat in bar 1..=4)`),
    /// as found in Rekordbox files. Runs of equal tempo collapse into one section;
    /// no beat moves by more than `tolerance` seconds.
    pub fn from_beats(beats: &[(f64, u8)], tolerance: f64) -> Self {
        let mut sections = Vec::new();
        let mut i = 0;
        while i + 1 < beats.len() {
            // Longest run from i that one straight line fits. The line must also end
            // exactly on the run's last beat, because that is where the next section
            // starts, so a run only counts when its own average slope is in range.
            let (t0, b0) = beats[i];
            let (mut lo, mut hi) = (0.0f64, f64::MAX);
            let mut end = i + 1;
            for (k, &(t, _)) in beats.iter().enumerate().skip(i + 1) {
                let n = (k - i) as f64;
                (lo, hi) = (lo.max((t - t0 - tolerance) / n), hi.min((t - t0 + tolerance) / n));
                if lo > hi {
                    break;
                }
                if (lo..=hi).contains(&((t - t0) / n)) {
                    end = k;
                }
            }
            let period = ((beats[end].0 - t0) / (end - i) as f64).max(1e-3);
            sections.push(GridSection {
                start: t0,
                bpm: 60.0 / period,
                meter: Meter::default(),
                phase: b0.saturating_sub(1) % 4,
            });
            if end + 1 >= beats.len() {
                break;
            }
            i = end;
        }
        Self { sections }.sanitized()
    }

    pub fn compile(&self) -> CompiledGrid {
        CompiledGrid::new(self)
    }

    /// Index of the section that contains `time`.
    pub fn section_at(&self, time: f64) -> usize {
        self.sections.partition_point(|s| s.start <= time).saturating_sub(1)
    }

    /// Applies `meter` to the whole track. Every pulse keeps its time; only the
    /// bar numbering changes. The current first downbeat stays a downbeat.
    pub fn set_meter(&mut self, meter: Meter) {
        self.renumber(0, meter, None);
    }

    /// Applies `meter` from the pulse nearest `time` onwards, which becomes a downbeat.
    pub fn set_meter_from(&mut self, time: f64, meter: Meter) {
        if self.sections.is_empty() {
            return;
        }
        let idx = self.split_at(time);
        self.renumber(idx, meter, Some(0));
    }

    /// Makes the pulse nearest `time` beat 1, for the run of sections sharing its meter.
    pub fn set_downbeat(&mut self, time: f64) {
        if self.sections.is_empty() {
            return;
        }
        let c = self.compile();
        let target = c.pulse_at(time).round();
        let idx = c.section_of_pulse(target);
        let meter = self.sections[idx].meter.clone();
        let mut first = idx;
        while first > 0 && self.sections[first - 1].meter == meter {
            first -= 1;
        }
        let beats = meter.beats as f64;
        let phase = (c.sections[first].first_pulse - target).rem_euclid(beats) as u8;
        let mut last = idx;
        while last + 1 < self.sections.len() && self.sections[last + 1].meter == meter {
            last += 1;
        }
        for (k, s) in self.sections.iter_mut().enumerate().take(last + 1).skip(first) {
            let offset = c.sections[k].first_pulse - c.sections[first].first_pulse;
            s.phase = (phase as f64 + offset).rem_euclid(beats) as u8;
        }
    }

    pub fn shift(&mut self, seconds: f64) {
        for s in &mut self.sections {
            s.start += seconds;
        }
    }

    /// Multiplies the pulse rate (2.0 doubles, 0.5 halves) and keeps the meter.
    pub fn scale_tempo(&mut self, factor: f64) {
        for s in &mut self.sections {
            s.bpm = (s.bpm * factor).clamp(MIN_BPM, MAX_BPM);
        }
    }

    /// Gives the first section this tempo and changes the others in proportion. A track
    /// without a grid gets one from its start.
    pub fn set_tempo(&mut self, bpm: f64) {
        match self.sections.first().map(|s| s.bpm) {
            Some(old) => {
                self.scale_tempo(bpm / old);
                self.sections[0].bpm = bpm;
            }
            None => *self = Self::constant(0.0, bpm, Meter::default()),
        }
    }

    /// Splits at the pulse nearest `time` and returns the new section's index.
    fn split_at(&mut self, time: f64) -> usize {
        let c = self.compile();
        let pulse = c.pulse_at(time).round();
        let idx = c.section_of_pulse(pulse);
        let at = c.time_of(pulse);
        if (at - self.sections[idx].start).abs() < 1e-3 {
            return idx;
        }
        let bar = c.bar_pos(pulse);
        let old = &self.sections[idx];
        let new = GridSection {
            start: at,
            bpm: old.bpm,
            meter: old.meter.clone(),
            phase: bar.beat as u8,
        };
        if at < old.start {
            self.sections.insert(idx, new);
            idx
        } else {
            self.sections.insert(idx + 1, new);
            idx + 1
        }
    }

    fn renumber(&mut self, from: usize, meter: Meter, phase: Option<u8>) {
        if self.sections.is_empty() {
            return;
        }
        let meter = meter.sanitized();
        let c = self.compile();
        let old = &self.sections[from];
        // Pulses from the section start to its first downbeat under the old meter.
        let to_downbeat = (old.meter.beats - old.phase % old.meter.beats) % old.meter.beats;
        let phase = phase.unwrap_or_else(|| {
            (-(to_downbeat as i32)).rem_euclid(meter.beats as i32) as u8
        });
        let base = c.sections[from].first_pulse;
        for (k, s) in self.sections.iter_mut().enumerate().skip(from) {
            let offset = c.sections[k].first_pulse - base;
            s.phase = (phase as f64 + offset).rem_euclid(meter.beats as f64) as u8;
            s.meter = meter.clone();
        }
    }
}

/// Where a pulse falls in its bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarPos {
    /// Bar number, 0-based from the first section. Negative before the grid starts.
    pub bar: i64,
    /// Beat inside the bar, 0-based.
    pub beat: u32,
    /// Bar length in pulses.
    pub beats: u32,
}

#[derive(Debug, Clone)]
pub struct CompiledSection {
    pub start: f64,
    pub period: f64,
    /// Pulse number of the section's first pulse, counted from the first section.
    pub first_pulse: f64,
    /// Pulses in this section; infinite for the last one.
    pub pulses: f64,
    /// Number of the bar that contains the section's first pulse.
    pub first_bar: i64,
    pub phase: u32,
    pub meter: Meter,
}

#[derive(Debug, Clone, Default)]
pub struct CompiledGrid {
    pub sections: Vec<CompiledSection>,
}

impl CompiledGrid {
    pub fn new(grid: &Grid) -> Self {
        let grid = grid.clone().sanitized();
        let n = grid.sections.len();
        let mut out: Vec<CompiledSection> = Vec::with_capacity(n);
        let (mut pulse, mut bar) = (0.0, 0i64);
        for (i, s) in grid.sections.iter().enumerate() {
            let nominal = 60.0 / s.bpm;
            // The section must hold a whole number of pulses, so its period is
            // stretched by a fraction of a pulse to meet the next section exactly.
            let (pulses, period) = match grid.sections.get(i + 1) {
                Some(next) => {
                    let span = next.start - s.start;
                    let count = (span / nominal).round().max(1.0);
                    (count, span / count)
                }
                None => (f64::INFINITY, nominal),
            };
            let beats = s.meter.beats as i64;
            out.push(CompiledSection {
                start: s.start,
                period,
                first_pulse: pulse,
                pulses,
                first_bar: bar,
                phase: s.phase as u32,
                meter: s.meter.clone(),
            });
            if pulses.is_finite() {
                let end = s.phase as i64 + pulses as i64;
                // A cut-short bar still counts, so the next downbeat gets a new number.
                let next_phase = grid.sections[i + 1].phase as i64;
                bar += if next_phase == 0 { (end + beats - 1) / beats } else { end / beats };
                pulse += pulses;
            }
        }
        Self { sections: out }
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    fn section_at(&self, time: f64) -> &CompiledSection {
        let i = self.sections.partition_point(|s| s.start <= time);
        &self.sections[i.saturating_sub(1)]
    }

    pub fn section_of_pulse(&self, pulse: f64) -> usize {
        self.sections.partition_point(|s| s.first_pulse <= pulse + 1e-9).saturating_sub(1)
    }

    /// Fractional pulse number at `time`. Extends backwards before the first section.
    pub fn pulse_at(&self, time: f64) -> f64 {
        if self.sections.is_empty() {
            return 0.0;
        }
        let s = self.section_at(time);
        s.first_pulse + (time - s.start) / s.period
    }

    pub fn time_of(&self, pulse: f64) -> f64 {
        if self.sections.is_empty() {
            return 0.0;
        }
        let s = &self.sections[self.section_of_pulse(pulse)];
        s.start + (pulse - s.first_pulse) * s.period
    }

    pub fn bpm_at(&self, time: f64) -> f64 {
        if self.sections.is_empty() { 0.0 } else { 60.0 / self.section_at(time).period }
    }

    pub fn meter_at(&self, time: f64) -> Option<&Meter> {
        if self.sections.is_empty() { None } else { Some(&self.section_at(time).meter) }
    }

    /// Bar position of the pulse at or before `pulse`.
    pub fn bar_pos(&self, pulse: f64) -> BarPos {
        if self.sections.is_empty() {
            return BarPos { bar: 0, beat: 0, beats: 4 };
        }
        let s = &self.sections[self.section_of_pulse(pulse)];
        let beats = s.meter.beats as i64;
        let k = (pulse - s.first_pulse + 1e-6).floor() as i64 + s.phase as i64;
        BarPos {
            bar: s.first_bar + k.div_euclid(beats),
            beat: k.rem_euclid(beats) as u32,
            beats: beats as u32,
        }
    }

    /// Pulse number of the downbeat at or before `pulse`.
    pub fn downbeat_before(&self, pulse: f64) -> f64 {
        let whole = (pulse + 1e-6).floor();
        whole - self.bar_pos(whole).beat as f64
    }

    /// Pulse number of the first downbeat strictly after `pulse`.
    pub fn downbeat_after(&self, pulse: f64) -> f64 {
        let whole = (pulse + 1e-6).floor();
        let b = self.bar_pos(whole);
        let next = whole + (b.beats - b.beat) as f64;
        // A meter change can cut the bar short.
        if let Some(s) = self.sections.get(self.section_of_pulse(whole) + 1)
            && s.first_pulse < next
        {
            if s.phase == 0 {
                return s.first_pulse;
            }
            return s.first_pulse + (s.meter.beats as u32 - s.phase) as f64;
        }
        next
    }

    /// Pulse reached by moving `bars` whole bars from `pulse`, keeping the position
    /// inside the bar where the target bar is long enough.
    pub fn move_bars(&self, pulse: f64, bars: i32) -> f64 {
        let down = self.downbeat_before(pulse);
        let offset = pulse - down;
        let mut at = down;
        for _ in 0..bars.unsigned_abs().min(256) {
            at = if bars > 0 { self.downbeat_after(at) } else { self.downbeat_before(at - 1.0) };
        }
        at + offset
    }
}

/// Follower pulses per leader pulses, for ratio sync. `3:2` fits three follower
/// pulses into two leader pulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ratio {
    pub num: u8,
    pub den: u8,
}

impl Ratio {
    pub const ONE: Ratio = Ratio { num: 1, den: 1 };

    pub fn new(num: u8, den: u8) -> Self {
        let (num, den) = (num.clamp(1, 32), den.clamp(1, 32));
        let (mut a, mut b) = (num, den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Self { num: num / a, den: den / a }
    }

    pub fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

/// Finds when both tracks next have a downbeat together, given both positions in
/// pulses and the pulse ratio they are locked at. Returns the distance in pulses
/// of track `a`, or `None` if they never meet within `max_pulses`.
pub fn next_shared_downbeat(
    a: &CompiledGrid,
    a_pulse: f64,
    b: &CompiledGrid,
    b_pulse: f64,
    ratio: Ratio,
    max_pulses: f64,
) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let r = ratio.value();
    // Locked decks sit within a few milliseconds of each other, not exactly on it.
    let tolerance = 0.12;
    let mut at = a_pulse - 0.05;
    loop {
        at = a.downbeat_after(at);
        let d = at - a_pulse;
        if d > max_pulses {
            return None;
        }
        let bp = b_pulse + d * r;
        let near = bp.round();
        if (bp - near).abs() < tolerance && b.bar_pos(near).beat == 0 {
            return Some(d.max(0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn seven_eight_bars_and_grouping() {
        let g = Grid::constant(1.0, 240.0, Meter::grouped(7, 8, &[2, 2, 3])).compile();
        close(g.time_of(7.0), 1.0 + 7.0 * 0.25);
        assert_eq!(g.bar_pos(13.0), BarPos { bar: 1, beat: 6, beats: 7 });
        assert_eq!(g.bar_pos(14.0).bar, 2);
        assert_eq!(g.bar_pos(-1.0), BarPos { bar: -1, beat: 6, beats: 7 });
        let m = Meter::grouped(7, 8, &[2, 2, 3]);
        let accents: Vec<u32> = (0..7).filter(|&b| m.is_accent(b)).collect();
        assert_eq!(accents, [0, 2, 4]);
        assert!(Meter::grouped(7, 8, &[2, 2]).grouping.is_empty());
    }

    #[test]
    fn meter_change_inside_a_track() {
        let mut g = Grid::constant(0.0, 120.0, Meter::new(4, 4));
        // 4 bars of 4/4, then 7/4 from pulse 16.
        g.set_meter_from(8.02, Meter::new(7, 4));
        assert_eq!(g.sections.len(), 2);
        let c = g.compile();
        close(c.sections[1].start, 8.0);
        assert_eq!(c.bar_pos(15.0), BarPos { bar: 3, beat: 3, beats: 4 });
        assert_eq!(c.bar_pos(16.0), BarPos { bar: 4, beat: 0, beats: 7 });
        assert_eq!(c.bar_pos(23.0), BarPos { bar: 5, beat: 0, beats: 7 });
        close(c.downbeat_after(12.0), 16.0);
        close(c.move_bars(12.0, 2), 23.0);
        close(c.move_bars(23.0, -2), 12.0);
    }

    #[test]
    fn changing_meter_never_moves_a_beat() {
        let beats: Vec<(f64, u8)> =
            (0..64).map(|i| (0.3 + i as f64 * 0.5 + (i as f64 * 0.2).sin() * 0.02, (i % 4 + 1) as u8)).collect();
        let mut g = Grid::from_beats(&beats, 0.002);
        let before: Vec<f64> = { let c = g.compile(); (0..60).map(|p| c.time_of(p as f64)).collect() };
        for (p, t) in before.iter().enumerate() {
            assert!((t - beats[p].0).abs() < 0.003, "beat {p} moved");
        }
        g.set_meter(Meter::new(5, 4));
        let c = g.compile();
        for (p, t) in before.iter().enumerate() {
            close(c.time_of(p as f64), *t);
            assert_eq!(c.bar_pos(p as f64).beat, p as u32 % 5);
        }
    }

    #[test]
    fn constant_rekordbox_grid_becomes_one_section() {
        // Rekordbox stores whole milliseconds.
        let beats: Vec<(f64, u8)> = (0..600)
            .map(|i| (((0.123 + i as f64 * 60.0 / 127.5) * 1000.0f64).round() / 1000.0, ((i + 2) % 4 + 1) as u8))
            .collect();
        let g = Grid::from_beats(&beats, 0.0015);
        assert_eq!(g.sections.len(), 1);
        assert!((g.sections[0].bpm - 127.5).abs() < 0.001);
        assert_eq!(g.compile().bar_pos(2.0).beat, 0);
    }

    #[test]
    fn downbeat_can_be_tapped() {
        let mut g = Grid::constant(0.0, 120.0, Meter::new(3, 4));
        g.set_downbeat(1.01); // pulse 2
        let c = g.compile();
        assert_eq!(c.bar_pos(2.0).beat, 0);
        assert_eq!(c.bar_pos(5.0).beat, 0);
        assert_eq!(c.bar_pos(0.0).beat, 1);
    }

    #[test]
    fn four_four_against_seven_eight_meets_every_28_pulses() {
        let a = Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile();
        let b = Grid::constant(0.0, 120.0, Meter::new(7, 8)).compile();
        let d = |p: f64| next_shared_downbeat(&a, p, &b, p, Ratio::ONE, 512.0).unwrap();
        close(d(1.0), 27.0);
        close(d(27.5), 0.5);
        close(d(29.0), 27.0);
    }

    #[test]
    fn shared_downbeat_with_ratio_and_without_solution() {
        // Three pulses of the 6/8 track fill two of the 4/4 track.
        let a = Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile();
        let b = Grid::constant(0.0, 180.0, Meter::new(6, 8)).compile();
        close(next_shared_downbeat(&a, 1.0, &b, 1.5, Ratio::new(3, 2), 512.0).unwrap(), 3.0);
        // 4/4 against 4/4 one beat apart never meets.
        let c = Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile();
        assert_eq!(next_shared_downbeat(&a, 0.5, &c, 1.5, Ratio::ONE, 512.0), None);
    }

    #[test]
    fn hostile_grids_are_cleaned() {
        let g = Grid {
            sections: vec![
                GridSection { start: 5.0, bpm: 0.0, meter: Meter::new(4, 4), phase: 0 },
                GridSection { start: f64::NAN, bpm: 120.0, meter: Meter::new(4, 4), phase: 0 },
                GridSection {
                    start: 1.0,
                    bpm: 1e9,
                    meter: Meter { beats: 0, unit: 3, grouping: vec![0] },
                    phase: 200,
                },
            ],
        };
        let c = g.compile();
        assert_eq!(c.sections.len(), 1);
        assert!(c.pulse_at(100.0).is_finite());
        assert!(Grid::default().compile().is_empty());
    }

    #[test]
    fn typed_tempo_keeps_the_proportions() {
        let mut g = Grid::constant(1.0, 100.0, Meter::new(3, 4));
        g.sections.push(GridSection { start: 10.0, bpm: 110.0, meter: Meter::new(3, 4), phase: 0 });
        g.set_tempo(200.0);
        assert_eq!((g.sections[0].start, g.sections[0].bpm), (1.0, 200.0));
        assert!((g.sections[1].bpm - 220.0).abs() < 1e-9);
        let mut none = Grid::default();
        none.set_tempo(128.0);
        assert_eq!(none, Grid::constant(0.0, 128.0, Meter::default()));
    }
}
