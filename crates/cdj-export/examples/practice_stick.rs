//! Fills a folder like a stick, with generated tracks, to try things out without music:
//!
//!     cargo run --release -p cdj-export --example practice_stick -- <new folder>

use analysis::synth::{Spec, write_wav};
use anyhow::{Context, Result, ensure};
use cdj_export::*;
use core_model::*;
use std::path::PathBuf;

fn main() -> Result<()> {
    let stick = PathBuf::from(std::env::args().nth(1).context("Say which folder to fill.")?);
    ensure!(!stick.exists(), "{} is there already", stick.display());
    let music = stick.with_extension("source");
    std::fs::create_dir_all(&stick)?;
    std::fs::create_dir_all(&music)?;
    let mut tracks = vec![];
    for (title, bpm, meter) in [
        ("Straight", 124.0, Meter::new(4, 4)),
        ("Faster", 128.0, Meter::new(4, 4)),
        ("Siedem ósmych", 240.0, Meter::grouped(7, 8, &[2, 2, 3])),
    ] {
        let mut s = Spec::new(bpm, meter.clone());
        s.seconds = 180.0;
        let source = music.join(format!("{title}.wav"));
        write_wav(&source, &s)?;
        let a = analysis::analyse_file(&source, Default::default())?;
        tracks.push(ExportTrack {
            meta: TrackMeta {
                title: title.into(),
                artist: "Offline DJ".into(),
                duration: a.duration,
                sample_rate: a.sample_rate,
                bit_depth: 16,
                bitrate: 1411,
                ..Default::default()
            },
            source,
            key: Key::parse("Am"),
            grid: Grid::constant(s.start, bpm, meter),
            cues: vec![Cue { kind: CueKind::Hot(0), time: s.start, loop_end: None, label: "Start".into(), color: [10, 200, 30] }],
            waveform: a.waveform,
        });
    }
    let lists = [ExportPlaylist { name: "Practice".into(), folders: vec!["Sets".into()], tracks: vec![0, 1, 2] }];
    let r = export(&stick, &tracks, &lists, ExportOptions::default(), |_| true)?;
    ensure!(r.problems.is_empty(), "{:?}", r.problems);
    println!("{} tracks in {}", r.tracks, stick.display());
    Ok(())
}
