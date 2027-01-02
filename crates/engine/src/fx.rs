use crate::FxKind;
use crate::dsp::{Smooth, cubic};
use std::f32::consts::{PI, TAU};

/// Effects in a row on every deck.
pub const FX_UNITS: usize = 2;
/// Knobs of an effect besides its amount. What they do is listed at [`FxKind::defaults`].
pub const FX_PARAMS: usize = 3;

/// Longest echo or roll, in seconds.
const MAX_ECHO: f32 = 6.0;
/// Filter coefficients are worked out once per this many frames.
const CONTROL: usize = 16;

type Frame = [f32; 2];

/// Where the deck is, so effects can follow its grid.
#[derive(Clone, Copy)]
pub struct Timing {
    /// Pulses since the last downbeat.
    pub pulse: f64,
    /// Pulses since the first bar, for effects that are longer than a bar.
    pub total: f64,
    /// Pulses in this bar.
    pub bar: f64,
    /// Pulses per output frame.
    pub step: f64,
    pub playing: bool,
}

/// One beat-synced effect. All memory is allocated up front.
pub struct Fx {
    sr: f32,
    kind: FxKind,
    /// What `kind` becomes once the old effect has faded out.
    next: FxKind,
    fade: f32,
    /// Length in pulses of the track's own grid.
    pub beats: f64,
    pub params: [Smooth; FX_PARAMS],
    pub wet: Smooth,
    line: Box<[Frame]>,
    at: usize,
    /// How much of the line belongs to this effect; what is older reads as silence.
    filled: usize,
    /// Gliding delay in frames.
    delay: f32,
    lfo: Frame,
    phase: f32,
    gate: f32,
    low: Frame,
    high: Frame,
    filter: Sweep,
    phaser: Phaser,
    held: Frame,
    clock: f32,
    drive: [Shaper; 2],
    roll: Option<Roll>,
    rolling: Smooth,
    reverb: Reverb,
}

/// A piece of the track that repeats.
#[derive(Clone, Copy)]
struct Roll {
    /// Where the piece begins in the line.
    start: usize,
    /// Frames since it began. Negative while waiting for the beat.
    n: i64,
    /// Most frames that are kept.
    cap: i64,
    /// Length of this pass, how far it is, and how many came before it.
    pass: i64,
    m: i64,
    round: i32,
}

/// Share of the way a one-pole filter goes in one frame.
fn pole(hz: f32, sr: f32) -> f32 {
    1.0 - (-TAU * hz / sr).exp()
}

/// Tone knob as a low-pass: dark on the left, untouched on the far right.
fn tone(v: f32, sr: f32) -> f32 {
    if v > 0.99 { 1.0 } else { pole(300.0 * 60f32.powf(v), sr) }
}

/// Straight up to 0.7, then bends, so that repeats which pile up saturate like tape.
#[inline(always)]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.7 { x } else { (0.7 + 0.5 * ((a - 0.7) * 2.0).tanh()).copysign(x) }
}

#[inline(always)]
fn mix(a: Frame, b: Frame, t: f32) -> Frame {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[inline(always)]
fn swing(phase: f32) -> f32 {
    0.5 - 0.5 * (phase * TAU).cos()
}

impl Fx {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            kind: FxKind::None,
            next: FxKind::None,
            fade: 0.0,
            beats: 1.0,
            params: [Smooth::new(0.5, sr); FX_PARAMS],
            wet: Smooth::new(0.0, sr),
            line: vec![[0.0; 2]; ((MAX_ECHO + 0.05) * sr) as usize + 8].into(),
            at: 0,
            filled: 0,
            delay: sr * 0.5,
            lfo: [0.0; 2],
            phase: 0.0,
            gate: 1.0,
            low: [0.0; 2],
            high: [0.0; 2],
            filter: Sweep::default(),
            phaser: Phaser::default(),
            held: [0.0; 2],
            clock: 0.0,
            drive: Default::default(),
            roll: None,
            rolling: Smooth::new(0.0, sr),
            reverb: Reverb::new(sr),
        }
    }

    /// The effect that was chosen last.
    pub fn chosen(&self) -> FxKind {
        self.next
    }

    /// The old effect fades out within some milliseconds and the new one starts silent.
    pub fn select(&mut self, kind: FxKind) {
        self.next = kind;
    }

    /// Lets go of a repeating piece, because the deck now has another track.
    pub fn forget_roll(&mut self) {
        if self.roll.take().is_some() || self.kind == FxKind::Roll {
            self.filled = 0;
        }
    }

    fn switch(&mut self, delay: f32) {
        self.kind = self.next;
        self.fade = 0.0;
        self.filled = 0;
        self.delay = delay;
        self.gate = 1.0;
        (self.low, self.high, self.held) = Default::default();
        self.filter = Sweep::default();
        self.phaser = Phaser::default();
        self.drive = Default::default();
        self.roll = None;
        self.rolling.value = 0.0;
        if self.kind == FxKind::Reverb {
            self.reverb.clear();
        }
    }

    #[inline(always)]
    fn push(&mut self, v: Frame) {
        self.at += 1;
        if self.at == self.line.len() {
            self.at = 0;
        }
        self.line[self.at] = v;
        self.filled = (self.filled + 1).min(self.line.len());
    }

    /// The line `back` frames before the newest one.
    #[inline(always)]
    fn tap(&self, back: usize) -> Frame {
        if back >= self.filled {
            return [0.0; 2];
        }
        let n = self.line.len();
        self.line[(self.at + n - back) % n]
    }

    /// Reads between two frames without dulling the sound.
    #[inline(always)]
    fn read(&self, delay: f32) -> Frame {
        let d = delay.clamp(1.0, self.line.len() as f32 - 4.0);
        let whole = d as usize;
        cubic(self.tap(whole - 1), self.tap(whole), self.tap(whole + 1), self.tap(whole + 2), d - whole as f32)
    }

    /// Delay taps for each side of their own.
    #[inline(always)]
    fn read_two(&self, d: Frame) -> Frame {
        [self.read(d[0])[0], self.read(d[1])[1]]
    }

    pub fn run(&mut self, block: &mut [Frame], t: Timing) {
        let sr = self.sr;
        // Halved until it fits, so that echoes and rolls stay on the beat.
        let mut beats = self.beats;
        while t.step > 0.0 && beats / t.step > (MAX_ECHO * sr) as f64 {
            beats *= 0.5;
        }
        let period = if t.step > 0.0 { (beats / t.step) as f32 } else { self.delay };
        if self.next != self.kind && (self.fade < 1e-3 || self.kind == FxKind::None) {
            self.switch(period);
        }
        if self.kind == FxKind::None {
            return;
        }
        let at = |beats: f64| if beats > t.bar { t.total } else { t.pulse };
        let (from, from_fit) = (at(self.beats), at(beats));
        if self.kind == FxKind::Roll {
            self.catch(period, (from_fit / beats).rem_euclid(1.0) as f32, t.playing);
        }
        let goal = if self.next == self.kind { 1.0 } else { 0.0 };
        let fade = 1.0 - (-1.0 / (0.002 * sr)).exp();
        let glide = 1.0 - (-1.0 / (0.004 * sr)).exp();
        let p = self.params.map(|p| p.value);
        // Values that only have to follow the knobs from block to block.
        let toned = tone(p[1], sr);
        let edge = 1.0 - (-1.0 / (0.001 * 40f32.powf(p[1]) * sr)).exp();
        // Tone of the echo: darker to the left, thinner to the right of the middle.
        let echo_low = pole(700.0 * 23f32.powf((p[1] * 2.0).min(1.0)), sr);
        let echo_high = pole(25.0 * 50f32.powf((p[1] * 2.0 - 1.0).max(0.0)), sr);
        let split = pole(30.0 * 17f32.powf(p[2]), sr);
        if self.kind == FxKind::Reverb {
            self.reverb.set(0.4 * 30f32.powf(p[0]), 1200.0 * 14f32.powf(p[1]));
        }

        for (i, x) in block.iter_mut().enumerate() {
            let wet = self.wet.next();
            let [a, b, c] = [self.params[0].next(), self.params[1].next(), self.params[2].next()];
            self.fade += (goal - self.fade) * fade;
            let phase = ((from + t.step * i as f64) / self.beats).rem_euclid(1.0) as f32;
            let dry = *x;
            let out = match self.kind {
                FxKind::None => dry,
                FxKind::Echo => {
                    self.delay += (period - self.delay) * 0.0006;
                    let e = self.read(self.delay);
                    for s in 0..2 {
                        self.low[s] += (e[s] - self.low[s]) * echo_low;
                        self.high[s] += (self.low[s] - self.high[s]) * echo_high + 1e-20;
                    }
                    let f = [self.low[0] - self.high[0], self.low[1] - self.high[1]];
                    // Spread: the sound enters on the left and every repeat changes sides.
                    let fb = 0.95 * a;
                    let mono = (dry[0] + dry[1]) * 0.7;
                    let into = [dry[0] * (1.0 - c) + mono * c, dry[1] * (1.0 - c)];
                    let back = mix(f, [f[1], f[0]], c);
                    self.push([soft(into[0] * wet + back[0] * fb), soft(into[1] * wet + back[1] * fb)]);
                    [dry[0] + f[0], dry[1] + f[1]]
                }
                FxKind::Reverb => {
                    let pre = 0.16 * c * c * sr;
                    self.delay += (pre - self.delay) * 0.0006;
                    self.push([dry[0] * wet, dry[1] * wet]);
                    let r = self.reverb.run(self.read(self.delay));
                    let d = 1.0 - 0.35 * wet;
                    [dry[0] * d + r[0], dry[1] * d + r[1]]
                }
                FxKind::Flanger => {
                    self.wobble(phase, c, glide);
                    let e = self.read_two(self.lfo.map(|l| sr * (0.0004 + 0.0085 * b * b * l)));
                    let fb = 0.9 * a;
                    self.push([dry[0] + e[0] * fb, dry[1] + e[1] * fb]);
                    let m = wet * 0.8;
                    let g = m * (1.0 - 0.5 * fb);
                    [dry[0] * (1.0 - m * 0.4) + e[0] * g, dry[1] * (1.0 - m * 0.4) + e[1] * g]
                }
                FxKind::Phaser => {
                    self.wobble(phase, c, glide);
                    if i % CONTROL == 0 {
                        self.phaser.aim(self.lfo.map(|l| 180.0 * 30f32.powf(b * l)), sr);
                    }
                    let e = self.phaser.run(dry, 0.9 * a);
                    mix(dry, e, wet * 0.5)
                }
                FxKind::Chorus => {
                    // Slow beats swing wide, fast ones little: the detuning stays the same.
                    let hz = (t.step / self.beats) as f32;
                    self.phase = (self.phase + hz).fract();
                    let width = (a * 0.006 * sr).min(0.012 * a / (TAU * hz.max(1e-9)));
                    self.delay += (width - self.delay) * 0.0006;
                    let mut e = [0.0; 2];
                    for v in 0..3 {
                        let ph = self.phase + v as f32 / 3.0;
                        let d = |ph: f32| sr * (0.011 + 0.003 * v as f32) + self.delay * (ph * TAU).sin();
                        let y = self.read_two([d(ph), d(ph + c * 0.5)]);
                        e = [e[0] + y[0], e[1] + y[1]];
                    }
                    self.push(dry);
                    for s in 0..2 {
                        self.low[s] += (e[s] - self.low[s]) * toned;
                    }
                    let (d, g) = (1.0 - 0.35 * wet, 0.5 * wet);
                    [dry[0] * d + self.low[0] * g, dry[1] * d + self.low[1] * g]
                }
                FxKind::Gate => {
                    // Steps come in pairs; swing makes the first longer and the second late.
                    let pair = ((from + t.step * i as f64) / self.beats).rem_euclid(2.0) as f32;
                    let first = 1.0 + c * 0.5;
                    let ph = if pair < first { pair / first } else { (pair - first) / (2.0 - first) };
                    let open = if ph < 0.1 + 0.8 * a { 1.0 } else { 0.0 };
                    self.gate += (open - self.gate) * edge + 1e-20;
                    let g = 1.0 - wet * (1.0 - self.gate);
                    [dry[0] * g, dry[1] * g]
                }
                FxKind::Filter => {
                    if i % CONTROL == 0 {
                        // Fully open on the beat. A small amount moves it only a little.
                        self.filter.aim(a * wet * swing(phase), b, c, sr);
                    }
                    mix(dry, self.filter.run(dry), (wet * 8.0).min(1.0))
                }
                FxKind::Roll => {
                    let e = self.repeat(dry, period, a, c);
                    for s in 0..2 {
                        self.low[s] += (e[s] - self.low[s]) * toned;
                    }
                    let h = self.rolling.next();
                    mix(dry, self.low, wet * h)
                }
                FxKind::Drive => {
                    let gain = 40f32.powf(a);
                    let level = gain.powf(-0.32);
                    let mut e = [0.0; 2];
                    for s in 0..2 {
                        // The bass below the split stays clean, so the kick keeps its weight.
                        self.high[s] += (dry[s] - self.high[s]) * split + 1e-20;
                        let y = self.drive[s].run((dry[s] - self.high[s]) * gain) * level;
                        self.low[s] += (y - self.low[s]) * toned;
                        e[s] = self.low[s] + self.high[s];
                    }
                    mix(dry, e, wet)
                }
                FxKind::Crush => {
                    self.clock += 2f32.powf(-5.5 * c);
                    if self.clock >= 1.0 {
                        self.clock -= 1.0;
                        let steps = 2f32.powf(12.0 - 10.0 * a);
                        self.held = dry.map(|v| (v * steps).round() / steps);
                    }
                    for s in 0..2 {
                        self.low[s] += (self.held[s] - self.low[s]) * toned + 1e-20;
                    }
                    mix(dry, self.low, wet)
                }
            };
            *x = mix(dry, out, self.fade);
        }
    }

    /// Moves the two sides of a slow wave. Smoothed, because the phase jumps when the track does.
    #[inline(always)]
    fn wobble(&mut self, phase: f32, spread: f32, glide: f32) {
        for (s, l) in self.lfo.iter_mut().enumerate() {
            *l += (swing(phase + s as f32 * spread * 0.5) - *l) * glide;
        }
    }

    /// Starts and ends the roll. The piece begins on the beat before the button was
    /// pressed, so what repeats is in time however late the press was.
    fn catch(&mut self, period: f32, phase: f32, playing: bool) {
        let wanted = self.wet.target > 0.0;
        if self.roll.is_some() {
            self.rolling.target = if playing { 1.0 } else { 0.0 };
            if (!wanted && self.wet.value < 1e-3) || (!playing && self.rolling.value < 1e-3) {
                self.roll = None;
                self.filled = 0;
            }
        }
        if self.roll.is_none() && wanted && playing && self.next == self.kind {
            let seam = self.seam();
            let cap = (period as i64).max(seam * 2);
            let since = (phase * period) as i64;
            // Too little was heard since that beat, or it is nearly over: take the next one.
            let mut n = since;
            if (since + seam) as usize > self.filled || since > cap - seam {
                n -= cap;
            }
            let len = self.line.len() as i64;
            let start = (self.at as i64 + 1 - n).rem_euclid(len) as usize;
            self.roll = Some(Roll { start, n, cap, pass: cap, m: n.max(0), round: 0 });
            self.rolling.target = 1.0;
        }
    }

    /// Length of the crossfade between two passes of a roll.
    fn seam(&self) -> i64 {
        (0.003 * self.sr) as i64
    }

    #[inline(always)]
    fn repeat(&mut self, dry: Frame, period: f32, fade: f32, length: f32) -> Frame {
        let Some(mut r) = self.roll else {
            self.push(dry);
            return dry;
        };
        if r.n < r.cap {
            self.push(dry);
        }
        let mut out = dry;
        if r.n >= 0 {
            let seam = self.seam();
            let len = self.line.len() as i64;
            let at = |k: i64| self.line[(r.start as i64 + k).rem_euclid(len) as usize];
            let less = 1.0 - 0.6 * fade;
            if r.round > 0 {
                let open = (0.1 + 0.9 * length) * r.pass as f32;
                let shut = if length > 0.99 { 1.0 } else { ((open - r.m as f32) / seam as f32).clamp(0.0, 1.0) };
                let g = less.powi(r.round - 1) * shut;
                out = at(r.m).map(|v| v * g);
            }
            // Ends in what led up to the piece, so the first hit of the next pass stays sharp.
            let left = r.pass - r.m;
            if left < seam {
                let g = less.powi(r.round);
                out = mix(out, at(-left).map(|v| v * g), 1.0 - left as f32 / seam as f32);
            }
            r.m += 1;
            if r.m >= r.pass {
                (r.m, r.round) = (0, r.round + 1);
                // A new length starts with a pass. A longer one waits for its own beat, and
                // what is longer than the piece was not kept.
                let want = (period as i64).clamp(seam * 2, r.cap);
                let on = (r.n + 1) as f32 / want as f32;
                if want as f32 <= r.pass as f32 * 1.1 || (on - on.round()).abs() < 0.02 {
                    r.pass = want;
                }
            }
        }
        r.n += 1;
        self.roll = Some(r);
        out
    }
}

/// Resonant filter that stays stable while it sweeps (trapezoidal state variable filter).
#[derive(Default)]
struct Sweep {
    /// Logarithm of the cutoff, gliding.
    cut: f32,
    /// Shares of low, band and high.
    shares: [f32; 3],
    k: f32,
    a: [f32; 3],
    z: [Frame; 2],
    warm: bool,
}

impl Sweep {
    /// `depth` 0 is open, 1 fully closed. `kind` has three positions: low, band, high.
    fn aim(&mut self, depth: f32, resonance: f32, kind: f32, sr: f32) {
        let (shares, open, closed): (_, f32, f32) = match kind {
            v if v < 1.0 / 3.0 => ([1.0, 0.0, 0.0], 19000.0, 110.0),
            v if v < 2.0 / 3.0 => ([0.0, 1.0, 0.0], 5000.0, 180.0),
            _ => ([0.0, 0.0, 1.0], 20.0, 6000.0),
        };
        let goal = open.ln() + (closed / open).ln() * depth;
        // About 10 ms, so that letting go of a closed filter does not snap.
        let glide = if self.warm { 0.035 } else { 1.0 };
        self.warm = true;
        self.cut += (goal - self.cut) * glide;
        for (s, to) in self.shares.iter_mut().zip(shares) {
            *s += (to - *s) * glide;
        }
        let g = (PI * (self.cut.exp() / sr).min(0.45)).tan();
        self.k = 1.0 / (0.7 * 9f32.powf(resonance));
        let a = 1.0 / (1.0 + g * (g + self.k));
        self.a = [a, g * a, g * g * a];
    }

    #[inline(always)]
    fn run(&mut self, x: Frame) -> Frame {
        let [a1, a2, a3] = self.a;
        std::array::from_fn(|s| {
            let [i1, i2] = self.z[s];
            let v3 = x[s] - i2;
            let v1 = a1 * i1 + a2 * v3;
            let v2 = i2 + a2 * i1 + a3 * v3;
            self.z[s] = [2.0 * v1 - i1 + 1e-20, 2.0 * v2 - i2];
            let band = v1 * self.k;
            v2 * self.shares[0] + band * self.shares[1] + (x[s] - band - v2) * self.shares[2]
        })
    }
}

/// Six all-pass stages, which make three notches.
#[derive(Default)]
struct Phaser {
    goal: Frame,
    a: Frame,
    z: [[f32; 6]; 2],
    last: Frame,
}

impl Phaser {
    fn aim(&mut self, hz: Frame, sr: f32) {
        self.goal = hz.map(|f| {
            let t = (PI * (f / sr).min(0.45)).tan();
            (t - 1.0) / (t + 1.0)
        });
        if self.a == [0.0; 2] {
            self.a = self.goal;
        }
    }

    #[inline(always)]
    fn run(&mut self, x: Frame, feedback: f32) -> Frame {
        std::array::from_fn(|s| {
            self.a[s] += (self.goal[s] - self.a[s]) * 0.08;
            let a = self.a[s];
            let mut v = x[s] + self.last[s] * feedback + 1e-20;
            for z in &mut self.z[s] {
                let y = a * v + *z;
                *z = v - a * y;
                v = y;
            }
            self.last[s] = v;
            v * (1.0 - 0.5 * feedback)
        })
    }
}

/// Soft clipping without the harsh mirror tones of plain clipping: it uses the average of
/// the curve between two samples (antiderivative antialiasing).
#[derive(Default)]
struct Shaper {
    x: f64,
    /// Integral of tanh at `x`.
    f: f64,
}

impl Shaper {
    #[inline(always)]
    fn run(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let f = x.abs() + (-2.0 * x.abs()).exp().ln_1p() - std::f64::consts::LN_2;
        let d = x - self.x;
        let y = if d.abs() < 1e-5 { ((x + self.x) * 0.5).tanh() } else { (f - self.f) / d };
        (self.x, self.f) = (x, f);
        y as f32
    }
}

struct Delay {
    buf: Box<[f32]>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)].into(), at: 0 }
    }
    #[inline(always)]
    fn put(&mut self, x: f32) {
        self.buf[self.at] = x;
        self.at += 1;
        if self.at == self.buf.len() {
            self.at = 0;
        }
    }
    #[inline(always)]
    fn allpass(&mut self, x: f32) -> f32 {
        let y = self.buf[self.at];
        let v = x + y * 0.6;
        self.put(v);
        y - v * 0.6
    }
}

/// Eight delays that feed each other, with lengths that share no factor. Dense and even,
/// where parallel combs ring.
struct Reverb {
    sr: f32,
    lines: [Delay; 8],
    diffuse: [[Delay; 3]; 2],
    damped: [f32; 8],
    gains: [f32; 8],
    damp: f32,
    level: f32,
    rumble: Frame,
    cut: f32,
    turn: f32,
}

/// How far the tail is modulated, in frames.
const DRIFT: f32 = 7.0;

impl Reverb {
    fn new(sr: f32) -> Self {
        let n = |k: usize| Delay::new((k as f32 * sr / 44100.0) as usize + 2 * DRIFT as usize);
        Self {
            sr,
            lines: [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797].map(n),
            diffuse: [[142, 379, 107], [151, 367, 113]].map(|d| d.map(n)),
            damped: [0.0; 8],
            gains: [0.0; 8],
            damp: 0.5,
            level: 0.0,
            rumble: [0.0; 2],
            cut: pole(90.0, sr),
            turn: 0.0,
        }
    }

    fn clear(&mut self) {
        for d in self.lines.iter_mut().chain(self.diffuse.iter_mut().flatten()) {
            d.buf.fill(0.0);
        }
        self.damped = [0.0; 8];
        self.rumble = [0.0; 2];
    }

    /// Seconds until the tail is 60 dB down, and where it gets darker.
    fn set(&mut self, seconds: f32, hz: f32) {
        for (g, l) in self.gains.iter_mut().zip(&self.lines) {
            *g = 10f32.powf(-3.0 * l.buf.len() as f32 / (seconds * self.sr));
        }
        self.damp = pole(hz, self.sr);
        // A long tail gathers more sound, so less goes in.
        self.level = 0.5 * (1.0 - self.gains[4] * self.gains[4]).sqrt();
    }

    #[inline(always)]
    fn run(&mut self, x: Frame) -> Frame {
        let input: Frame = std::array::from_fn(|s| {
            self.rumble[s] += (x[s] - self.rumble[s]) * self.cut + 1e-20;
            let mut v = x[s] - self.rumble[s];
            for d in &mut self.diffuse[s] {
                v = d.allpass(v);
            }
            v * self.level
        });
        self.turn = (self.turn + 0.7 / self.sr).fract();
        let drift = (self.turn * TAU).sin() * DRIFT;
        let o: [f32; 8] = std::array::from_fn(|i| {
            let l = &self.lines[i];
            // The oldest sample is at `at`; two of the lines wander after it.
            let ahead = match i {
                2 => DRIFT + drift,
                5 => DRIFT - drift,
                _ => return l.buf[l.at],
            };
            let (k, n) = (ahead as usize, l.buf.len());
            let (a, b) = (l.buf[(l.at + k) % n], l.buf[(l.at + k + 1) % n]);
            a + (b - a) * ahead.fract()
        });
        let mut sum = 0.0;
        for i in 0..8 {
            self.damped[i] += (o[i] - self.damped[i]) * self.damp;
            sum += self.damped[i] * self.gains[i];
        }
        sum *= 0.25;
        for i in 0..8 {
            let v = self.damped[i] * self.gains[i] - sum + input[i % 2] + 1e-20;
            self.lines[i].put(v);
        }
        [o[0] + o[2] - o[4] - o[6], o[1] + o[3] - o[5] - o[7]]
    }
}
