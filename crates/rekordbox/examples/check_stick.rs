//! Reads a Rekordbox stick without writing to it and reports what does not add up.
//! `cargo run --release -p rekordbox --example check_stick -- <usb root>`

use anyhow::{Context, Result};
use core_model::CueKind;
use rekordbox::{RbLibrary, on_device, onelib, onelib_path, read_anlz, read_device};
use std::collections::HashMap;
use std::path::Path;

fn main() -> Result<()> {
    let arg = std::env::args().nth(1).context("usage: check_stick <usb root>")?;
    let root = Path::new(&arg);
    let lib = read_device(root)?;
    summary(&lib);
    match onelib::read(&onelib_path(root)) {
        Ok(one) => {
            summary(&one);
            compare(&lib, &one);
        }
        Err(e) => println!("OneLibrary: {e:#}"),
    }
    analysis(root, &lib);
    Ok(())
}

fn summary(l: &RbLibrary) {
    let n = |f: fn(&rekordbox::RbTrack) -> bool| l.tracks.iter().filter(|t| f(t)).count();
    println!(
        "{:?}: {} tracks, {} playlists with {} entries; no key {}, no BPM {}, no artist {}, no title {}, no length {}",
        l.kind,
        l.tracks.len(),
        l.playlists.len(),
        l.playlists.iter().map(|p| p.tracks.len()).sum::<usize>(),
        n(|t| t.key.is_none()),
        n(|t| t.bpm == 0.0),
        n(|t| t.artist.is_empty()),
        n(|t| t.title.is_empty()),
        n(|t| t.duration == 0.0),
    );
}

fn compare(a: &RbLibrary, b: &RbLibrary) {
    let other: HashMap<&str, &rekordbox::RbTrack> = b.tracks.iter().map(|t| (t.path.as_str(), t)).collect();
    let mut differ: HashMap<&str, (usize, String)> = HashMap::new();
    let mut missing = 0;
    for t in &a.tracks {
        let Some(o) = other.get(t.path.as_str()) else {
            missing += 1;
            continue;
        };
        let mut check = |field, x: String, y: String| {
            if x != y {
                let e = differ.entry(field).or_insert((0, format!("{x:?} / {y:?}")));
                e.0 += 1;
            }
        };
        check("id", t.id.to_string(), o.id.to_string());
        check("title", t.title.clone(), o.title.clone());
        check("artist", t.artist.clone(), o.artist.clone());
        check("album", t.album.clone(), o.album.clone());
        check("genre", t.genre.clone(), o.genre.clone());
        check("comment", t.comment.clone(), o.comment.clone());
        check("key", format!("{:?}", t.key), format!("{:?}", o.key));
        check("bpm", format!("{:.2}", t.bpm), format!("{:.2}", o.bpm));
        check("duration", t.duration.to_string(), o.duration.to_string());
        check("year", t.year.to_string(), o.year.to_string());
        check("sample rate", t.sample_rate.to_string(), o.sample_rate.to_string());
        check("bitrate", t.bitrate.to_string(), o.bitrate.to_string());
        check("file size", t.file_size.to_string(), o.file_size.to_string());
        check("analysis path", t.analysis_path.clone(), o.analysis_path.clone());
    }
    println!("tracks only in the first library: {missing}");
    for (field, (n, example)) in differ {
        println!("  {field} differs on {n} tracks, e.g. {example}");
    }
    let lists = |l: &RbLibrary| -> HashMap<Vec<String>, Vec<u32>> {
        l.playlists.iter().map(|p| (p.path.clone(), p.tracks.clone())).collect()
    };
    let (x, y) = (lists(a), lists(b));
    let same = x.iter().filter(|(k, v)| y.get(*k) == Some(v)).count();
    println!("playlists identical in both: {same} of {} / {}", x.len(), y.len());
    for (k, v) in &x {
        match y.get(k) {
            Some(w) if w != v => println!("  \"{}\": {} / {} tracks or another order", k.join("/"), v.len(), w.len()),
            None => println!("  \"{}\" is only in the first", k.join("/")),
            _ => {}
        }
    }
}

fn analysis(root: &Path, lib: &RbLibrary) {
    let (mut ok, mut no_grid, mut no_wave, mut wave_length, mut bpm_off, mut audio_missing) = (0, 0, 0, 0, 0, 0);
    let (mut hot, mut memory, mut loops, mut labels, mut sections_max) = (0, 0, 0, 0, 0);
    let mut sections: HashMap<usize, usize> = HashMap::new();
    let mut meters: HashMap<String, usize> = HashMap::new();
    let has_audio = root.join("Contents").exists();
    for t in &lib.tracks {
        let name = &t.title;
        if has_audio && !t.audio_path(root).exists() {
            audio_missing += 1;
            println!("  audio missing: {}", t.path);
        }
        let a = match read_anlz(root, t) {
            Ok(a) => a,
            Err(e) => {
                println!("  analysis failed: {name}: {e:#} ({})", on_device(root, &t.analysis_path).exists());
                continue;
            }
        };
        ok += 1;
        match &a.grid {
            Some(g) => {
                *sections.entry(g.sections.len().min(20)).or_default() += 1;
                if let Some((worst, misplaced, n)) = compare_beats(root, t, g)
                    && (worst > 0.002 || misplaced > 0) {
                        println!("  beats: {name}: up to {:.1} ms off, {misplaced} of {n} at another place in the bar", worst * 1000.0);
                    }
                sections_max = sections_max.max(g.sections.len());
                for s in &g.sections {
                    *meters.entry(s.meter.to_string()).or_default() += 1;
                }
                if g.sections.len() == 1 && (g.sections[0].bpm - t.bpm).abs() > 0.02 {
                    bpm_off += 1;
                    println!("  tempo: {name}: grid {:.3}, library {:.2}", g.sections[0].bpm, t.bpm);
                }
            }
            None => {
                no_grid += 1;
                println!("  no grid: {name}");
            }
        }
        match &a.waveform {
            Some(w) => {
                if (w.columns.len() as f64 / 150.0 - t.duration).abs() > 1.5 {
                    wave_length += 1;
                    println!("  waveform: {name}: {:.1} s, track {:.0} s", w.columns.len() as f64 / 150.0, t.duration);
                }
            }
            None => no_wave += 1,
        }
        for c in &a.cues {
            match c.kind {
                CueKind::Hot(_) => hot += 1,
                CueKind::Memory => memory += 1,
            }
            loops += usize::from(c.loop_end.is_some());
            labels += usize::from(!c.label.is_empty());
            if c.time > t.duration + 1.5 || c.loop_end.is_some_and(|e| e <= c.time) {
                println!("  odd cue: {name}: {c:?}");
            }
        }
    }
    let mut sections: Vec<_> = sections.into_iter().collect();
    sections.sort();
    println!("analysis read: {ok} of {}; no grid {no_grid}, no waveform {no_wave}, wrong waveform length {wave_length}, tempo mismatch {bpm_off}, audio missing {audio_missing}", lib.tracks.len());
    println!("grid sections per track: {sections:?}, most {sections_max}; meters: {meters:?}");
    println!("cues: {hot} hot, {memory} memory, {loops} loops, {labels} with names");
}

/// Largest distance between a stored beat and ours, in seconds, and how many beats
/// have another place in the bar.
fn compare_beats(root: &Path, t: &rekordbox::RbTrack, g: &core_model::Grid) -> Option<(f64, usize, usize)> {
    let mut file = rbox_anlz::Anlz::load(on_device(root, &t.analysis_path)).ok()?;
    let raw = file.get_beat_grid().ok()??;
    let c = g.compile();
    let first = c.pulse_at(raw.beats.first()?.time as f64 / 1000.0).round();
    let (mut worst, mut misplaced) = (0.0f64, 0);
    for (i, b) in raw.beats.iter().enumerate() {
        // Beats of an older grid can follow the real ones; the importer drops them.
        if i > 0 && b.time <= raw.beats[i - 1].time {
            println!("  leftover beats: {}: {} of {}", t.title, raw.beats.len() - i, raw.beats.len());
            break;
        }
        let p = first + i as f64;
        worst = worst.max((c.time_of(p) - b.time as f64 / 1000.0).abs());
        misplaced += usize::from(c.bar_pos(p + 1e-6).beat + 1 != b.beat_number as u32);
    }
    Some((worst, misplaced, raw.beats.len()))
}
