use crate::FxKind;
use crate::dsp::Smooth;
use std::f32::consts::TAU;

/// Longest echo, in seconds.
const MAX_ECHO: f32 = 6.0;

/// One beat-synced effect. All memory is allocated up front.
pub struct Fx {
    sr: f32,
    pub kind: FxKind,
    /// Length in pulses of the track's own grid.
    pub beats: f64,
    pub param: f32,
    pub wet: Smooth,
    line: Box<[[f32; 2]]>,
    at: usize,
    delay: f32,
    gate: f32,
    combs: [[Comb; 6]; 2],
    allpass: [[Comb; 2]; 2],
}

struct Comb {
    buf: Box<[f32]>,
    at: usize,
    damp: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)].into(), at: 0, damp: 0.0 }
    }
    #[inline(always)]
    fn comb(&mut self, x: f32, feedback: f32) -> f32 {
        let y = self.buf[self.at];
        self.damp += (y - self.damp) * 0.7;
        self.buf[self.at] = x + self.damp * feedback + 1e-20;
        self.at = (self.at + 1) % self.buf.len();
        y
    }
    #[inline(always)]
    fn allpass(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        self.buf[self.at] = x + y * 0.5;
        self.at = (self.at + 1) % self.buf.len();
        y - x * 0.5
    }
}

/// Where the deck is, so effects can follow its grid.
#[derive(Clone, Copy)]
pub struct Timing {
    /// Pulses since the last downbeat.
    pub pulse: f64,
    /// Pulses per output frame.
    pub step: f64,
}

impl Fx {
    pub fn new(sr: f32) -> Self {
        let s = |n: usize| (n as f32 * sr / 44100.0) as usize;
        let bank = |o: usize| [1116, 1188, 1277, 1356, 1422, 1491].map(|n| Comb::new(s(n + o)));
        Self {
            sr,
            kind: FxKind::None,
            beats: 1.0,
            param: 0.5,
            wet: Smooth::new(0.0, sr),
            line: vec![[0.0; 2]; (MAX_ECHO * sr) as usize + 4].into(),
            at: 0,
            delay: sr * 0.5,
            gate: 1.0,
            combs: [bank(0), bank(23)],
            allpass: [0, 23].map(|o| [556, 441].map(|n| Comb::new(s(n + o)))),
        }
    }

    fn read(&self, delay: f32) -> [f32; 2] {
        let n = self.line.len();
        let d = delay.clamp(1.0, n as f32 - 2.0);
        let whole = d as usize;
        let f = d - whole as f32;
        let a = self.line[(self.at + n - whole) % n];
        let b = self.line[(self.at + n - whole - 1) % n];
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }

    /// Knob offset the filter effect adds this block.
    pub fn filter_offset(&self, t: Timing) -> f32 {
        if self.kind != FxKind::Filter {
            return 0.0;
        }
        let phase = (t.pulse / self.beats).rem_euclid(1.0) as f32;
        // Opens and closes a low-pass once per cycle, fully open on the beat.
        -self.wet.value * (0.35 + 0.6 * self.param) * (0.5 - 0.5 * (phase * TAU).cos())
    }

    pub fn run(&mut self, block: &mut [[f32; 2]], t: Timing) {
        let period = if t.step > 0.0 { (self.beats / t.step) as f32 } else { self.delay };
        for (i, x) in block.iter_mut().enumerate() {
            let wet = self.wet.next();
            let pulse = t.pulse + t.step * i as f64;
            let dry = *x;
            match self.kind {
                FxKind::None | FxKind::Filter => {
                    self.push(dry);
                    continue;
                }
                FxKind::Echo => {
                    let mut target = period;
                    // Halve what does not fit, so the echo stays on the beat.
                    while target > MAX_ECHO * self.sr {
                        target *= 0.5;
                    }
                    self.delay += (target - self.delay) * 0.0006;
                    let e = self.read(self.delay);
                    let fb = 0.25 + 0.6 * self.param;
                    self.push([dry[0] * wet + e[0] * fb, dry[1] * wet + e[1] * fb]);
                    *x = [dry[0] + e[0], dry[1] + e[1]];
                }
                FxKind::Flanger => {
                    let lfo = 0.5 - 0.5 * ((pulse / self.beats).rem_euclid(1.0) as f32 * TAU).cos();
                    let e = self.read(self.sr * (0.0006 + 0.0065 * lfo));
                    let fb = 0.75 * self.param;
                    self.push([dry[0] + e[0] * fb, dry[1] + e[1] * fb]);
                    let m = wet * 0.6;
                    *x = [dry[0] * (1.0 - m * 0.4) + e[0] * m, dry[1] * (1.0 - m * 0.4) + e[1] * m];
                }
                FxKind::Gate => {
                    self.push(dry);
                    let phase = (pulse / self.beats).rem_euclid(1.0) as f32;
                    let open = if phase < 0.15 + 0.7 * self.param { 1.0 } else { 0.0 };
                    self.gate += (open - self.gate) * (1.0 / (0.002 * self.sr));
                    let g = 1.0 - wet * (1.0 - self.gate);
                    *x = [dry[0] * g, dry[1] * g];
                }
                FxKind::Reverb => {
                    self.push(dry);
                    let fb = 0.74 + 0.23 * self.param;
                    let input = (dry[0] + dry[1]) * 0.09 * wet;
                    for (c, x) in x.iter_mut().enumerate() {
                        let mut y: f32 = self.combs[c].iter_mut().map(|k| k.comb(input, fb)).sum();
                        for a in &mut self.allpass[c] {
                            y = a.allpass(y);
                        }
                        *x = dry[c] * (1.0 - 0.3 * wet) + y;
                    }
                }
            }
        }
    }

    #[inline(always)]
    fn push(&mut self, v: [f32; 2]) {
        self.at = (self.at + 1) % self.line.len();
        self.line[self.at] = v;
    }

    /// Switching the effect starts it silent instead of replaying old audio.
    pub fn select(&mut self, kind: FxKind) {
        if kind != self.kind {
            self.kind = kind;
            self.gate = 1.0;
            if kind == FxKind::Echo {
                self.line.fill([0.0; 2]);
            }
        }
    }
}
