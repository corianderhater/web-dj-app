//! Analyses a folder and reports speed. With `--rekordbox <usb root>` it also
//! scores our grids against the ones Rekordbox made, and with `--labels <csv>`
//! against hand-labelled meters (`file name,meter,bpm,downbeat`, the last in seconds and optional).
//! `--save <csv>` writes the results in that same format.

use analysis::{Options, analyse_file};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "usage:
  bench <folder> [--labels labels.csv] [--rekordbox <usb root>] [--save results.csv]
  bench --synth <folder>      write test tracks with known grids and a labels.csv";

struct Label {
    meter: String,
    bpm: Option<f64>,
    downbeat: Option<f64>,
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if let Some(dir) = flag("--synth") {
        return synth(Path::new(&dir));
    }
    let Some(folder) = args.first().filter(|a| !a.starts_with("--")) else { bail!(USAGE) };
    let labels = match flag("--labels") {
        Some(p) => read_labels(Path::new(&p))?,
        None => HashMap::new(),
    };
    let files: Vec<PathBuf> = walkdir::WalkDir::new(folder)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|p| p.is_file() && decode::is_audio_file(p))
        .collect();
    if files.is_empty() {
        bail!("no audio files in {folder}");
    }
    let reference = match flag("--rekordbox") {
        Some(root) => rekordbox_grids(Path::new(&root))?,
        None => HashMap::new(),
    };

    let start = Instant::now();
    let results: Vec<_> = files
        .par_iter()
        .map(|f| {
            let t = Instant::now();
            (f, analyse_file(f, Options::default()), t.elapsed().as_secs_f64())
        })
        .collect();
    let wall = start.elapsed().as_secs_f64();

    let (mut audio, mut cpu, mut failed) = (0.0, 0.0, 0);
    let (mut meter_ok, mut meter_n, mut bpm_ok, mut bpm_n, mut beat_ok, mut beat_n) = (0, 0, 0, 0, 0, 0);
    let (mut down_ok, mut down_n) = (0, 0);
    for (f, r, secs) in &results {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let a = match r {
            Ok(a) => a,
            Err(e) => {
                failed += 1;
                println!("FAILED {name}: {e:#}");
                continue;
            }
        };
        audio += a.duration;
        cpu += secs;
        let Some(g) = a.analysis.grid.sections.first() else {
            println!("no pulse {name}");
            continue;
        };
        let mut notes = String::new();
        if let Some(l) = labels.get(&name) {
            meter_n += 1;
            if l.meter == g.meter.to_string() { meter_ok += 1 } else { notes += &format!("  WRONG METER, expected {}", l.meter) }
            if let Some(b) = l.bpm {
                bpm_n += 1;
                if (b - g.bpm).abs() < 0.05 { bpm_ok += 1 } else { notes += &format!("  WRONG BPM, expected {b}") }
            }
            if let Some(t) = l.downbeat {
                down_n += 1;
                let bar = 60.0 / g.bpm * g.meter.beats as f64;
                let off = (g.start - t).rem_euclid(bar);
                let off = off.min(bar - off);
                if off < 0.03 { down_ok += 1 } else { notes += &format!("  WRONG DOWNBEAT by {:.0} ms", off * 1000.0) }
            }
        }
        if let Some((rb, wave)) = reference.get(&name) {
            let lag = decode::rekordbox_lag(f);
            let (mut rb, mut wave) = (rb.clone(), wave.clone());
            rb.shift(-lag);
            wave.iter_mut().for_each(|w| w.shift(-lag));
            if let Some((lag, fit)) = wave.as_ref().and_then(|w| waveform_lag(w, &a.waveform)) {
                notes += &format!("  <waveform {lag:+.1} ms, fit {fit:.2}>");
            }
            beat_n += 1;
            let e = beat_error(&rb.compile(), &a.analysis.grid.compile(), a.duration);
            if e < 0.02 { beat_ok += 1 } else { notes += &format!("  beats differ from Rekordbox by {:.0} ms", e * 1000.0) }
            let r = rb.sections.iter().max_by(|a, b| a.bpm.total_cmp(&b.bpm)).map_or(0.0, |s| s.bpm);
            let (shift, down) = against(&rb.compile(), &a.analysis.grid.compile(), a.duration);
            notes += &format!("  [rekordbox {r:.2} BPM, {} sections, ours {:+.1} ms, downbeats {:.0}%]", rb.sections.len(), shift * 1000.0, down * 100.0);
        }
        println!(
            "{:7.2} BPM  {:>5}  {:>4}  conf {:.2}  {:5.0} ms  {name}{notes}",
            g.bpm,
            g.meter.to_string(),
            a.analysis.key.map(|k| k.camelot()).unwrap_or_default(),
            a.analysis.meter_confidence,
            secs * 1000.0
        );
    }
    if let Some(path) = flag("--save") {
        // Same format as the labels, so a corrected copy can serve as labels.
        let lines: Vec<String> = results
            .iter()
            .filter_map(|(f, r, _)| {
                let g = r.as_ref().ok()?.analysis.grid.sections.first()?;
                let name = f.file_name()?.to_string_lossy();
                Some(format!("{name},{},{},{:.4}\n", g.meter, g.bpm, g.start))
            })
            .collect();
        std::fs::write(&path, lines.concat()).with_context(|| format!("cannot write {path}"))?;
    }
    println!("\n{} files, {failed} failed, {:.1} min of audio in {wall:.1} s", files.len(), audio / 60.0);
    if audio > 0.0 {
        println!("{:.2} s per 5-minute track on one core, {:.0}x real time overall", cpu / audio * 300.0, audio / wall);
    }
    for (what, ok, n) in [("meter", meter_ok, meter_n), ("BPM", bpm_ok, bpm_n), ("downbeat", down_ok, down_n), ("beats within 20 ms of Rekordbox", beat_ok, beat_n)] {
        if n > 0 {
            println!("{what}: {ok}/{n} ({:.0}%)", 100.0 * ok as f64 / n as f64);
        }
    }
    Ok(())
}

/// Median of our nearest beat minus the reference beat, and the share of reference
/// downbeats that have one of ours within 30 ms.
fn against(a: &core_model::CompiledGrid, b: &core_model::CompiledGrid, duration: f64) -> (f64, f64) {
    let (mut d, mut bars, mut hits) = (vec![], 0, 0);
    for p in (0..).map(f64::from).take_while(|&p| a.time_of(p) < duration) {
        let t = a.time_of(p);
        d.push(b.time_of(b.pulse_at(t).round()) - t);
        if a.bar_pos(p + 1e-6).beat == 0 {
            bars += 1;
            let q = b.pulse_at(t);
            let near = b.time_of(b.downbeat_before(q + 0.25));
            hits += usize::from((near - t).abs() < 0.03 || (b.time_of(b.downbeat_after(q)) - t).abs() < 0.03);
        }
    }
    d.sort_by(f64::total_cmp);
    (d.get(d.len() / 2).copied().unwrap_or(0.0), hits as f64 / bars.max(1) as f64)
}

/// Median distance between each reference beat and our nearest beat.
fn beat_error(a: &core_model::CompiledGrid, b: &core_model::CompiledGrid, duration: f64) -> f64 {
    let mut d: Vec<f64> = (0..)
        .map(|p| a.time_of(p as f64))
        .take_while(|&t| t < duration)
        .map(|t| (b.time_of(b.pulse_at(t).round()) - t).abs())
        .collect();
    d.sort_by(f64::total_cmp);
    d.get(d.len() / 2).copied().unwrap_or(f64::MAX)
}

fn read_labels(p: &Path) -> Result<HashMap<String, Label>> {
    let text = std::fs::read_to_string(p).with_context(|| format!("cannot read {}", p.display()))?;
    Ok(text
        .lines()
        .filter_map(|l| {
            // Read from the right, because file names may contain commas.
            let mut parts: Vec<&str> = l.rsplit(',').map(str::trim).collect();
            let at = parts.iter().position(|p| p.contains('/'))?;
            let name = parts.split_off(at + 1).into_iter().rev().collect::<Vec<_>>().join(",");
            let number = |i: usize| parts.get(i).and_then(|p| p.parse().ok());
            let bpm = at.checked_sub(1).and_then(number);
            let downbeat = at.checked_sub(2).and_then(number);
            Some((name, Label { meter: parts[at].into(), bpm, downbeat }))
        })
        .collect())
}

/// How much later Rekordbox's waveform runs than ours, in ms, and how well they match.
/// Works on level changes, so different scaling of the levels does not matter.
fn waveform_lag(rb: &core_model::Waveform, ours: &core_model::Waveform) -> Option<(f64, f64)> {
    let edges = |w: &core_model::Waveform| -> Vec<f64> {
        let level = |c: &[u8; 3]| (c[0].max(c[1]).max(c[2]) as f64).sqrt();
        w.columns.windows(2).map(|p| level(&p[1]) - level(&p[0])).collect()
    };
    let (x, y) = (edges(rb), edges(ours));
    const REACH: i64 = 40;
    let score = |lag: i64| -> f64 {
        let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
        for (i, a) in x.iter().enumerate() {
            let Some(b) = usize::try_from(i as i64 - lag).ok().and_then(|j| y.get(j)) else { continue };
            (xy, xx, yy) = (xy + a * b, xx + a * a, yy + b * b);
        }
        xy / (xx * yy).sqrt().max(1e-9)
    };
    let s: Vec<f64> = (-REACH..=REACH).map(score).collect();
    let k = (1..s.len() - 1).max_by(|&a, &b| s[a].total_cmp(&s[b]))?;
    let bend = s[k - 1] - 2.0 * s[k] + s[k + 1];
    let part = if bend < 0.0 { 0.5 * (s[k - 1] - s[k + 1]) / bend } else { 0.0 };
    Some(((k as i64 - REACH) as f64 + part, s[k])).map(|(l, f)| (l * 1000.0 / core_model::WAVEFORM_RATE, f))
}

type Reference = (core_model::Grid, Option<core_model::Waveform>);

fn rekordbox_grids(root: &Path) -> Result<HashMap<String, Reference>> {
    let lib = rekordbox::read_device(root)?;
    Ok(lib
        .tracks
        .iter()
        .filter_map(|t| {
            let anlz = rekordbox::read_anlz(root, t).ok()?;
            Some((Path::new(&t.path).file_name()?.to_string_lossy().into_owned(), (anlz.grid?, anlz.waveform)))
        })
        .collect())
}

fn synth(dir: &Path) -> Result<()> {
    use analysis::synth::{Spec, write_wav};
    use core_model::Meter;
    std::fs::create_dir_all(dir)?;
    let meters: [(Meter, f64); 6] = [
        (Meter::new(4, 4), 124.0),
        (Meter::new(3, 4), 132.0),
        (Meter::new(5, 4), 128.0),
        (Meter::grouped(7, 8, &[2, 2, 3]), 248.0),
        (Meter::grouped(7, 8, &[3, 2, 2]), 232.0),
        (Meter::grouped(9, 8, &[2, 2, 2, 3]), 240.0),
    ];
    let mut labels = String::new();
    for (i, (meter, bpm)) in meters.into_iter().enumerate() {
        let mut s = Spec::new(bpm, meter);
        s.seconds = 180.0;
        s.tonic = 45 + (i as u8 * 7) % 12;
        let name = format!("Test {}-{} at {}.wav", s.meter.beats, s.meter.unit, bpm);
        write_wav(&dir.join(&name), &s)?;
        labels += &format!("{name},{},{bpm},{}\n", s.meter, s.start);
    }
    std::fs::write(dir.join("labels.csv"), labels)?;
    println!("wrote test tracks to {}", dir.display());
    Ok(())
}
