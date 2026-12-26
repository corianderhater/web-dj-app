//! Drives the engine without a sound card and checks timing against the grids.

use core_model::{CompiledGrid, Grid, Meter, Ratio};
use decode::PcmTrack;
use engine::*;
use std::sync::Arc;

const SR: u32 = 48000;

/// A click on every pulse, louder on downbeats, so beats can be found in the output.
fn clicks(sr: u32, grid: &CompiledGrid, seconds: f64) -> Arc<PcmTrack> {
    let mut f = vec![[0.0f32; 2]; (seconds * sr as f64) as usize];
    for p in 0.. {
        let t = grid.time_of(p as f64);
        if t >= seconds - 0.1 { break; }
        let g = if grid.bar_pos(p as f64).beat == 0 { 0.9 } else { 0.45 };
        let at = (t * sr as f64).round() as usize;
        for i in 0..sr as usize / 100 {
            let x = i as f32 / sr as f32;
            let v = (x * 1500.0 * std::f32::consts::TAU).cos() * (-x * 700.0).exp() * g;
            f[at + i] = [v, v];
        }
    }
    Arc::new(PcmTrack::from_frames(sr, &f))
}

struct Rig { e: Engine, h: EngineHandle, grids: Vec<Arc<CompiledGrid>> }

impl Rig {
    fn new(decks: &[(f64, Meter, u32)]) -> Self {
        let (e, h) = new_engine(SR);
        let mut grids = vec![];
        for (i, (bpm, m, sr)) in decks.iter().enumerate() {
            let g = Arc::new(Grid::constant(0.5, *bpm, m.clone()).compile());
            h.send(Command::Load { deck: i, track: clicks(*sr, &g, 60.0), grid: g.clone(), auto_gain: 1.0 });
            grids.push(g);
        }
        h.send(Command::Master(1.0));
        Rig { e, h, grids }
    }
    fn run(&mut self, seconds: f64) -> Vec<f32> {
        let mut out = vec![];
        let n = (seconds * SR as f64) as usize / 256;
        for _ in 0..n {
            let (mut m, mut c) = ([[0.0; 2]; 256], [[0.0; 2]; 256]);
            self.e.render(&mut m, &mut c);
            out.extend(m.iter().map(|x| x[0]));
        }
        out
    }
    fn pulse(&self, d: usize) -> f64 { self.grids[d].pulse_at(self.h.shared.position(d)) }
    /// Difference from the nearest shared beat in milliseconds of track 1 time.
    fn phase_error_ms(&self, ratio: f64) -> f64 {
        let x = self.pulse(1) - self.pulse(0) * ratio;
        (x - x.round()) * 60000.0 / self.grids[1].bpm_at(1.0)
    }
}

/// Times in seconds where a click starts.
fn onsets(x: &[f32]) -> Vec<f64> {
    let mut v = vec![];
    let mut quiet = 10_000;
    for (i, s) in x.iter().enumerate() {
        if s.abs() > 0.12 {
            if quiet > 2000 { v.push(i as f64 / SR as f64); }
            quiet = 0;
        } else { quiet += 1; }
    }
    v
}

fn assert_even(t: &[f64], period: f64, tolerance: f64) {
    assert!(t.len() > 4, "only {} clicks", t.len());
    for w in t.windows(2) {
        assert!((w[1] - w[0] - period).abs() < tolerance, "gap of {:.4} s instead of {period:.4}", w[1] - w[0]);
    }
}

#[test]
fn plays_at_the_right_speed_with_and_without_keylock() {
    for (keylock, sr) in [(false, 48000), (true, 48000), (false, 44100), (true, 44100)] {
        let mut r = Rig::new(&[(120.0, Meter::new(4, 4), sr)]);
        r.h.send(Command::Keylock(0, keylock));
        r.h.send(Command::Rate(0, 1.06));
        r.h.send(Command::Play(0, true));
        let out = r.run(8.0);
        assert!((r.h.shared.position(0) - 0.5 - 8.0 * 1.06).abs() < 0.01);
        let t = onsets(&out);
        assert_even(&t[1..], 0.5 / 1.06, 0.004);
        // The audible click must match the reported position, latency included.
        let expected = 0.5 / 1.06;
        let late = |beat: f64| t.iter().map(|x| x - expected * beat).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap();
        assert!(late(1.0).abs() < 0.006 && late(10.0).abs() < 0.006, "keylock {keylock}, {sr} Hz: off by {} s", late(10.0));
    }
}

#[test]
fn any_length_loops_stay_on_the_beat() {
    for keylock in [false, true] {
        for beats in [1.0, 3.0, 5.0, 7.0] {
            let mut r = Rig::new(&[(150.0, Meter::new(4, 4), 44100)]);
            r.h.send(Command::Keylock(0, keylock));
            r.h.send(Command::Rate(0, 1.03));
            r.h.send(Command::Play(0, true));
            r.run(1.0);
            r.h.send(Command::LoopBeats(0, beats));
            let t = onsets(&r.run(12.0));
            assert_even(&t[1..], 0.4 / 1.03, 0.005);
            let (a, b, on) = r.h.shared.loop_range(0);
            assert!(on && (b - a - beats * 0.4).abs() < 1e-6);
            assert!((a..b).contains(&r.h.shared.position(0)));
        }
    }
}

#[test]
fn bar_loops_and_jumps_use_the_tracks_own_meter() {
    let mut r = Rig::new(&[(240.0, Meter::grouped(7, 8, &[2, 2, 3]), 48000)]);
    r.h.send(Command::Play(0, true));
    r.run(1.0);
    r.h.send(Command::LoopBars(0, 3));
    r.run(0.1);
    let (a, b, _) = r.h.shared.loop_range(0);
    assert!((b - a - 21.0 * 0.25).abs() < 1e-6);
    r.h.send(Command::LoopAddBars(0, -1));
    r.h.send(Command::LoopAddBeats(0, 1.0));
    r.run(0.1);
    let (a, b, _) = r.h.shared.loop_range(0);
    assert!((b - a - 15.0 * 0.25).abs() < 1e-6);
    r.h.send(Command::LoopExit(0));
    let before = r.pulse(0);
    r.h.send(Command::BarJump(0, 2));
    r.run(0.2);
    let moved = r.pulse(0) - before - 0.2 * 4.0;
    assert!((moved - 14.0).abs() < 0.05, "moved {moved}");
}

#[test]
fn triplet_rolls_return_to_where_the_track_would_be() {
    let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000)]);
    r.h.send(Command::Play(0, true));
    r.run(2.0);
    let start = r.h.shared.position(0);
    r.h.send(Command::LoopBeats(0, 1.0 / 3.0));
    let n = (3.0 * SR as f64) as usize / 256 * 256;
    r.run(3.0);
    assert!((r.h.shared.position(0) - start).abs() < 0.2);
    r.h.send(Command::LoopExit(0));
    r.run(0.0054);
    let expect = start + (n + 256) as f64 / SR as f64;
    assert!((r.h.shared.position(0) - expect).abs() < 0.002);
}

#[test]
fn beat_sync_locks_and_holds() {
    let mut r = Rig::new(&[(124.0, Meter::new(4, 4), 44100), (131.3, Meter::new(4, 4), 48000)]);
    r.h.send(Command::Play(0, true));
    r.run(3.17);
    r.h.send(Command::Sync(1, SyncMode::Beat));
    r.h.send(Command::Play(1, true));
    r.run(1.0);
    assert!(r.phase_error_ms(1.0).abs() < 1.0, "{} ms", r.phase_error_ms(1.0));
    // Moving the leader's tempo takes the follower along.
    r.h.send(Command::Rate(0, 0.96));
    r.run(10.0);
    assert!(r.phase_error_ms(1.0).abs() < 1.0);
    assert!((r.h.shared.deck(1).rate - 124.0 * 0.96 / 131.3).abs() < 1e-3);
    // Both decks together must sound like one click track.
    let t = onsets(&r.run(10.0));
    assert_even(&t[1..], 60.0 / (124.0 * 0.96), 0.004);
}

#[test]
fn nudging_shifts_the_phase_and_keeps_it() {
    let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000), (120.0, Meter::new(4, 4), 48000)]);
    r.h.send(Command::Play(0, true));
    r.h.send(Command::Sync(1, SyncMode::Beat));
    r.h.send(Command::Play(1, true));
    r.run(1.0);
    r.h.send(Command::Nudge(1, 0.04));
    r.run(0.5);
    r.h.send(Command::Nudge(1, 0.0));
    r.run(4.0);
    let e = r.phase_error_ms(1.0);
    assert!((e - 20.0).abs() < 1.5, "offset is {e} ms");
}

#[test]
fn bar_sync_puts_downbeats_together_across_meters() {
    // The 7/8 grid counts eighths at twice the pulse of the 4/4 track.
    let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000), (236.0, Meter::new(7, 8), 44100)]);
    r.h.send(Command::Play(0, true));
    r.run(5.3);
    r.h.send(Command::Sync(1, SyncMode::Bar));
    r.h.send(Command::Play(1, true));
    r.run(0.05);
    let d = r.h.shared.deck(1);
    assert_eq!(d.ratio, Ratio::new(2, 1));
    assert!((d.rate - 240.0 / 236.0).abs() < 1e-3, "rate {}", d.rate);
    // At the leader's last downbeat the follower was on one as well.
    let (a, b) = (r.pulse(0), r.pulse(1));
    let since = a - r.grids[0].downbeat_before(a);
    let there = b - since * 2.0;
    assert_eq!(r.grids[1].bar_pos(there.round()).beat, 0);
    assert!((there - there.round()).abs() < 0.02);
    // Downbeats meet again after 7 bars of 4/4, which are 8 bars of 7/8.
    let next = core_model::next_shared_downbeat(&r.grids[0], a, &r.grids[1], b, d.ratio, 512.0).unwrap();
    assert!((next - (28.0 - since)).abs() < 0.05, "{next}");
}

#[test]
fn ratio_sync_three_against_two() {
    let mut r = Rig::new(&[(100.0, Meter::new(4, 4), 48000), (148.0, Meter::new(6, 8), 48000)]);
    r.h.send(Command::Play(0, true));
    r.run(2.4);
    r.h.send(Command::Sync(1, SyncMode::Ratio { ratio: Ratio::new(3, 2) }));
    r.h.send(Command::Play(1, true));
    r.run(6.0);
    let x = r.pulse(1) - r.pulse(0) * 1.5;
    assert!((x * 2.0 - (x * 2.0).round()).abs() < 0.01);
    assert!((r.h.shared.deck(1).rate - 150.0 / 148.0).abs() < 1e-3);
}

#[test]
fn quantised_jumps_keep_the_beat() {
    for keylock in [false, true] {
        for wait in [0.10, 0.27, 0.40, 0.46] {
            let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000)]);
            r.h.send(Command::Keylock(0, keylock));
            r.h.send(Command::Rate(0, if keylock { 1.02 } else { 1.0 }));
            r.h.send(Command::Play(0, true));
            let mut out = r.run(3.0 + wait);
            r.h.send(Command::Jump(0, 0.5 + 40.0 * 0.5));
            out.extend(r.run(3.0));
            assert!(r.h.shared.position(0) > 20.0);
            let rate = if keylock { 1.02 } else { 1.0 };
            assert_even(&onsets(&out)[1..], 0.5 / rate, 0.005);
        }
    }
}

#[test]
fn cue_button_works_like_on_a_cdj() {
    let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000)]);
    r.run(0.1);
    assert!((r.h.shared.cue(0) - 0.5).abs() < 1e-9);
    r.h.send(Command::CuePress(0));
    r.run(0.3);
    assert!(r.h.shared.playing(0));
    r.h.send(Command::CueRelease(0));
    r.run(0.1);
    assert!(!r.h.shared.playing(0) && (r.h.shared.position(0) - 0.5).abs() < 1e-6);
    r.h.send(Command::Seek(0, 2.03));
    r.h.send(Command::CuePress(0));
    r.run(0.1);
    assert!((r.h.shared.cue(0) - 2.0).abs() < 1e-6, "cue snaps to the beat");
}

#[test]
fn no_clicks_and_no_overload() {
    // A steady tone makes any jump in the waveform visible.
    let tone: Vec<[f32; 2]> = (0..48000 * 30).map(|i| [(i as f32 * 220.0 * std::f32::consts::TAU / 48000.0).sin() * 0.7; 2]).collect();
    let (e, h) = new_engine(SR);
    let grid = Arc::new(Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile());
    for d in 0..2 {
        h.send(Command::Load { deck: d, track: Arc::new(PcmTrack::from_frames(48000, &tone)), grid: grid.clone(), auto_gain: 1.0 });
        h.send(Command::Keylock(d, false));
    }
    let mut r = Rig { e, h, grids: vec![] };
    r.h.send(Command::Play(0, true));
    let mut out = r.run(1.0);
    let mut worst = (0.0, 0);
    for (k, c) in [Command::Seek(0, 7.123), Command::LoopBeats(0, 0.3), Command::LoopExit(0), Command::Play(0, false), Command::Play(0, true),
              Command::Eq(0, EqBand::Low, 0.0), Command::Filter(0, 0.6), Command::Fader(0, 0.0)].into_iter().enumerate() {
        r.h.send(c);
        let from = out.len() - 1;
        out.extend(r.run(0.2));
        let step = out[from..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        if step > worst.0 { worst = (step, k); }
    }
    assert!(worst.0 < 0.06, "largest step {} after command {}", worst.0, worst.1);
    r.h.send(Command::Fader(0, 1.0));
    r.h.send(Command::Filter(0, 0.0));
    r.h.send(Command::Trim(0, 4.0));
    r.h.send(Command::Play(1, true));
    let loud = r.run(1.0);
    assert!(loud.iter().all(|x| x.abs() <= 0.99));
}

#[test]
fn effects_stay_finite_and_die_away() {
    let check = |kind: FxKind| {
        let mut r = Rig::new(&[(140.0, Meter::new(5, 4), 48000)]);
        r.h.send(Command::Fx { deck: 0, kind });
        r.h.send(Command::FxBeats(0, 5.0));
        r.h.send(Command::FxWet(0, 1.0));
        r.h.send(Command::FxParam(0, 1.0));
        r.h.send(Command::Play(0, true));
        let out = r.run(6.0);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        r.h.send(Command::FxParam(0, 0.0));
        r.h.send(Command::FxWet(0, 0.0));
        r.h.send(Command::Play(0, false));
        let tail = r.run(25.0);
        assert!(tail[tail.len() - 1000..].iter().all(|x| x.abs() < 1e-3), "{kind:?} keeps ringing");
    };
    std::thread::scope(|s| {
        for kind in [FxKind::Echo, FxKind::Reverb, FxKind::Flanger, FxKind::Gate, FxKind::Filter] {
            s.spawn(move || check(kind));
        }
    });
}
