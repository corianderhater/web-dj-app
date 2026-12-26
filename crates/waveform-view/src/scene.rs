use core_model::{CompiledGrid, Cue, CueKind, Grid, Ratio, WAVEFORM_RATE, next_shared_downbeat};
use serde::Deserialize;

pub const RULER: f32 = 30.0;
/// Room above and below a waveform for markers.
const PAD: f32 = 12.0;

/// Colours as sRGB from 0 to 1. The UI sends those of the chosen theme.
#[derive(Debug, Clone, Deserialize)]
pub struct Palette {
    pub bg: [f32; 3],
    pub ruler: [f32; 3],
    /// Playhead and beats: white on dark themes, dark on light ones.
    pub line: [f32; 3],
    pub shared: [f32; 3],
    pub deck1: [f32; 3],
    pub deck2: [f32; 3],
    pub low1: [f32; 3],
    pub low2: [f32; 3],
    pub mid: [f32; 3],
    pub high: [f32; 3],
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            bg: [0.043, 0.05, 0.063],
            ruler: [0.07, 0.08, 0.1],
            line: [1.0; 3],
            shared: [0.24, 0.88, 0.6],
            deck1: [0.31, 0.76, 1.0],
            deck2: [1.0, 0.62, 0.26],
            low1: [0.10, 0.36, 0.95],
            low2: [0.92, 0.32, 0.12],
            mid: [0.96, 0.70, 0.30],
            high: [0.97, 0.97, 1.0],
        }
    }
}

impl Palette {
    fn deck(&self, d: usize) -> [f32; 3] {
        if d == 0 { self.deck1 } else { self.deck2 }
    }

    pub fn low(&self, d: usize) -> [f32; 3] {
        if d == 0 { self.low1 } else { self.low2 }
    }
}

/// A filled rectangle in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Quad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
}

/// Where a waveform goes and which part of the track it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub y: f32,
    pub height: f32,
    /// Waveform column under the left edge, and columns per CSS pixel.
    pub first: f64,
    pub per_px: f64,
}

/// One deck in the engine's 60 Hz report.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct DeckFrame {
    pub position: f64,
    pub rate: f64,
    pub cue: f64,
    pub playing: bool,
    pub loop_start: f64,
    pub loop_end: f64,
    pub loop_active: bool,
    pub ratio: Ratio,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Frame {
    pub decks: [DeckFrame; 2],
    pub leader: Option<usize>,
    pub latency_ms: f64,
}

/// Follows the engine's position without its steps: the engine reports once per audio
/// buffer and the report arrives with jitter, but the picture has to move evenly.
#[derive(Debug, Clone, Copy, Default)]
struct Clock {
    position: f64,
    rate: f64,
    at: f64,
}

impl Clock {
    fn now(&self, t: f64) -> f64 {
        // A stalled engine must not let the picture run away.
        self.position + self.rate * (t - self.at).clamp(0.0, 0.25)
    }

    fn update(&mut self, heard: f64, rate: f64, t: f64) {
        let guess = self.now(t);
        let error = heard - guess;
        self.position = if rate == 0.0 || self.rate == 0.0 || error.abs() > 0.045 { heard } else { guess + error * 0.08 };
        self.rate = rate;
        self.at = t;
    }
}

#[derive(Default)]
struct Deck {
    columns: usize,
    grid: CompiledGrid,
    cues: Vec<Cue>,
    frame: Option<DeckFrame>,
    clock: Clock,
    /// Speed used for the time scale while the deck is stopped.
    idle_rate: f64,
}

pub struct Scene {
    pub palette: Palette,
    decks: [Deck; 2],
    leader: Option<usize>,
    pub width: f32,
    pub height: f32,
    /// Seconds of sound across the whole width.
    pub zoom: f64,
}

impl Default for Scene {
    fn default() -> Self {
        Self { palette: Palette::default(), decks: Default::default(), leader: None, width: 1.0, height: 1.0, zoom: 8.0 }
    }
}

impl Scene {
    pub fn set_track(&mut self, d: usize, columns: usize) {
        self.decks[d].columns = columns;
        self.decks[d].clock = Clock::default();
    }

    pub fn set_grid(&mut self, d: usize, grid: &Grid) {
        self.decks[d].grid = grid.compile();
    }

    pub fn set_cues(&mut self, d: usize, cues: Vec<Cue>) {
        self.decks[d].cues = cues;
    }

    pub fn set_idle_rate(&mut self, d: usize, rate: f64) {
        self.decks[d].idle_rate = rate;
    }

    /// `t` is any steady clock in seconds.
    pub fn frame(&mut self, f: &Frame, t: f64) {
        self.leader = f.leader;
        for (d, n) in self.decks.iter_mut().zip(f.decks) {
            let rate = if n.playing { n.rate } else { 0.0 };
            d.clock.update(n.position - rate * f.latency_ms / 1000.0, rate, t);
            d.frame = Some(n);
        }
    }

    /// Track seconds per second of real time. Drawing in real time makes the beats of
    /// two synced tracks line up on screen at any tempo.
    fn speed(&self, d: usize) -> f64 {
        let k = &self.decks[d];
        let r = if k.clock.rate > 0.05 { k.clock.rate } else { k.idle_rate };
        if r > 0.05 { r } else { 1.0 }
    }

    fn strip_box(&self, d: usize) -> (f32, f32) {
        let h = ((self.height - RULER) / 2.0).max(1.0);
        (if d == 0 { 0.0 } else { h + RULER }, h)
    }

    fn px_per_second(&self) -> f64 {
        self.width as f64 / self.zoom
    }

    /// Track time under a point of the canvas, for dragging and clicking.
    pub fn time_at(&self, d: usize, x: f32, t: f64) -> f64 {
        self.decks[d].clock.now(t) + (x - self.width / 2.0) as f64 / self.px_per_second() * self.speed(d)
    }

    pub fn strip(&self, d: usize, t: f64) -> Option<Strip> {
        if self.decks[d].columns == 0 {
            return None;
        }
        let (y, h) = self.strip_box(d);
        Some(Strip {
            y: y + PAD,
            height: (h - 2.0 * PAD).max(1.0),
            first: self.time_at(d, 0.0, t) * WAVEFORM_RATE,
            per_px: self.speed(d) / self.px_per_second() * WAVEFORM_RATE,
        })
    }

    /// Distances from now to the coming shared downbeats, in seconds, nearest first.
    /// Empty unless the decks run at matching tempos.
    pub fn shared(&self, t: f64, count: usize) -> Vec<f64> {
        let (a, b) = if self.leader == Some(1) { (1, 0) } else { (0, 1) };
        let (la, fb) = (&self.decks[a], &self.decks[b]);
        let (Some(lf), Some(ff)) = (la.frame, fb.frame) else { return vec![] };
        // A looping deck does not get to its next bars.
        if lf.loop_active || ff.loop_active {
            return vec![];
        }
        if la.clock.rate <= 0.0 || fb.clock.rate <= 0.0 || la.grid.is_empty() || fb.grid.is_empty() {
            return vec![];
        }
        let (ta, tb) = (la.clock.now(t), fb.clock.now(t));
        let beats = |g: &CompiledGrid, x: f64, r: f64| g.bpm_at(x) / 60.0 * r;
        let (ba, bb) = (beats(&la.grid, ta, la.clock.rate), beats(&fb.grid, tb, fb.clock.rate));
        // Unsynced decks at the same tempo by hand count as 1:1.
        let r = ff.ratio.value();
        if ba <= 0.0 || (bb / (ba * r) - 1.0).abs() > 0.004 {
            return vec![];
        }
        let (mut pa, mut pb) = (la.grid.pulse_at(ta), fb.grid.pulse_at(tb));
        let (mut out, mut gone) = (vec![], 0.0);
        while out.len() < count {
            let Some(d) = next_shared_downbeat(&la.grid, pa, &fb.grid, pb, ff.ratio, 512.0) else { break };
            out.push((gone + d) / ba);
            // Step just past it and look for the one after.
            let step = d + 0.5;
            (pa, pb, gone) = (pa + step, pb + step * r, gone + step);
        }
        out
    }

    pub fn quads(&self, t: f64) -> Vec<Quad> {
        let mut q = Quads(Vec::with_capacity(512));
        let mid = self.width / 2.0;
        let pps = self.px_per_second();
        for d in 0..2 {
            let k = &self.decks[d];
            let (y, h) = self.strip_box(d);
            let color = self.palette.deck(d);
            if k.columns == 0 {
                continue;
            }
            let (now, speed) = (k.clock.now(t), self.speed(d));
            let x_of = |time: f64| ((time - now) / speed * pps) as f32 + mid;
            // The side facing the ruler.
            let inner = if d == 0 { y + h - PAD } else { y };
            let outer = if d == 0 { y } else { y + h - PAD };

            if let Some(f) = k.frame.filter(|f| f.loop_end > f.loop_start) {
                let (a, b) = (x_of(f.loop_start), x_of(f.loop_end));
                let on = if f.loop_active { 0.22 } else { 0.07 };
                q.rect(a, y, b - a, h, self.palette.shared, on);
                if f.loop_active {
                    q.rect(a, y, 2.0, h, self.palette.shared, 0.9);
                    q.rect(b - 2.0, y, 2.0, h, self.palette.shared, 0.9);
                }
            }
            self.grid_lines(&mut q, d, &x_of, (y, h), (inner, outer), color);
            for c in &k.cues {
                let x = x_of(c.time);
                if x < -20.0 || x > self.width + 20.0 {
                    continue;
                }
                let rgb = c.color.map(|v| v as f32 / 255.0);
                q.rect(x - 1.0, y, 2.0, h, rgb, 0.95);
                if let CueKind::Hot(n) = c.kind {
                    q.rect(x, outer, 13.0, PAD, rgb, 1.0);
                    q.number(x + 4.0, outer + 2.0, n as i64 + 1, [0.05; 3], 1.0);
                }
            }
            if let Some(f) = k.frame {
                let x = x_of(f.cue);
                q.rect(x - 1.0, inner, 3.0, PAD, [1.0, 0.75, 0.2], 1.0);
            }
        }
        self.ruler(&mut q, t);
        if self.decks.iter().any(|d| d.columns > 0) {
            q.rect(mid - 1.0, 0.0, 2.0, self.height, self.palette.line, 0.95);
        }
        q.0
    }

    fn grid_lines(&self, q: &mut Quads, d: usize, x_of: &dyn Fn(f64) -> f32, (y, h): (f32, f32), (inner, outer): (f32, f32), color: [f32; 3]) {
        let k = &self.decks[d];
        if k.grid.is_empty() {
            return;
        }
        let now = k.clock.position;
        let span = self.zoom * self.speed(d) * 0.55;
        let from = k.grid.pulse_at(now - span).floor() as i64;
        let to = k.grid.pulse_at(now + span).ceil() as i64;
        let gap = self.width as f64 / (to - from).max(1) as f64;
        // Zoomed far out, single beats would only blur the picture.
        let (beats, groups) = (gap > 7.0, gap > 3.5);
        if to - from > 4000 {
            return;
        }
        for p in from..=to {
            let pos = k.grid.bar_pos(p as f64);
            let time = k.grid.time_of(p as f64);
            let x = x_of(time);
            if pos.beat == 0 {
                q.rect(x - 1.0, y, 2.0, h, color, 0.85);
                q.rect(x - 1.0, inner, 5.0, PAD, color, 0.9);
                if gap * pos.beats as f64 > 34.0 {
                    q.number(x + 7.0, inner + 2.0, pos.bar + 1, color, 0.85);
                }
                continue;
            }
            let accent = k.grid.meter_at(time + 1e-4).is_some_and(|m| m.is_accent(pos.beat));
            if accent && groups {
                q.rect(x - 0.5, y + PAD * 0.6, 1.5, h - PAD * 1.2, self.palette.line, 0.42);
                q.rect(x - 1.0, inner + PAD * 0.3, 3.0, PAD * 0.4, self.palette.line, 0.6);
            } else if beats {
                q.rect(x - 0.5, y + PAD, 1.0, h - PAD * 2.0, self.palette.line, 0.2);
                q.rect(x - 0.5, if d == 0 { inner } else { inner + PAD - 3.0 }, 1.0, 3.0, self.palette.line, 0.4);
            }
        }
        let _ = outer;
    }

    fn ruler(&self, q: &mut Quads, t: f64) {
        let (_, h) = self.strip_box(0);
        q.rect(0.0, h, self.width, RULER, self.palette.ruler, 1.0);
        let (mid, pps) = (self.width / 2.0, self.px_per_second());
        for d in 0..2 {
            let k = &self.decks[d];
            if k.columns == 0 || k.grid.is_empty() {
                continue;
            }
            let (now, speed) = (k.clock.now(t), self.speed(d));
            let half = RULER / 2.0;
            let y = if d == 0 { h } else { h + half };
            let end = now + self.zoom * 0.5 * speed;
            let mut p = k.grid.downbeat_before(k.grid.pulse_at(now - self.zoom * 0.5 * speed));
            for _ in 0..2000 {
                let time = k.grid.time_of(p);
                if time > end {
                    break;
                }
                let x = ((time - now) / speed * pps) as f32 + mid;
                q.rect(x - 1.0, y + 2.0, 2.0, half - 4.0, self.palette.deck(d), 0.8);
                p = k.grid.downbeat_after(p + 0.5);
            }
        }
        for (i, s) in self.shared(t, 6).into_iter().enumerate() {
            let x = (s * pps) as f32 + mid;
            if x > self.width {
                break;
            }
            let a = if i == 0 { 1.0 } else { 0.55 };
            q.rect(x - 2.0, h - 6.0, 4.0, RULER + 12.0, self.palette.shared, a);
            q.rect(x - 6.0, h + RULER / 2.0 - 4.0, 12.0, 8.0, self.palette.shared, a);
        }
    }
}

struct Quads(Vec<Quad>);

/// 3 x 5 pixel digits, one row per three bits, top row first.
const DIGITS: [u16; 10] = [
    0b111_101_101_101_111, 0b010_110_010_010_111, 0b111_001_111_100_111, 0b111_001_111_001_111, 0b101_101_111_001_001,
    0b111_100_111_001_111, 0b111_100_111_101_111, 0b111_001_010_010_010, 0b111_101_111_101_111, 0b111_101_111_001_111,
];

impl Quads {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: [f32; 3], a: f32) {
        self.0.push(Quad { rect: [x, y, w, h], color: [c[0], c[1], c[2], a] });
    }

    fn number(&mut self, mut x: f32, y: f32, n: i64, c: [f32; 3], a: f32) {
        const S: f32 = 1.6;
        if n < 0 {
            self.rect(x, y + 2.0 * S, 2.0 * S, S, c, a);
            x += 3.0 * S;
        }
        for ch in n.unsigned_abs().to_string().bytes() {
            let bits = DIGITS[(ch - b'0') as usize];
            for i in 0..15 {
                if bits >> (14 - i) & 1 == 1 {
                    self.rect(x + (i % 3) as f32 * S, y + (i / 3) as f32 * S, S, S, c, a);
                }
            }
            x += 4.0 * S;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_model::Meter;

    fn deck(position: f64, rate: f64, ratio: Ratio) -> DeckFrame {
        DeckFrame { position, rate, cue: 0.0, playing: rate > 0.0, loop_start: 0.0, loop_end: 0.0, loop_active: false, ratio }
    }

    fn scene(a: Meter, b: Meter, ratio: Ratio, rate_b: f64) -> Scene {
        let mut s = Scene { width: 1600.0, height: 330.0, ..Default::default() };
        s.set_track(0, 30000);
        s.set_track(1, 30000);
        s.set_grid(0, &Grid::constant(0.0, 120.0, a));
        s.set_grid(1, &Grid::constant(0.0, 120.0, b));
        let one = Ratio::new(1, 1);
        s.frame(&Frame { decks: [deck(10.0, 1.0, one), deck(10.0 * rate_b, rate_b, ratio)], leader: Some(0), latency_ms: 0.0 }, 0.0);
        s
    }

    #[test]
    fn shared_downbeats_of_four_and_seven() {
        let s = scene(Meter::new(4, 4), Meter::new(7, 4), Ratio::new(1, 1), 1.0);
        // 10 s = pulse 20; bars of 4 and 7 meet at pulses 28 and 56.
        let got = s.shared(0.0, 2);
        assert!((got[0] - 4.0).abs() < 1e-6 && (got[1] - 18.0).abs() < 1e-6, "{got:?}");
        // 3:2: deck 2 runs three pulses for two of deck 1.
        let s = scene(Meter::new(4, 4), Meter::new(3, 4), Ratio::new(3, 2), 1.5);
        assert!(s.shared(0.0, 1)[0] < 2.1);
        // Different tempos never lock.
        assert!(scene(Meter::new(4, 4), Meter::new(4, 4), Ratio::new(1, 1), 1.03).shared(0.0, 1).is_empty());
    }

    #[test]
    fn the_clock_is_smooth_under_jitter_and_follows_jumps() {
        let mut c = Clock::default();
        c.update(5.0, 1.0, 0.0);
        let (mut last, mut worst) = (c.now(0.0), 0.0f64);
        for i in 1..600 {
            let t = i as f64 / 60.0;
            // 10 ms buffers.
            c.update(5.0 + (t / 0.01).floor() * 0.01, 1.0, t);
            let now = c.now(t);
            if i > 60 {
                worst = worst.max((now - last - 1.0 / 60.0).abs());
            }
            last = now;
        }
        assert!(worst < 0.001, "{worst}");
        c.update(100.0, 1.0, 10.0);
        assert_eq!(c.now(10.0), 100.0);
        assert!(c.now(20.0) <= 100.25);
    }

    #[test]
    fn layout_and_picking() {
        let s = scene(Meter::grouped(7, 8, &[2, 2, 3]), Meter::new(4, 4), Ratio::new(1, 1), 1.0);
        assert!((s.time_at(0, 800.0, 0.0) - 10.0).abs() < 1e-9);
        assert!((s.time_at(0, 1600.0, 0.0) - 14.0).abs() < 1e-9);
        let st = s.strip(0, 0.0).unwrap();
        assert!((st.first - 900.0).abs() < 1e-6 && (st.per_px - 0.75).abs() < 1e-9);
        let q = s.quads(0.0);
        assert!(q.len() > 40 && q.len() < 1500, "{}", q.len());
        assert!(Scene::default().quads(0.0).len() == 1);
    }
}
