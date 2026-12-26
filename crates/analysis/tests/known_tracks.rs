//! Every case is a synthetic track whose grid is known exactly.

use analysis::synth::{Spec, render};
use analysis::{Analysed, Analyser, Options};
use core_model::{Key, Meter};
use rayon::prelude::*;

fn run(s: &Spec) -> Analysed {
    run_from(s, 0.0)
}

/// Leaves out the first `cut` seconds.
fn run_from(s: &Spec, cut: f64) -> Analysed {
    let mut a = Analyser::new(s.sample_rate);
    for c in render(s)[(cut * s.sample_rate as f64) as usize..].chunks(1152) {
        a.push(c.as_flattened());
    }
    a.finish(Options::default())
}

/// Distance of the detected downbeat from the true one, in seconds.
fn downbeat_error(a: &Analysed, s: &Spec) -> f64 {
    let g = &a.analysis.grid.sections[0];
    let bar = 60.0 / s.bpm * s.meter.beats as f64;
    let d = (g.start - s.start).rem_euclid(bar);
    d.min(bar - d)
}

#[test]
fn tempo_meter_and_downbeat() {
    let mut cases = vec![];
    for bpm in [98.0, 120.0, 127.35, 140.0] {
        cases.push(Spec::new(bpm, Meter::new(4, 4)));
        cases.push(Spec::new(bpm, Meter::new(3, 4)));
        cases.push(Spec::new(bpm, Meter::new(5, 4)));
    }
    for bpm in [220.0, 250.0] {
        cases.push(Spec::new(bpm, Meter::grouped(7, 8, &[2, 2, 3])));
        cases.push(Spec::new(bpm, Meter::grouped(9, 8, &[2, 2, 2, 3])));
    }
    let failures: Vec<String> = cases
        .par_iter()
        .filter_map(|s| {
            let a = run(s);
            let g = a.analysis.grid.sections.first()?;
            let label = format!("{} at {}", s.meter, s.bpm);
            if (g.bpm - s.bpm).abs() > 0.02 {
                return Some(format!("{label}: bpm {} meter {}", g.bpm, g.meter));
            }
            if (g.meter.beats, g.meter.unit) != (s.meter.beats, s.meter.unit) {
                return Some(format!("{label}: meter {} ({:.2})", g.meter, a.analysis.meter_confidence));
            }
            let e = downbeat_error(&a, s);
            (e > 0.012).then(|| format!("{label}: downbeat off by {:.0} ms", e * 1000.0))
        })
        .collect();
    assert!(failures.is_empty(), "{} of {} wrong:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn four_to_the_floor_stays_four_four() {
    let mut s = Spec::new(126.0, Meter::new(4, 4));
    s.four_floor = true;
    let a = run(&s);
    assert_eq!(a.analysis.grid.sections[0].meter, Meter::new(4, 4));
    assert_eq!(a.analysis.grid.sections[0].bpm, 126.0);
}

#[test]
fn syncopated_four_four_is_not_an_odd_meter() {
    // The first comes close to five even steps a bar, as in baile funk; the others are
    // common in footwork and dembow.
    const PATTERNS: [&[u8]; 3] = [&[0, 3, 6, 10, 13], &[0, 3, 6, 9, 12, 14], &[0, 3, 4, 7, 8, 11, 12, 15]];
    let mut cases = vec![];
    for kicks in PATTERNS {
        for bpm in [110.0, 128.0, 130.0, 140.0, 150.0, 160.0] {
            cases.push(Spec { kicks, ..Spec::new(bpm, Meter::new(4, 4)) });
        }
    }
    let wrong: Vec<String> = cases
        .par_iter()
        .filter_map(|s| {
            let a = run(s);
            let g = &a.analysis.grid.sections[0];
            (g.meter != Meter::new(4, 4)).then(|| format!("{:?} at {}: {} at {}", s.kicks, s.bpm, g.meter, g.bpm))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn triplets_are_not_a_faster_tempo() {
    // Twelve eighths in groups of three: heard and mixed as 4/4 with triplets.
    let a = run(&Spec::new(360.0, Meter::grouped(12, 8, &[3, 3, 3, 3])));
    let g = &a.analysis.grid.sections[0];
    assert_eq!((g.bpm, g.meter.clone()), (120.0, Meter::new(4, 4)));
}

#[test]
fn key_loudness_and_waveform() {
    let s = Spec { tonic: 45, ..Spec::new(120.0, Meter::new(4, 4)) };
    let a = run(&s);
    assert_eq!(a.analysis.key, Key::parse("Am"));
    assert_eq!(a.waveform.columns.len(), (s.seconds * 150.0) as usize + 1);
    assert!(a.waveform.columns.iter().any(|c| c[0] > 100));
    assert!(!a.analysis.drifting);
}

#[test]
fn loudness_reference_tone() {
    // A stereo 997 Hz sine at -23 dBFS peak per channel measures -23 LUFS.
    let amp = 10f32.powf(-23.0 / 20.0);
    let tone: Vec<f32> = (0..48000 * 5)
        .flat_map(|i| {
            let v = (i as f64 * 997.0 * std::f64::consts::TAU / 48000.0).sin() as f32 * amp;
            [v, v]
        })
        .collect();
    let mut a = Analyser::new(48000);
    a.push(&tone);
    let l = a.finish(Options::default()).analysis.loudness.unwrap();
    assert!((l + 23.0).abs() < 0.1, "{l}");
}

#[test]
fn silence_and_noise_do_not_panic() {
    let mut a = Analyser::new(44100);
    a.push(&vec![0.0; 44100 * 20]);
    let r = a.finish(Options::default());
    assert!(r.analysis.grid.is_empty() && r.analysis.loudness.is_none() && r.analysis.key.is_none());
    let mut a = Analyser::new(44100);
    a.push(&[0.1; 64]);
    a.finish(Options::default());
}

/// A wider sweep than one hand-picked list: tempo, grouping, key and offset all vary.
#[test]
fn downbeats_hold_across_many_tracks() {
    let meters = [
        Meter::new(4, 4),
        Meter::new(3, 4),
        Meter::new(5, 4),
        Meter::grouped(5, 8, &[2, 3]),
        Meter::grouped(7, 8, &[2, 2, 3]),
        Meter::grouped(7, 8, &[3, 2, 2]),
        Meter::grouped(7, 8, &[2, 3, 2]),
        Meter::grouped(9, 8, &[2, 2, 2, 3]),
        Meter::grouped(11, 8, &[2, 2, 3, 2, 2]),
    ];
    let mut cases = vec![];
    for (m, meter) in meters.iter().enumerate() {
        for i in 0..16 {
            let base = 92.0 + (i as f64 * 5.3) + m as f64 * 0.37;
            let mut s = Spec::new(if meter.unit == 8 { base * 2.0 } else { base }, meter.clone());
            s.tonic = 40 + ((i * 5 + m * 3) % 12) as u8;
            s.start = 0.1 + i as f64 * 0.13;
            s.seconds = 70.0;
            cases.push(s);
        }
    }
    let results: Vec<(String, bool, bool)> = cases
        .par_iter()
        .map(|s| {
            // Begins between two beats, so the start of the file gives nothing away.
            let cut = s.start + 60.0 / s.bpm * 1.4;
            let a = run_from(s, cut);
            let s = &Spec { start: s.start - cut, ..s.clone() };
            let g = &a.analysis.grid.sections[0];
            let meter = (g.meter.beats, g.meter.unit) == (s.meter.beats, s.meter.unit) && (g.bpm - s.bpm).abs() < 0.03;
            let down = meter && downbeat_error(&a, s) < 0.02;
            (format!("{:?} at {:.2}: got {:?} at {:.2}", s.meter, s.bpm, g.meter, g.bpm), meter, down)
        })
        .collect();
    let (n, meter, down) =
        (results.len(), results.iter().filter(|r| r.1).count(), results.iter().filter(|r| r.2).count());
    for r in results.iter().filter(|r| !r.2) {
        println!("{} {}", if r.1 { "DOWNBEAT" } else { "METER" }, r.0);
    }
    println!("meter {meter}/{n}, downbeat {down}/{n}");
    assert!(meter * 100 >= n * 95 && down * 100 >= n * 95, "meter {meter}/{n}, downbeat {down}/{n}");
}
