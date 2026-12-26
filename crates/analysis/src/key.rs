use core_model::Key;
use realfft::RealFftPlanner;

/// Krumhansl-Kessler key profiles, starting at the tonic.
const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

/// Strength of the twelve pitch classes in windows of `n` samples, one every `hop`.
/// The strongest is 1; silent windows are all 0.
fn chroma(mono: &[f32], sr: f64, n: usize, hop: usize) -> Vec<[f32; 12]> {
    if mono.len() < n * 2 {
        return vec![];
    }
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut spec = fft.make_output_vec();
    let window: Vec<f32> =
        (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    // Spread each bin over the semitones it covers, weighted by distance from the
    // centre of the note, so broadband noise and detuned bins count for little.
    let bins: Vec<Option<(usize, f32)>> = (0..spec.len())
        .map(|k| {
            let hz = k as f64 * sr / n as f64;
            if !(60.0..2100.0).contains(&hz) {
                return None;
            }
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            let d = midi - midi.round();
            Some(((midi.round() as i64).rem_euclid(12) as usize, (-0.5 * (d / 0.2).powi(2)).exp() as f32))
        })
        .collect();
    let mut frames = Vec::with_capacity(mono.len() / hop);
    let mut frame = vec![0.0f32; n];
    let mut mag = vec![0.0f32; spec.len()];
    for start in (0..mono.len() - n).step_by(hop) {
        for (i, x) in frame.iter_mut().enumerate() {
            *x = mono[start + i] * window[i];
        }
        fft.process(&mut frame, &mut spec).expect("buffer sizes match the plan");
        for (m, s) in mag.iter_mut().zip(&spec) {
            *m = s.norm();
        }
        let mut local = [0.0f32; 12];
        for k in 2..mag.len() - 2 {
            // Only spectral peaks: tones, not drums.
            if let Some((pc, w)) = bins[k]
                && mag[k] > mag[k - 1]
                && mag[k] >= mag[k + 1]
                && mag[k] > 1.5 * (mag[k - 2] + mag[k + 2]) * 0.5
            {
                local[pc] += mag[k].sqrt() * w;
            }
        }
        let max = local.iter().cloned().fold(0.0, f32::max);
        if max > 1e-3 {
            local.iter_mut().for_each(|l| *l /= max);
        } else {
            local = [0.0; 12];
        }
        frames.push(local);
    }
    frames
}

/// Pitch content over time, for finding where chords change.
pub struct Harmony {
    rate: f64,
    offset: f64,
    /// Running sums, so that any stretch can be averaged at once.
    sums: Vec<[f32; 12]>,
}

impl Harmony {
    pub fn new(mono: &[f32], sr: f64) -> Self {
        const N: usize = 4096;
        let hop = (sr * 0.06) as usize;
        let mut sums = vec![[0.0f32; 12]];
        for f in chroma(mono, sr, N, hop) {
            let last = sums[sums.len() - 1];
            sums.push(std::array::from_fn(|i| last[i] + f[i]));
        }
        Self { rate: sr / hop as f64, offset: N as f64 / 2.0 / sr, sums }
    }

    /// 0 = same notes in the `span` seconds before and after `t`, 1 = nothing in common.
    pub fn change(&self, t: f64, span: f64) -> f32 {
        let at = |t: f64| (((t - self.offset) * self.rate).round().max(0.0) as usize).min(self.sums.len() - 1);
        let (a, b, c) = (at(t - span), at(t), at(t + span));
        let part = |a: usize, b: usize| -> [f32; 12] { std::array::from_fn(|i| self.sums[b][i] - self.sums[a][i]) };
        let (x, y) = (part(a, b), part(b, c));
        let dot = |x: &[f32; 12], y: &[f32; 12]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>();
        let norm = (dot(&x, &x) * dot(&y, &y)).sqrt();
        if norm > 1e-6 { 1.0 - dot(&x, &y) / norm } else { 0.0 }
    }
}

/// Correlates the track's pitch-class profile with all 24 key profiles.
pub fn detect(mono: &[f32], sr: f64) -> Option<Key> {
    const N: usize = 8192;
    let mut total = [0.0f32; 12];
    for f in chroma(mono, sr, N, N / 2) {
        total.iter_mut().zip(f).for_each(|(t, x)| *t += x);
    }
    let chroma = total;
    if chroma.iter().sum::<f32>() <= 0.0 {
        return None;
    }
    let corr = |profile: &[f32; 12], tonic: usize| {
        let (mc, mp) = (chroma.iter().sum::<f32>() / 12.0, profile.iter().sum::<f32>() / 12.0);
        let (mut num, mut a, mut b) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let (x, y) = (chroma[(tonic + i) % 12] - mc, profile[i] - mp);
            num += x * y;
            a += x * x;
            b += y * y;
        }
        num / (a * b).sqrt().max(1e-9)
    };
    (0..24)
        .map(|k| (Key { tonic: (k % 12) as u8, minor: k >= 12 }, corr(if k >= 12 { &MINOR } else { &MAJOR }, k % 12)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}
