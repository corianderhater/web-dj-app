use std::f64::consts::PI;

/// Mixes to mono and lowers the sample rate to about 11 kHz with a windowed-sinc
/// filter, evaluated only at the output samples.
pub struct Decimator {
    factor: usize,
    rate: f64,
    taps: Vec<f32>,
    buf: Vec<f32>,
    out: Vec<f32>,
}

impl Decimator {
    pub fn new(sample_rate: u32) -> Self {
        let factor = ((sample_rate as f64 / 11025.0).round() as usize).max(1);
        let half = 8 * factor;
        let fc = 0.45 / factor as f64;
        let mut taps: Vec<f32> = (0..=2 * half)
            .map(|i| {
                let x = i as f64 - half as f64;
                let sinc = if x == 0.0 { 2.0 * fc } else { (2.0 * PI * fc * x).sin() / (PI * x) };
                let w = 0.5 + 0.5 * (PI * x / (half as f64 + 1.0)).cos();
                (sinc * w) as f32
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        // Starting with half a filter of silence keeps output time aligned with input.
        Self { factor, rate: sample_rate as f64 / factor as f64, taps, buf: vec![0.0; half], out: Vec::new() }
    }

    pub fn push(&mut self, stereo: &[f32]) {
        self.buf.extend(stereo.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) * 0.5));
        self.run();
    }

    fn run(&mut self) {
        let n = self.taps.len();
        let mut at = 0;
        while at + n <= self.buf.len() {
            self.out.push(dot(&self.buf[at..at + n], &self.taps));
            at += self.factor;
        }
        self.buf.drain(..at);
    }

    pub fn finish(mut self) -> (Vec<f32>, f64) {
        self.buf.extend(std::iter::repeat_n(0.0, self.taps.len() / 2));
        self.run();
        (self.out, self.rate)
    }
}

/// Written with independent lanes so the compiler can vectorise it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (ac, ar) = a.as_chunks::<8>();
    let (bc, br) = b.as_chunks::<8>();
    let mut acc = [0.0f32; 8];
    for (x, y) in ac.iter().zip(bc) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    acc.iter().sum::<f32>() + ar.iter().zip(br).map(|(x, y)| x * y).sum::<f32>()
}

/// Four independent biquads running side by side (transposed direct form II).
#[derive(Clone, Copy, Default)]
pub struct Biquad4 {
    b0: [f32; 4],
    b1: [f32; 4],
    b2: [f32; 4],
    a1: [f32; 4],
    a2: [f32; 4],
    z1: [f32; 4],
    z2: [f32; 4],
}

/// `[b0, b1, b2, a1, a2]`, normalised.
pub type Coeffs = [f64; 5];

impl Biquad4 {
    pub fn new(c: [Coeffs; 4]) -> Self {
        let pick = |i: usize| std::array::from_fn(|l| c[l][i] as f32);
        Self { b0: pick(0), b1: pick(1), b2: pick(2), a1: pick(3), a2: pick(4), ..Default::default() }
    }

    #[inline(always)]
    pub fn run(&mut self, x: [f32; 4]) -> [f32; 4] {
        let mut y = [0.0; 4];
        for i in 0..4 {
            y[i] = self.b0[i] * x[i] + self.z1[i];
            self.z1[i] = self.b1[i] * x[i] - self.a1[i] * y[i] + self.z2[i];
            self.z2[i] = self.b2[i] * x[i] - self.a2[i] * y[i];
        }
        y
    }
}

pub const PASS: Coeffs = [1.0, 0.0, 0.0, 0.0, 0.0];

pub fn lowpass(sr: f64, hz: f64) -> Coeffs {
    let (c, alpha) = rbj(sr, hz);
    let a0 = 1.0 + alpha;
    [(1.0 - c) / 2.0 / a0, (1.0 - c) / a0, (1.0 - c) / 2.0 / a0, -2.0 * c / a0, (1.0 - alpha) / a0]
}

pub fn highpass(sr: f64, hz: f64) -> Coeffs {
    let (c, alpha) = rbj(sr, hz);
    let a0 = 1.0 + alpha;
    [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0, -2.0 * c / a0, (1.0 - alpha) / a0]
}

fn rbj(sr: f64, hz: f64) -> (f64, f64) {
    let w = 2.0 * PI * (hz / sr).min(0.49);
    (w.cos(), w.sin() * std::f64::consts::FRAC_1_SQRT_2)
}
