use std::f32::consts::{FRAC_1_SQRT_2, TAU};

/// A control value that glides to its target, so moving a knob never clicks.
#[derive(Clone, Copy)]
pub struct Smooth {
    pub value: f32,
    pub target: f32,
    k: f32,
}

impl Smooth {
    pub fn new(v: f32, sr: f32) -> Self {
        Self { value: v, target: v, k: 1.0 - (-1.0 / (0.004 * sr)).exp() }
    }
    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        let left = self.target - self.value;
        // Arrives, instead of coming ever closer in steps too small for fast arithmetic.
        self.value = if left.abs() < 1e-9 { self.target } else { self.value + left * self.k };
        self.value
    }
}

#[derive(Clone, Copy, Default)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

/// Stereo biquad, transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    c: Coeffs,
    z: [[f32; 2]; 2],
}

fn rbj(sr: f32, hz: f32, q: f32) -> (f32, f32) {
    let w = TAU * (hz / sr).clamp(0.0001, 0.49);
    (w.cos(), w.sin() / (2.0 * q))
}

impl Biquad {
    fn lowpass(sr: f32, hz: f32, q: f32) -> Coeffs {
        let (c, a) = rbj(sr, hz, q);
        let n = 1.0 / (1.0 + a);
        Coeffs { b0: (1.0 - c) * 0.5 * n, b1: (1.0 - c) * n, b2: (1.0 - c) * 0.5 * n, a1: -2.0 * c * n, a2: (1.0 - a) * n }
    }
    fn highpass(sr: f32, hz: f32, q: f32) -> Coeffs {
        let (c, a) = rbj(sr, hz, q);
        let n = 1.0 / (1.0 + a);
        Coeffs { b0: (1.0 + c) * 0.5 * n, b1: -(1.0 + c) * n, b2: (1.0 + c) * 0.5 * n, a1: -2.0 * c * n, a2: (1.0 - a) * n }
    }
    #[inline(always)]
    fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let c = &self.c;
        let mut y = [0.0; 2];
        for i in 0..2 {
            y[i] = c.b0 * x[i] + self.z[0][i];
            // The tiny offset keeps fading tails out of the range where arithmetic is slow.
            self.z[0][i] = c.b1 * x[i] - c.a1 * y[i] + self.z[1][i] + 1e-20;
            self.z[1][i] = c.b2 * x[i] - c.a2 * y[i];
        }
        y
    }
}

/// Fourth-order Linkwitz-Riley split; low and high add up to a flat response.
#[derive(Clone, Copy)]
struct Split {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Split {
    fn new(sr: f32, hz: f32) -> Self {
        let l = Biquad { c: Biquad::lowpass(sr, hz, FRAC_1_SQRT_2), ..Default::default() };
        let h = Biquad { c: Biquad::highpass(sr, hz, FRAC_1_SQRT_2), ..Default::default() };
        Self { low: [l; 2], high: [h; 2] }
    }
    #[inline(always)]
    fn run(&mut self, x: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let l = self.low[0].run(x);
        let h = self.high[0].run(x);
        (self.low[1].run(l), self.high[1].run(h))
    }
}

/// Three-band isolator. A band at zero is fully gone.
pub struct Eq {
    bass: Split,
    treble: Split,
    /// Gives the bass the phase shift the treble split adds to the other bands.
    align: Split,
    pub gains: [Smooth; 3],
}

impl Eq {
    pub fn new(sr: f32) -> Self {
        Self {
            bass: Split::new(sr, 250.0),
            treble: Split::new(sr, 2500.0),
            align: Split::new(sr, 2500.0),
            gains: [Smooth::new(1.0, sr); 3],
        }
    }
    #[inline(always)]
    pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let (low, rest) = self.bass.run(x);
        let (mid, high) = self.treble.run(rest);
        let (a, b) = self.align.run(low);
        let g: [f32; 3] = std::array::from_fn(|i| self.gains[i].next());
        std::array::from_fn(|i| (a[i] + b[i]) * g[0] + mid[i] * g[1] + high[i] * g[2])
    }
}

/// One-knob DJ filter: left closes a low-pass, right a high-pass, centre is off.
pub struct KnobFilter {
    sr: f32,
    pub knob: Smooth,
    low: Biquad,
    high: Biquad,
    at: f32,
}

impl KnobFilter {
    pub fn new(sr: f32) -> Self {
        Self { sr, knob: Smooth::new(0.0, sr), low: Biquad::default(), high: Biquad::default(), at: f32::NAN }
    }

    /// Call once per block.
    pub fn update(&mut self) {
        let k = self.knob.value.clamp(-1.0, 1.0);
        if (k - self.at).abs() < 1e-4 {
            return;
        }
        self.at = k;
        let q = 0.8 + 1.4 * k.abs();
        self.low.c = Biquad::lowpass(self.sr, 20_000.0 * (70.0f32 / 20_000.0).powf((-k).max(0.0)), q);
        self.high.c = Biquad::highpass(self.sr, 20.0 * 400f32.powf(k.max(0.0)), q);
    }

    #[inline(always)]
    pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.knob.next();
        // Both always run so their state is warm; each fades in over the first few percent.
        let l = self.low.run(x);
        let h = self.high.run(x);
        let wl = (-self.at * 25.0).clamp(0.0, 1.0);
        let wh = (self.at * 25.0).clamp(0.0, 1.0);
        std::array::from_fn(|i| x[i] * (1.0 - wl - wh) + l[i] * wl + h[i] * wh)
    }
}

/// Keeps the master below full scale: instant attack, 150 ms release.
pub struct Limiter {
    gain: f32,
    release: f32,
}

impl Limiter {
    pub fn new(sr: f32) -> Self {
        Self { gain: 1.0, release: 1.0 - (-1.0 / (0.15 * sr)).exp() }
    }
    #[inline(always)]
    pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        const CEILING: f32 = 0.98;
        let peak = x[0].abs().max(x[1].abs());
        self.gain += (1.0 - self.gain) * self.release;
        if peak * self.gain > CEILING {
            self.gain = CEILING / peak;
        }
        [x[0] * self.gain, x[1] * self.gain]
    }
}

/// Catmull-Rom interpolation between `b` and `c`.
#[inline(always)]
pub fn cubic(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2], t: f32) -> [f32; 2] {
    std::array::from_fn(|i| {
        let (a, b, c, d) = (a[i], b[i], c[i], d[i]);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    })
}

/// While this lives, numbers too small to hear count as zero on this thread. Otherwise the
/// tails of filters in a silent deck take many times the processor time of a playing one.
/// WebAssembly has no such switch, so filters also keep themselves away from such numbers.
pub struct NoDenormals(u64);

impl NoDenormals {
    pub fn new() -> Self {
        let old = float_mode();
        // Flush to zero, and on x86 also read as zero.
        set_float_mode(old | if cfg!(target_arch = "aarch64") { 1 << 24 } else { 0x8040 });
        Self(old)
    }
}

impl Drop for NoDenormals {
    fn drop(&mut self) {
        set_float_mode(self.0);
    }
}

fn float_mode() -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        let mut v = 0u32;
        // SAFETY: stores the control register of this thread into `v`.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut v, options(nostack, preserves_flags)) };
        v as u64
    }
    #[cfg(target_arch = "aarch64")]
    {
        let v: u64;
        // SAFETY: only reads the control register of this thread.
        unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags)) };
        v
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    0
}

fn set_float_mode(v: u64) {
    #[cfg(target_arch = "x86_64")]
    {
        let v = v as u32;
        // SAFETY: `v` is what was read before, plus the two documented flush bits.
        unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &v, options(nostack, readonly, preserves_flags)) };
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: `v` is what was read before, plus the documented flush bit.
    unsafe {
        std::arch::asm!("msr fpcr, {}", in(reg) v, options(nomem, nostack, preserves_flags))
    };
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = v;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WebAssembly cannot flush such numbers, so none may come up. This test does not either.
    #[test]
    fn fading_tails_stay_fast() {
        let (mut eq, mut filter, mut fade) = (Eq::new(48000.0), KnobFilter::new(48000.0), Smooth::new(1.0, 48000.0));
        fade.target = 0.0;
        for i in 0..48000 * 5 {
            let x = if i < 100 { [0.5, -0.5] } else { [0.0; 2] };
            let y = filter.run(eq.run(x));
            for v in [y[0], y[1], fade.next()] {
                assert!(!v.is_subnormal(), "{v:e} after {i} frames");
            }
        }
        assert_eq!(fade.value, 0.0);
    }
}
