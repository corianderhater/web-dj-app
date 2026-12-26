use crate::dsp::{Biquad4, PASS, highpass, lowpass};
use core_model::{WAVEFORM_RATE, Waveform};
use std::f64::consts::PI;

/// Peak level of three bands, 150 columns per second.
pub struct WaveformBuilder {
    first: Biquad4,
    second: Biquad4,
    step: f64,
    next: f64,
    at: u64,
    peak: [f32; 4],
    out: Vec<[u8; 3]>,
}

impl WaveformBuilder {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f64;
        let step = sr / WAVEFORM_RATE;
        Self {
            // Lanes: low, mid, high, unused.
            first: Biquad4::new([lowpass(sr, 200.0), highpass(sr, 200.0), highpass(sr, 2000.0), PASS]),
            second: Biquad4::new([lowpass(sr, 200.0), lowpass(sr, 2000.0), PASS, PASS]),
            step,
            next: step,
            at: 0,
            peak: [0.0; 4],
            out: Vec::new(),
        }
    }

    pub fn push(&mut self, stereo: &[f32]) {
        for f in stereo.as_chunks::<2>().0 {
            let m = (f[0] + f[1]) * 0.5;
            let y = self.second.run(self.first.run([m, m, m, 0.0]));
            for i in 0..4 {
                self.peak[i] = self.peak[i].max(y[i].abs());
            }
            self.at += 1;
            if self.at as f64 >= self.next {
                self.flush();
            }
        }
    }

    fn flush(&mut self) {
        let q = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        self.out.push([q(self.peak[0]), q(self.peak[1]), q(self.peak[2])]);
        self.peak = [0.0; 4];
        self.next += self.step;
    }

    pub fn finish(mut self) -> Waveform {
        self.flush();
        Waveform { columns: self.out }
    }
}

/// Integrated loudness after ITU-R BS.1770: K-weighting, 400 ms blocks, two gates.
pub struct Loudness {
    shelf: Biquad4,
    high: Biquad4,
    hop: usize,
    n: usize,
    sum: f64,
    hops: Vec<f64>,
    peak: f32,
}

impl Loudness {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f64;
        // Standard K-weighting, re-derived for any sample rate.
        let k = (PI * 1681.974450955533 / sr).tan();
        let (q, vh) = (0.7071752369554196, 10f64.powf(3.999843853973347 / 20.0));
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        let shelf = [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
            2.0 * (k * k - 1.0) / a0,
            (1.0 - k / q + k * k) / a0,
        ];
        let k = (PI * 38.13547087602444 / sr).tan();
        let q = 0.5003270373238773;
        let a0 = 1.0 + k / q + k * k;
        let high = [1.0, -2.0, 1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0];
        Self {
            shelf: Biquad4::new([shelf, shelf, PASS, PASS]),
            high: Biquad4::new([high, high, PASS, PASS]),
            hop: sample_rate as usize / 10,
            n: 0,
            sum: 0.0,
            hops: Vec::new(),
            peak: 0.0,
        }
    }

    pub fn push(&mut self, stereo: &[f32]) {
        let mut sum = 0.0f32;
        for f in stereo.as_chunks::<2>().0 {
            self.peak = self.peak.max(f[0].abs()).max(f[1].abs());
            let y = self.high.run(self.shelf.run([f[0], f[1], 0.0, 0.0]));
            sum += y[0] * y[0] + y[1] * y[1];
            self.n += 1;
            if self.n == self.hop {
                self.hops.push((self.sum + sum as f64) / self.hop as f64);
                (self.n, self.sum, sum) = (0, 0.0, 0.0);
            }
        }
        self.sum += sum as f64;
    }

    pub fn finish(self) -> (Option<f32>, f32) {
        let blocks: Vec<f64> = self.hops.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
        let lufs = |e: f64| -0.691 + 10.0 * e.log10();
        let gated = |min: f64| {
            let (s, n) = blocks.iter().filter(|&&b| b > 0.0 && lufs(b) > min).fold((0.0, 0), |(s, n), b| (s + b, n + 1));
            (n > 0).then_some(s / n as f64)
        };
        let loud = gated(-70.0).and_then(|e| gated(lufs(e) - 10.0)).map(|e| lufs(e) as f32);
        (loud, self.peak)
    }
}
