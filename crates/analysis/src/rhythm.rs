use crate::Options;
use realfft::RealFftPlanner;
use realfft::num_complex::Complex;
use std::f64::consts::TAU;

pub const BANDS: usize = 6;
/// Upper band edges in Hz. The first band is where kicks and bass notes live.
const EDGES: [f64; BANDS] = [130.0, 260.0, 600.0, 1400.0, 3000.0, 5600.0];
const FFT: usize = 512;
/// What a whole BPM is worth, as a share of hits on the grid.
const WHOLE_BPM: f64 = 0.2;

/// Per-band onset strength and energy, about 200 frames per second.
pub struct Onsets {
    pub rate: f64,
    pub flux: Vec<[f32; BANDS]>,
    pub energy: Vec<[f32; BANDS]>,
    /// Sum over bands with the slowly moving average removed.
    pub envelope: Vec<f32>,
}

impl Onsets {
    pub fn new(mono: &[f32], sr: f64) -> Self {
        let hop = (sr * 0.005).round() as usize;
        let rate = sr / hop as f64;
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
        let window: Vec<f32> = (0..FFT).map(|i| (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()) as f32).collect();
        let mut spec = fft.make_output_vec();
        let mut scratch = fft.make_scratch_vec();
        let mut frame = vec![0.0f32; FFT];
        let bins = spec.len();
        let mut edges = [0usize; BANDS + 1];
        edges[0] = 1;
        for (i, hz) in EDGES.iter().enumerate() {
            edges[i + 1] = ((hz * FFT as f64 / sr).round() as usize + 1).clamp(edges[i] + 1, bins);
        }
        let mut prev = vec![0.0f32; bins];
        let mut cur = vec![0.0f32; bins];
        let n = mono.len() / hop;
        let (mut flux, mut energy) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for f in 0..n {
            // Centred, so frame f describes time f / rate.
            let start = (f * hop) as isize - (FFT / 2) as isize;
            for (i, (x, w)) in frame.iter_mut().zip(&window).enumerate() {
                let k = start + i as isize;
                *x = if k >= 0 { mono.get(k as usize).copied().unwrap_or(0.0) * w } else { 0.0 };
            }
            fft.process_with_scratch(&mut frame, &mut spec, &mut scratch).expect("buffer sizes match the plan");
            for (c, s) in cur.iter_mut().zip(&spec) {
                *c = (1.0 + 20.0 * s.norm_sqr().sqrt()).ln();
            }
            let (mut fl, mut en) = ([0.0; BANDS], [0.0; BANDS]);
            for b in 0..BANDS {
                let r = edges[b]..edges[b + 1];
                let w = 1.0 / r.len() as f32;
                for k in r {
                    fl[b] += (cur[k] - prev[k]).max(0.0) * w;
                    en[b] += cur[k] * w;
                }
            }
            flux.push(if f == 0 { [0.0; BANDS] } else { fl });
            energy.push(en);
            std::mem::swap(&mut prev, &mut cur);
        }
        let sum: Vec<f32> = flux.iter().map(|f| f.iter().sum()).collect();
        let half = (rate * 0.2) as usize;
        let mut acc = vec![0.0f64; sum.len() + 1];
        for (i, &s) in sum.iter().enumerate() {
            acc[i + 1] = acc[i] + s as f64;
        }
        let envelope = sum
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let (a, b) = (i.saturating_sub(half), (i + half + 1).min(sum.len()));
                (s - ((acc[b] - acc[a]) / (b - a) as f64) as f32).max(0.0)
            })
            .collect();
        Self { rate, flux, energy, envelope }
    }

    /// Local maxima of the envelope as `(seconds, strength)`.
    fn events(&self) -> Vec<(f64, f64)> {
        let e = &self.envelope;
        (1..e.len().saturating_sub(1))
            .filter(|&i| e[i] > 0.0 && e[i] >= e[i - 1] && e[i] > e[i + 1])
            .map(|i| {
                let (a, b, c) = (e[i - 1] as f64, e[i] as f64, e[i + 1] as f64);
                let d = a - 2.0 * b + c;
                let shift = if d.abs() > 1e-12 { 0.5 * (a - c) / d } else { 0.0 };
                ((i as f64 + shift) / self.rate, b)
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct Tempo {
    pub bpm: f64,
    /// Time of one pulse, in seconds.
    pub phase: f64,
    pub drifting: bool,
    /// How well the hits fall on this pulse and how usual the tempo is, 0..1.
    pub fit: f64,
    /// The same without the preference for usual tempos.
    pub grid: f64,
}

impl Tempo {
    /// How much speaks for this tempo when the length of the bar is already known.
    /// Produced music mostly sits on a whole BPM; a wrong cut rarely lands on one.
    pub fn evidence(&self) -> f64 {
        let whole = (self.bpm - self.bpm.round()).abs() < 0.015;
        self.grid + if whole { WHOLE_BPM } else { 0.0 }
    }
}

/// Tempos the track could have, best guess first. Rates such as 2/3 of the true one
/// repeat almost as well, so the choice is left to [`crate::meter`], which also knows
/// the bars.
pub fn tempo_candidates(on: &Onsets, opts: Options) -> Vec<Tempo> {
    let events = on.events();
    if events.len() < 16 || on.envelope.len() < (on.rate * 4.0) as usize {
        return vec![];
    }
    let span = events[events.len() - 1].0 - events[0].0;
    let (lo, hi) = range(opts);
    let mut rates: Vec<f64> = Vec::new();
    for peak in coarse_tempos(on, opts) {
        for r in [1.0, 1.5, 2.0 / 3.0, 4.0 / 3.0, 0.75, 2.0, 0.5] {
            let bpm = peak * r;
            if bpm >= lo && bpm <= hi && !rates.iter().any(|x| (x / bpm - 1.0).abs() < 0.02) {
                rates.push(bpm);
            }
        }
    }
    let mut out: Vec<Tempo> = rates.into_iter().map(|r| tempo_near(&events, r, span)).collect();
    out.sort_by(|a, b| b.fit.total_cmp(&a.fit));
    out
}

/// Other tempos at which a bar of `bar` seconds has 3 or 4 beats, or is part of such bars.
pub fn plain_readings(on: &Onsets, bar: f64, opts: Options) -> Vec<Tempo> {
    let events = on.events();
    let span = events[events.len() - 1].0 - events[0].0;
    let (lo, hi) = range(opts);
    [2.0, 3.0, 4.0, 6.0, 8.0, 16.0]
        .into_iter()
        .map(|beats| beats * 60.0 / bar)
        .filter(|bpm| (lo..=hi).contains(bpm))
        .map(|bpm| tempo_near(&events, bpm, span))
        .collect()
}

fn tempo_near(events: &[(f64, f64)], coarse: f64, span: f64) -> Tempo {
    let bpm = polish(events, refine_tempo(events, coarse, span));
    let period = 60.0 / bpm;
    let half = on_grid(events, period / 2.0);
    // A finer grid counts only if it is needed: when every second or third of
    // its places catches the same hits, they belong to a slower tempo.
    let finer = |parts: f64| {
        let all = on_grid(events, period / parts);
        let coarser = on_grid(events, period / parts * 2.0).max(on_grid(events, period / parts * 3.0));
        if coarser > 0.85 * all { 0.0 } else { all }
    };
    // On the right pulse the strong hits land on the beat.
    let beats = on_grid(events, period);
    let sixteenths = 0.95 * finer(4.0);
    // The eighths of a tempo 3/2 as fast look exactly like triplets and are more
    // common, hence the discount. A triplet feel also needs a beat to refer to.
    let triplets = 0.8 * finer(3.0).max(finer(6.0)) * (beats / 0.48).min(1.0);
    let grid = half.max(sixteenths).max(triplets) + 0.3 * beats;
    let phase = beat_phase(events, period);
    Tempo { bpm, phase, drifting: false, fit: grid * prior(bpm), grid }
}

/// Settles the exact position of the pulse for the chosen tempo.
pub fn finish(t: &mut Tempo, on: &Onsets, mono: &[f32], sr: f64) {
    let period = 60.0 / t.bpm;
    t.drifting = is_drifting(&on.events(), period, t.phase);
    t.phase = refine_phase(mono, sr, period, t.phase);
}

fn range(opts: Options) -> (f64, f64) {
    (opts.min_bpm.max(30.0), opts.max_bpm.max(opts.min_bpm + 10.0))
}

fn prior(bpm: f64) -> f64 {
    (-0.5 * ((bpm / 122.0).log2() / 0.9).powi(2)).exp()
}

/// Share of the hits, by strength, that fall on a grid of `step` seconds. Chance alone
/// scores 0.
fn on_grid(events: &[(f64, f64)], step: f64) -> f64 {
    const TOLERANCE: f64 = 0.016;
    let phase = beat_phase(events, step);
    let (mut hit, mut all) = (0.0, 0.0);
    for &(t, a) in events {
        let d = ((t - phase) / step - ((t - phase) / step).round()).abs() * step;
        all += a;
        if d < TOLERANCE {
            hit += a;
        }
    }
    let chance = (2.0 * TOLERANCE / step).min(0.9);
    ((hit / all - chance) / (1.0 - chance)).max(0.0)
}

/// Fits a line through the hits near the eighth-note grid. Over a whole track this
/// gives the tempo to a few thousandths of a BPM.
fn polish(events: &[(f64, f64)], bpm: f64) -> f64 {
    let mut step = 30.0 / bpm;
    for _ in 0..3 {
        let phase = beat_phase(events, step);
        let (mut w, mut sk, mut st, mut skk, mut skt) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for &(t, a) in events {
            let k = ((t - phase) / step).round();
            if (t - phase - k * step).abs() < 0.02 {
                w += a;
                sk += a * k;
                st += a * t;
                skk += a * k * k;
                skt += a * k * t;
            }
        }
        let d = w * skk - sk * sk;
        if d.abs() < 1e-9 {
            return bpm;
        }
        let next = (w * skt - sk * st) / d;
        // A fit that runs away has locked on to something else.
        if (next / step - 1.0).abs() > 0.002 {
            return bpm;
        }
        step = next;
    }
    let best = 30.0 / step;
    let whole = best.round();
    // Most produced music sits on a whole BPM.
    if (best - whole).abs() < 0.012 { whole } else { (best * 100.0).round() / 100.0 }
}

/// The strongest few repetition rates in the allowed range.
fn coarse_tempos(on: &Onsets, opts: Options) -> Vec<f64> {
    let n = on.envelope.len();
    let size = (2 * n).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let mean = on.envelope.iter().sum::<f32>() / n as f32;
    let mut x = vec![0.0f32; size];
    for (o, e) in x.iter_mut().zip(&on.envelope) {
        *o = e - mean;
    }
    let mut spec = fwd.make_output_vec();
    fwd.process(&mut x, &mut spec).expect("buffer sizes match the plan");
    for s in &mut spec {
        *s = Complex::new(s.norm_sqr(), 0.0);
    }
    inv.process(&mut spec, &mut x).expect("buffer sizes match the plan");
    let zero = x[0];
    if zero <= 0.0 {
        return vec![];
    }
    let ac = |lag: f64| {
        let i = lag as usize;
        if i + 1 >= n { return 0.0; }
        let f = (lag - i as f64) as f32;
        ((x[i] * (1.0 - f) + x[i + 1] * f) / zero) as f64
    };
    let (lo, hi) = range(opts);
    let steps = ((hi / lo).ln() / 0.0015) as usize;
    let curve: Vec<(f64, f64)> = (0..=steps)
        .map(|i| lo * (i as f64 * 0.0015).exp())
        .map(|bpm| {
            let lag = on.rate * 60.0 / bpm;
            // A true pulse repeats at every multiple. Half the tempo misses beats in
            // between; that is penalised by comparing with the off-beat lags.
            let on_beat: f64 = (1..=8).map(|k| ac(lag * k as f64)).sum::<f64>() / 8.0;
            let half: f64 = (0..4).map(|k| ac(lag * (k as f64 + 0.5))).sum::<f64>() / 4.0;
            (bpm, (on_beat - 0.25 * half).max(0.0) * prior(bpm))
        })
        .collect();
    let mut peaks: Vec<(f64, f64)> = (0..curve.len())
        .filter(|&i| {
            let around = &curve[i.saturating_sub(12)..(i + 13).min(curve.len())];
            curve[i].1 > 0.0 && around.iter().all(|x| x.1 <= curve[i].1)
        })
        .map(|i| curve[i])
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks.truncate(4);
    peaks.into_iter().map(|p| p.0).collect()
}

/// How coherently all events line up with `bpm`, summed over a few harmonics.
fn coherence(events: &[(f64, f64)], bpm: f64) -> f64 {
    let w = TAU * bpm / 60.0;
    let mut sum = [Complex::new(0.0f64, 0.0); 4];
    for &(t, a) in events {
        let r = Complex::from_polar(1.0, w * t);
        let mut p = r;
        for s in &mut sum {
            *s += p * a;
            p *= r;
        }
    }
    sum[0].norm() + sum[1].norm() + 0.5 * sum[2].norm() + 0.5 * sum[3].norm()
}

fn refine_tempo(events: &[(f64, f64)], coarse: f64, span: f64) -> f64 {
    // Widen the analysed stretch step by step: a short one has a broad peak that is
    // easy to find, the full track has a narrow one that gives the precision.
    let start = events[0].0;
    let mut best = coarse;
    let mut width = coarse * 0.02;
    let mut len = 20.0f64.min(span);
    loop {
        let part = &events[..events.partition_point(|e| e.0 <= start + len)];
        let step = (60.0 / len / 16.0).max(1e-4);
        let n = (width / step).ceil() as i32;
        let centre = best;
        best = (-n..=n)
            .map(|i| centre + i as f64 * step)
            .map(|b| (b, coherence(part, b)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(best, |b| b.0);
        width = 60.0 / len * 0.35;
        if len >= span {
            break;
        }
        len = (len * 2.5).min(span);
    }
    let rounded = (best * 100.0).round() / 100.0;
    // Most produced music sits on a whole BPM; take it unless the fit is clearly worse.
    let whole = best.round();
    if (best - whole).abs() < 0.05 && coherence(events, whole) >= 0.985 * coherence(events, best) {
        whole
    } else {
        rounded
    }
}

fn beat_phase(events: &[(f64, f64)], period: f64) -> f64 {
    const N: usize = 200;
    let mut hist = [0.0f64; N];
    for &(t, a) in events {
        let p = (t / period).rem_euclid(1.0) * N as f64;
        hist[p as usize % N] += a;
    }
    let sigma = 0.012 / period * N as f64;
    let score = |c: usize| -> f64 {
        (-20i32..=20)
            .map(|d| {
                let g = (-0.5 * (d as f64 / sigma).powi(2)).exp();
                g * hist[(c as i32 + d).rem_euclid(N as i32) as usize]
            })
            .sum()
    };
    let best = (0..N).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0);
    (best as f64 + 0.5) / N as f64 * period
}

/// Compares the beat phase of 20-second pieces; a steady track keeps the same one.
fn is_drifting(events: &[(f64, f64)], period: f64, phase: f64) -> bool {
    let end = events.last().map_or(0.0, |e| e.0);
    let (mut off, mut total) = (0, 0);
    let mut t = 0.0;
    while t + 20.0 <= end {
        let (a, b) = (events.partition_point(|e| e.0 < t), events.partition_point(|e| e.0 < t + 20.0));
        t += 20.0;
        if b - a < 20 {
            continue;
        }
        total += 1;
        let d = (beat_phase(&events[a..b], period) - phase) / period;
        // Half a beat off means the piece accents the off-beat, which is not drift.
        let d = (d * 2.0 - (d * 2.0).round()).abs() / 2.0;
        if d > 0.08 {
            off += 1;
        }
    }
    total >= 2 && off * 3 > total
}

/// Moves the phase onto the attack itself, which the 46 ms analysis window blurs.
fn refine_phase(mono: &[f32], sr: f64, period: f64, phase: f64) -> f64 {
    let ms = sr / 1000.0;
    const R: i32 = 45;
    let mut fold = [0.0f64; (2 * R + 1) as usize];
    let level = |t: f64| {
        let a = (t * sr) as isize;
        let (a, b) = (a.max(0) as usize, (a + (3.0 * ms) as isize).max(0) as usize);
        let s = mono.get(a..b.min(mono.len()).max(a)).unwrap_or(&[]);
        (1e-5 + s.iter().map(|x| (x * x) as f64).sum::<f64>() / (3.0 * ms)).ln()
    };
    let beats = (mono.len() as f64 / sr / period) as usize;
    for k in 0..beats {
        let c = phase + k as f64 * period;
        for (i, f) in fold.iter_mut().enumerate() {
            let t = c + (i as i32 - R) as f64 / 1000.0;
            // Rise of the level across t.
            *f += (level(t) - level(t - 0.004)).max(0.0);
        }
    }
    let peak = fold.iter().cloned().fold(0.0, f64::max);
    if peak <= 0.0 {
        return phase;
    }
    let best = fold.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(R as usize, |x| x.0);
    phase + (best as i32 - R) as f64 / 1000.0
}
