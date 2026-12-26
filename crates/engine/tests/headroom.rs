//! Measures time, so it has a program of its own: Cargo runs those one after another,
//! and other tests would steal the processor.

use core_model::{Grid, Meter};
use decode::PcmTrack;
use engine::*;
use std::sync::Arc;

#[test]
fn rendering_leaves_plenty_of_headroom() {
    let (mut e, h) = new_engine(48000);
    for (deck, bpm, meter) in [(0, 124.0, Meter::new(4, 4)), (1, 248.0, Meter::new(7, 8))] {
        let tone: Vec<[f32; 2]> = (0..44100 * 60).map(|i| [((i * (deck + 3)) as f32 * 0.01).sin() * 0.5; 2]).collect();
        let grid = Arc::new(Grid::constant(0.5, bpm, meter).compile());
        h.send(Command::Load { deck, track: Arc::new(PcmTrack::from_frames(44100, &tone)), grid, auto_gain: 1.0 });
    }
    for d in 0..2 {
        h.send(Command::Rate(d, 1.04));
        h.send(Command::Fx { deck: d, kind: FxKind::Reverb });
        h.send(Command::FxWet(d, 0.5));
        h.send(Command::Sync(d, SyncMode::Beat));
        h.send(Command::Play(d, true));
    }
    let (mut m, mut c) = ([[0.0; 2]; 128], [[0.0; 2]; 128]);
    let mut worst = 0.0f64;
    let mut slow = vec![];
    let start = std::time::Instant::now();
    for i in 0..3750 {
        if i % 500 == 499 {
            // Hot cue with keylock on: the most expensive thing a deck can do.
            h.send(Command::Seek(0, 10.0));
        }
        let t = std::time::Instant::now();
        e.render(&mut m, &mut c);
        let took = t.elapsed().as_secs_f64();
        worst = worst.max(took);
        if took > 0.00267 { slow.push(i); }
    }
    let mean = start.elapsed().as_secs_f64() / 3750.0;
    println!("128-frame buffer of 2.67 ms: mean {:.3} ms, worst {:.3} ms", mean * 1e3, worst * 1e3);
    assert!(mean < 0.0013, "mean {mean}");
    // A single slow buffer can be the operating system; the jumps come every 500.
    let late = slow.iter().filter(|&&i| i % 500 >= 499 || i % 500 < 20).count();
    assert!(late <= 2, "{late} buffers after a jump took too long");
}
