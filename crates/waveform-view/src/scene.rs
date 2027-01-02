use core_model::{CompiledGrid, Cue, CueKind, Grid, Ratio, WAVEFORM_RATE, next_shared_downbeat};
use serde::Deserialize;

pub const DECKS: usize = 16;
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
    /// One per deck; they start again when there are more decks.
    pub deck: Vec<[f32; 3]>,
    pub low: Vec<[f32; 3]>,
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
            deck: vec![[0.31, 0.76, 1.0], [1.0, 0.62, 0.26], [0.72, 0.58, 1.0], [1.0, 0.5, 0.74]],
            low: vec![[0.10, 0.36, 0.95], [0.92, 0.32, 0.12], [0.45, 0.28, 0.88], [0.80, 0.18, 0.48]],
            mid: [0.96, 0.70, 0.30],
            high: [0.97, 0.97, 1.0],
        }
    }
}

impl Palette {
    fn deck(&self, d: usize) -> [f32; 3] {
        nth(&self.deck, d)
    }

    pub fn low(&self, d: usize) -> [f32; 3] {
        nth(&self.low, d)
    }
}

fn nth(colors: &[[f32; 3]], d: usize) -> [f32; 3] {
    colors.get(d % colors.len().max(1)).copied().unwrap_or([0.5; 3])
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
    pub decks: [DeckFrame; DECKS],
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
    decks: [Deck; DECKS],
    /// Decks on screen from top to bottom, and how many of them are above the ruler.
    order: Vec<usize>,
    above: usize,
    leader: Option<usize>,
    pub width: f32,
    pub height: f32,
    /// Seconds of sound across the whole width.
    pub zoom: f64,
}

impl Default for Scene {
    fn default() -> Self {
        Self { palette: Palette::default(), decks: Default::default(), order: vec![0, 1], above: 1, leader: None, width: 1.0, height: 1.0, zoom: 8.0 }
    }
}

impl Scene {
    /// Chooses the decks above and below the ruler, both from top to bottom.
    pub fn show(&mut self, above: &[usize], below: &[usize]) {
        self.order = above.iter().chain(below).copied().filter(|&d| d < DECKS).collect();
        self.above = above.iter().filter(|&&d| d < DECKS).count();
    }

    /// The deck under a point of the canvas.
    pub fn deck_at(&self, y: f32) -> usize {
        let hit = |d: &&usize| self.strip_box(**d).is_some_and(|(top, h)| y >= top && y < top + h);
        // The ruler belongs to nobody; a press on it goes to the deck above.
        self.order.iter().find(hit).or(self.order.get(self.above.saturating_sub(1))).copied().unwrap_or(0)
    }

    fn upper(&self, d: usize) -> bool {
        self.order[..self.above].contains(&d)
    }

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

    /// Top and height of a deck's strip, if it is on screen.
    fn strip_box(&self, d: usize) -> Option<(f32, f32)> {
        let at = self.order.iter().position(|&o| o == d)?;
        let h = self.strip_height();
        Some((at as f32 * h + if at < self.above { 0.0 } else { RULER }, h))
    }

    fn strip_height(&self) -> f32 {
        ((self.height - RULER) / self.order.len().max(1) as f32).max(1.0)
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
        let (y, h) = self.strip_box(d)?;
        // In low strips the picture matters more than room for the markers, which lie on it.
        let pad = PAD.min(h * 0.16);
        Some(Strip {
            y: y + pad,
            height: (h - 2.0 * pad).max(1.0),
            first: self.time_at(d, 0.0, t) * WAVEFORM_RATE,
            per_px: self.speed(d) / self.px_per_second() * WAVEFORM_RATE,
        })
    }

    /// Distances from now to the coming downbeats that all decks in time with the leader
    /// share, in seconds, nearest first. Empty if none runs at a matching tempo.
    pub fn shared(&self, t: f64, count: usize) -> Vec<f64> {
        let running = |d: &&Deck| {
            // A looping deck does not get to its next bars.
            d.clock.rate > 0.0 && !d.grid.is_empty() && d.frame.is_some_and(|f| !f.loop_active)
        };
        let a = self.leader.unwrap_or(0).min(DECKS - 1);
        let Some(la) = Some(&self.decks[a]).filter(running) else { return vec![] };
        let beats = |d: &Deck| d.grid.bpm_at(d.clock.now(t)) / 60.0 * d.clock.rate;
        let ba = beats(la);
        if ba <= 0.0 {
            return vec![];
        }
        // Grid, pulse now and ratio of every deck in time with the leader.
        let mut others = self.decks.iter().enumerate().filter(|(i, d)| *i != a && running(d)).filter_map(|(_, d)| {
            // Unsynced decks at the same tempo by hand count as 1:1.
            let ratio = d.frame?.ratio;
            let locked = (beats(d) / (ba * ratio.value()) - 1.0).abs() <= 0.004;
            locked.then(|| (&d.grid, d.grid.pulse_at(d.clock.now(t)), ratio))
        });
        let Some((fg, mut pb, ratio)) = others.next() else { return vec![] };
        let rest: Vec<_> = others.collect();
        let r = ratio.value();
        let mut pa = la.grid.pulse_at(la.clock.now(t));
        let (mut out, mut gone) = (vec![], 0.0);
        // Meters that rarely meet are given up on after some tries.
        for _ in 0..64 {
            if out.len() == count {
                break;
            }
            let Some(d) = next_shared_downbeat(&la.grid, pa, fg, pb, ratio, 512.0) else { break };
            let meets = |(g, p, r): &(&CompiledGrid, f64, Ratio)| {
                let there = p + (gone + d) * r.value();
                (there - g.downbeat_before(there + 0.5)).abs() < 0.08
            };
            if rest.iter().all(meets) {
                out.push((gone + d) / ba);
            }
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
        for &d in &self.order {
            let k = &self.decks[d];
            let Some((y, h)) = self.strip_box(d) else { continue };
            let color = self.palette.deck(d);
            if k.columns == 0 {
                continue;
            }
            let (now, speed) = (k.clock.now(t), self.speed(d));
            let x_of = |time: f64| ((time - now) / speed * pps) as f32 + mid;
            // The side facing the ruler.
            let inner = if self.upper(d) { y + h - PAD } else { y };
            let outer = if self.upper(d) { y } else { y + h - PAD };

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
        if self.order.iter().any(|&d| self.decks[d].columns > 0) {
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
                q.rect(x - 0.5, if self.upper(d) { inner } else { inner + PAD - 3.0 }, 1.0, 3.0, self.palette.line, 0.4);
            }
        }
        let _ = outer;
    }

    fn ruler(&self, q: &mut Quads, t: f64) {
        // Top of the ruler.
        let h = self.above as f32 * self.strip_height();
        q.rect(0.0, h, self.width, RULER, self.palette.ruler, 1.0);
        let (mid, pps) = (self.width / 2.0, self.px_per_second());
        for (row, &d) in self.order.iter().enumerate() {
            let k = &self.decks[d];
            if k.columns == 0 || k.grid.is_empty() {
                continue;
            }
            let (now, speed) = (k.clock.now(t), self.speed(d));
            let part = RULER / self.order.len() as f32;
            let y = h + row as f32 * part;
            let gap = (part * 0.14).min(2.0);
            let end = now + self.zoom * 0.5 * speed;
            let mut p = k.grid.downbeat_before(k.grid.pulse_at(now - self.zoom * 0.5 * speed));
            for _ in 0..2000 {
                let time = k.grid.time_of(p);
                if time > end {
                    break;
                }
                let x = ((time - now) / speed * pps) as f32 + mid;
                q.rect(x - 1.0, y + gap, 2.0, part - 2.0 * gap, self.palette.deck(d), 0.8);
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
        s.frame(&Frame { decks: [deck(10.0, 1.0, one), deck(10.0 * rate_b, rate_b, ratio)].into_iter().chain([deck(0.0, 0.0, one); DECKS]).take(DECKS).collect::<Vec<_>>().try_into().unwrap(), leader: Some(0), latency_ms: 0.0 }, 0.0);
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
    fn bars_meet_only_where_all_locked_decks_do() {
        let one = Ratio::new(1, 1);
        let mut s = scene(Meter::new(4, 4), Meter::new(3, 4), one, 1.0);
        // From pulse 20, bars of 4 and 3 meet at 24 and 36; with bars of 5 only at 60.
        assert!((s.shared(0.0, 2)[1] - 8.0).abs() < 1e-6);
        s.set_track(2, 30000);
        s.set_grid(2, &Grid::constant(0.0, 120.0, Meter::new(5, 4)));
        let mut f = Frame { decks: [deck(10.0, 1.0, one); DECKS], leader: Some(0), latency_ms: 0.0 };
        for d in &mut f.decks[3..] {
            d.playing = false;
        }
        s.frame(&f, 0.0);
        assert!((s.shared(0.0, 1)[0] - 20.0).abs() < 1e-6, "{:?}", s.shared(0.0, 1));
        // A deck at another tempo has no say.
        f.decks[2].rate = 1.05;
        s.frame(&f, 0.0);
        assert!((s.shared(0.0, 1)[0] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn four_strips_around_the_ruler() {
        let mut s = scene(Meter::new(4, 4), Meter::new(4, 4), Ratio::new(1, 1), 1.0);
        s.set_track(3, 30000);
        assert!(s.strip(3, 0.0).is_none(), "deck 4 is not on screen");
        assert_eq!((s.deck_at(10.0), s.deck_at(320.0)), (0, 1));
        s.show(&[2, 0], &[1, 3]);
        // 330 high: 75 for each strip and 30 for the ruler.
        assert_eq!([10.0, 80.0, 190.0, 300.0].map(|y| s.deck_at(y)), [2, 0, 1, 3]);
        assert_eq!(s.strip(3, 0.0).unwrap().y, 255.0 + 12.0);
        assert!(s.quads(0.0).iter().all(|q| q.rect[1] >= 0.0 && q.rect[1] + q.rect[3] <= 330.0));
        // Three decks above the ruler and one below it.
        s.show(&[4, 2, 0], &[1]);
        assert_eq!([10.0, 80.0, 160.0, 240.0, 300.0].map(|y| s.deck_at(y)), [4, 2, 0, 0, 1]);
        s.set_track(4, 30000);
        assert!(s.strip(3, 0.0).is_none() && s.strip(4, 0.0).unwrap().y == 12.0);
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
