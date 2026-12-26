//! Finds the bar length and the downbeat.
//!
//! Music repeats itself bar by bar, so the similarity between a track and a copy of
//! itself shifted by whole bars is high, and lower for other shifts. Bar lengths are
//! scored in half pulses, which lets 7/8 show up as "three and a half quarters".

use crate::key::Harmony;
use crate::rhythm::{BANDS, Onsets, Tempo};
use core_model::Meter;

pub struct Detected {
    pub meter: Meter,
    pub bpm: f64,
    /// Time of a downbeat in seconds.
    pub downbeat: f64,
    pub confidence: f32,
    /// How clearly the bars repeat.
    pub structure: f32,
}

/// Slots per pulse. Sixteenths when the pulse is a quarter.
const SLOTS: usize = 4;
const DIM: usize = BANDS * 2;
/// How much better an odd bar length has to fit before it replaces 4/4.
const MARGIN: f32 = 0.05;
/// Weight of the start of the track when looking for the downbeat; accents weigh 1.
const BEGIN: f32 = 0.5;

/// `first` is the time of the first sound in the file.
pub fn detect(on: &Onsets, harmony: &Harmony, first: f64, t: &Tempo) -> Detected {
    let period = 60.0 / t.bpm;
    let origin = t.phase - (t.phase / period).floor() * period;
    let slots = features(on, origin, period / SLOTS as f64);
    let downbeat = |bar: usize, step: usize| {
        let slot = period / SLOTS as f64;
        // Slots are centred on their time, chords change on it.
        let chords = |i: usize| harmony.change(origin + i as f64 * slot, bar as f64 * slot * 0.5);
        // Produced tracks mostly begin on a bar line. If the first sound is not on a pulse
        // at all, it says nothing.
        let at = (first - origin) / (slot * step as f64);
        let near = 1.0 - ((at - at.round()).abs() / 0.2).powi(2);
        let begin = (at.round().rem_euclid((bar / step) as f64) as usize, near.max(0.0) as f32 * BEGIN);
        downbeat(&slots, bar, step, chords, begin)
    };
    let fallback = |c: f32, s: f32| {
        let p = downbeat(4 * SLOTS, SLOTS);
        Detected {
            meter: Meter::new(4, 4),
            bpm: t.bpm,
            downbeat: origin + (p / SLOTS) as f64 * period,
            confidence: c,
            structure: s,
        }
    };
    if slots.len() < 16 * SLOTS {
        return fallback(0.0, 0.0);
    }
    let max_half = 18;
    let sim = similarity(&slots, max_half * 4 * SLOTS / 2);
    // Fit of a bar of `half` half pulses.
    let score = |half: usize| -> f32 {
        let lag = half * SLOTS / 2;
        let n = (sim.len() - 1) / lag;
        let hit = (1..=n.min(4)).map(|m| sim[m * lag]).sum::<f32>() / n.min(4) as f32;
        let (mut miss, mut count) = (0.0, 0);
        for h in 1..=(half * 4).min((sim.len() - 1) * 2 / SLOTS) {
            if h % half != 0 {
                miss += sim[h * SLOTS / 2];
                count += 1;
            }
        }
        hit - miss / count.max(1) as f32
    };
    // Phrases of two bars often repeat more clearly than single bars.
    let structure = |half: usize, one: f32| if half * 2 <= max_half * 2 { one.max(score(half * 2)) } else { one };
    let common = score(8).max(score(4) * 0.98);
    let odd = [6usize, 10, 12, 14, 18, 5, 7, 9, 11, 13];
    let mut best = (0usize, f32::MIN);
    for h in odd {
        let mut s = score(h);
        // Two bars of three also repeat every six; name the shorter bar.
        if h == 12 {
            s -= 0.04;
        }
        if s > best.1 {
            best = (h, s);
        }
    }
    let lead = best.1 - common;
    if lead < MARGIN || best.1 < 0.08 {
        return fallback((-lead / 0.25).clamp(0.0, 1.0), structure(8, common));
    }
    let confidence = (lead / 0.25).clamp(0.0, 1.0);
    let half = best.0;
    if half % 2 == 0 {
        let beats = half / 2;
        let p = downbeat(beats * SLOTS, SLOTS);
        Detected {
            meter: Meter::new(beats as u8, 4),
            bpm: t.bpm,
            downbeat: origin + (p / SLOTS) as f64 * period,
            confidence,
            structure: structure(best.0, best.1),
        }
    } else {
        // An odd number of half pulses: count those as the pulse (eighth notes).
        let step = SLOTS / 2;
        let p = downbeat(half * step, step);
        let grouping = grouping(&slots, half, step, p);
        Detected {
            meter: Meter::grouped(half as u8, 8, &grouping),
            bpm: t.bpm * 2.0,
            downbeat: origin + (p / step) as f64 * period / 2.0,
            confidence,
            structure: structure(best.0, best.1),
        }
    }
}

type Slot = [f32; DIM];

/// Onset strength and level per band, collected around each slot and normalised.
fn features(on: &Onsets, origin: f64, step: f64) -> Vec<Slot> {
    let n = ((on.flux.len() as f64 / on.rate - origin) / step) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let c = (origin + i as f64 * step) * on.rate;
        let h = step * on.rate * 0.5;
        let (a, b) = ((c - h).max(0.0) as usize, ((c + h) as usize).min(on.flux.len()));
        let mut s = [0.0; DIM];
        for f in a..b {
            for k in 0..BANDS {
                s[k] += on.flux[f][k];
                s[BANDS + k] += on.energy[f][k];
            }
        }
        out.push(s);
    }
    for k in 0..DIM {
        let n = out.len().max(1) as f32;
        let mean = out.iter().map(|s| s[k]).sum::<f32>() / n;
        let var = out.iter().map(|s| (s[k] - mean).powi(2)).sum::<f32>() / n;
        let inv = if var > 1e-12 { 1.0 / var.sqrt() } else { 0.0 };
        for s in &mut out {
            // Clipping keeps one loud crash from deciding everything.
            s[k] = ((s[k] - mean) * inv).clamp(-3.0, 3.0);
        }
    }
    out
}

fn similarity(slots: &[Slot], max_lag: usize) -> Vec<f32> {
    let max_lag = max_lag.min(slots.len() / 2);
    (0..=max_lag)
        .map(|lag| {
            let n = slots.len() - lag;
            let s: f32 = (0..n).map(|i| slots[i].iter().zip(&slots[i + lag]).map(|(a, b)| a * b).sum::<f32>()).sum();
            s / (n * DIM) as f32
        })
        .collect()
}

/// Slot offset of the most likely downbeat, among multiples of `step`.
///
/// Four things speak for a downbeat: accents, new sections, new chords, and the start of
/// the track (`begin`: which choice, and how closely it fits).
fn downbeat(slots: &[Slot], bar: usize, step: usize, chords: impl Fn(usize) -> f32, begin: (usize, f32)) -> usize {
    if slots.len() < bar * 2 {
        return 0;
    }
    let choices = bar / step;
    let mut accent = vec![0.0f32; choices];
    let mut changes: Vec<(usize, f32)> = Vec::new();
    let mut counts = vec![0u32; choices];
    let mut harmony = vec![0.0f32; choices];
    // Running sums make the before/after comparison cheap.
    let mut acc = vec![[0.0f32; DIM]; slots.len() + 1];
    for (i, s) in slots.iter().enumerate() {
        for k in 0..DIM {
            acc[i + 1][k] = acc[i][k] + s[k];
        }
    }
    for i in (0..slots.len()).step_by(step) {
        let c = (i % bar) / step;
        counts[c] += 1;
        harmony[c] += chords(i);
        accent[c] += slots[i][0] + 0.5 * slots[i][1] + 0.5 * slots[i][BANDS];
        // Sections start on downbeats: compare the bar before with the bar after.
        if i >= bar && i + bar <= slots.len() {
            let d: f32 = (0..DIM)
                .map(|k| ((acc[i + bar][k] - acc[i][k]) - (acc[i][k] - acc[i - bar][k])).powi(2))
                .sum::<f32>()
                / (bar * bar) as f32;
            changes.push((c, d));
        }
    }
    // Capped, so the one big jump into the silence after a track cannot outvote
    // every section change inside it.
    let mut sorted: Vec<f32> = changes.iter().map(|c| c.1).collect();
    sorted.sort_by(f32::total_cmp);
    let cap = sorted.get(sorted.len() * 9 / 10).copied().unwrap_or(0.0);
    let mut novelty = vec![0.0f32; choices];
    for (c, d) in changes {
        novelty[c] += d.min(cap).powi(2);
    }
    let norm = |v: &mut Vec<f32>| {
        let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let r = (hi - lo).max(1e-9);
        v.iter_mut().for_each(|x| *x = (*x - lo) / r);
    };
    for (a, &n) in accent.iter_mut().zip(&counts) {
        *a /= n.max(1) as f32;
    }
    for (h, &n) in harmony.iter_mut().zip(&counts) {
        *h /= n.max(1) as f32;
    }
    // Accents that barely differ (four to the floor) say nothing about the downbeat.
    let spread = |v: &[f32]| v.iter().fold(f32::MIN, |a, &b| a.max(b)) - v.iter().fold(f32::MAX, |a, &b| a.min(b));
    let weight = (spread(&accent) / 0.6).min(1.0);
    // Music on one chord, or without any, has nothing to say here either.
    let chord_weight = (spread(&harmony) / 0.05).min(1.0);
    norm(&mut accent);
    norm(&mut novelty);
    norm(&mut harmony);
    (0..choices)
        .max_by(|&a, &b| {
            let s = |c: usize| {
                let start = if c == begin.0 { begin.1 } else { 0.0 };
                accent[c] * weight + novelty[c] * 0.8 + harmony[c] * chord_weight + start
            };
            s(a).total_cmp(&s(b))
        })
        .unwrap_or(0)
        * step
}

/// Picks the split into twos and threes whose group starts carry the most accent.
fn grouping(slots: &[Slot], beats: usize, step: usize, phase: usize) -> Vec<u8> {
    let mut accent = vec![0.0f32; beats];
    for (i, s) in slots.iter().enumerate().skip(phase).step_by(step) {
        accent[((i - phase) / step) % beats] += s[0] + 0.7 * s[1] + 0.4 * s[2] + 0.3 * s[3];
    }
    let mut best: (f32, Vec<u8>) = (f32::MIN, vec![]);
    let mut stack = vec![(0usize, Vec::<u8>::new(), 0.0f32)];
    while let Some((at, groups, sum)) = stack.pop() {
        if at == beats {
            let mean = sum / groups.len() as f32;
            if mean > best.0 {
                best = (mean, groups);
            }
            continue;
        }
        for g in [2usize, 3] {
            if at + g <= beats {
                let mut next = groups.clone();
                next.push(g as u8);
                stack.push((at + g, next, sum + accent[at]));
            }
        }
    }
    best.1
}
