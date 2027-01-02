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
fn three_four_meets_four_four_every_twelve_beats() {
    let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000), (116.0, Meter::new(3, 4), 44100)]);
    r.h.send(Command::Play(0, true));
    r.run(5.3);
    r.h.send(Command::Sync(1, SyncMode::Bar));
    r.h.send(Command::Play(1, true));
    r.run(0.05);
    let ratio = r.h.shared.deck(1).ratio;
    assert_eq!(ratio, Ratio::ONE);
    let (a, b) = (r.pulse(0), r.pulse(1));
    let down = r.grids[0].downbeat_before(a);
    let there = b - (a - down);
    assert_eq!(r.grids[1].bar_pos(there.round()).beat, 0);
    assert!((there - there.round()).abs() < 0.02);
    // The bars meet 12 beats after that, and still do so after a while.
    for seconds in [0.0, 20.0] {
        r.run(seconds);
        let (a, b) = (r.pulse(0), r.pulse(1));
        let next = core_model::next_shared_downbeat(&r.grids[0], a, &r.grids[1], b, ratio, 512.0).unwrap();
        let bars = (a + next - down) / 12.0;
        assert!(next < 12.05 && (bars - bars.round()).abs() < 0.01, "{next}");
    }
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
        for unit in 0..FX_UNITS {
            r.h.send(Command::Fx(0, unit, kind));
            r.h.send(Command::FxBeats(0, unit, 5.0));
            r.h.send(Command::FxWet(0, unit, 1.0));
            for k in 0..FX_PARAMS {
                r.h.send(Command::FxParam(0, unit, k, 1.0));
            }
        }
        r.h.send(Command::Play(0, true));
        let out = r.run(6.0);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        for unit in 0..FX_UNITS {
            r.h.send(Command::FxParam(0, unit, 0, 0.0));
            r.h.send(Command::FxWet(0, unit, 0.0));
        }
        r.h.send(Command::Play(0, false));
        let tail = r.run(25.0);
        assert!(tail[tail.len() - 1000..].iter().all(|x| x.abs() < 1e-3), "{kind:?} keeps ringing");
    };
    std::thread::scope(|s| {
        for kind in FxKind::ALL {
            s.spawn(move || check(kind));
        }
    });
}

/// A steady tone on deck 1, playing, so that any jump in the waveform is visible.
fn tone_rig(hz: f32) -> Rig {
    let tone: Vec<[f32; 2]> = (0..48000 * 30).map(|i| [(i as f64 * hz as f64 * std::f64::consts::TAU / 48000.0).sin() as f32 * 0.5; 2]).collect();
    let (e, h) = new_engine(SR);
    let grid = Arc::new(Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile());
    let tone = Arc::new(PcmTrack::from_frames(48000, &tone));
    for d in 0..DECKS {
        h.send(Command::Load { deck: d, track: tone.clone(), grid: grid.clone(), auto_gain: 1.0 });
        h.send(Command::Keylock(d, false));
    }
    h.send(Command::Master(1.0));
    h.send(Command::Play(0, true));
    Rig { e, h, grids: vec![] }
}

fn set_fx(r: &Rig, unit: usize, kind: FxKind) {
    let (wet, params) = kind.defaults();
    r.h.send(Command::Fx(0, unit, kind));
    for (k, v) in params.into_iter().enumerate() { r.h.send(Command::FxParam(0, unit, k, v)); }
    r.h.send(Command::FxWet(0, unit, wet));
}

fn rms(x: &[f32]) -> f32 { (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() }

#[test]
fn decks_play_together_on_their_sides_of_the_crossfader() {
    let level = |deck: usize, x: f32, side: Option<Side>| {
        let mut r = tone_rig(220.0);
        r.h.send(Command::Play(0, false));
        r.h.send(Command::Play(deck, true));
        if let Some(s) = side { r.h.send(Command::Side(deck, s)); }
        r.h.send(Command::Crossfader(x));
        r.run(0.2);
        rms(&r.run(0.5))
    };
    for d in 0..DECKS {
        let (left, right) = (level(d, -1.0, None), level(d, 1.0, None));
        let (on, off) = if d % 2 == 0 { (left, right) } else { (right, left) };
        assert!(on > 0.3 && off < 1e-3, "deck {d}: {left} {right}");
    }
    assert!(level(2, 1.0, Some(Side::Thru)) > 0.3 && level(2, 1.0, Some(Side::B)) > 0.3);

    let grids = [(124.0, 48000), (128.0, 44100), (120.0, 48000), (126.5, 44100)].map(|(bpm, sr)| (bpm, Meter::new(4, 4), sr));
    let mut r = Rig::new(&grids);
    r.h.send(Command::Play(0, true));
    r.run(1.3);
    for d in 1..grids.len() {
        r.h.send(Command::Sync(d, SyncMode::Bar));
        r.h.send(Command::Play(d, true));
    }
    r.run(3.0);
    for d in 1..grids.len() {
        let x = (r.pulse(d) - r.pulse(0)) / 4.0;
        assert!((x - x.round()).abs() < 0.003, "deck {d} is {x} bars away");
    }
}

#[test]
fn switching_effects_does_not_click() {
    for unit in 0..FX_UNITS {
        // Without the kinds that cut or distort on purpose.
        for kind in [FxKind::Echo, FxKind::Reverb, FxKind::Flanger, FxKind::Filter, FxKind::Phaser, FxKind::Chorus, FxKind::Roll] {
            let mut r = tone_rig(220.0);
            let mut out = r.run(0.6);
            set_fx(&r, unit, kind);
            out.extend(r.run(2.7));
            r.h.send(Command::FxWet(0, unit, 0.0));
            out.extend(r.run(0.3));
            r.h.send(Command::Fx(0, unit, FxKind::None));
            out.extend(r.run(0.3));
            let step = out[1000..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            // The tone itself moves by up to 0.0144 per sample.
            assert!(step < 0.06, "{kind:?}: a step of {step}");
        }
    }
}

#[test]
fn every_effect_can_be_heard_and_keeps_its_level() {
    let dry = rms(&tone_rig(1000.0).run(3.0)[SR as usize..]);
    for kind in FxKind::ALL.into_iter().skip(1) {
        let mut r = tone_rig(1000.0);
        let plain = r.run(1.0);
        set_fx(&r, 0, kind);
        let out = r.run(3.0);
        let wet = rms(&out[SR as usize..]);
        assert!(wet > dry * 0.3 && wet < dry * 2.0, "{kind:?}: {wet} instead of {dry}");
        // A roll of a steady tone sounds the same; it has a test of its own.
        if kind != FxKind::Roll {
            let mut same = tone_rig(1000.0);
            let clean = same.run(4.0);
            let diff = rms(&clean[plain.len()..].iter().zip(&out).map(|(a, b)| a - b).collect::<Vec<_>>());
            assert!(diff > dry * 0.1, "{kind:?} does nothing");
        }
        assert!(r.run(0.1).iter().all(|x| x.is_finite()));
    }
}

#[test]
fn a_roll_repeats_the_beat_in_time_and_lets_go() {
    // Clicks at 120 bpm, downbeats twice as loud: a roll of the downbeat makes them all loud.
    for late in [0.05, 0.2, 0.4] {
        let mut r = Rig::new(&[(120.0, Meter::new(4, 4), 48000)]);
        r.h.send(Command::Keylock(0, false));
        r.h.send(Command::Play(0, true));
        set_fx(&r, 0, FxKind::Roll);
        r.h.send(Command::FxWet(0, 0, 0.0));
        // Playing starts on the first downbeat; this is into the third bar.
        r.run(4.0 + late);
        r.h.send(Command::FxWet(0, 0, 1.0));
        let out = r.run(4.0);
        let t = onsets(&out);
        assert_even(&t, 0.5, 0.004);
        for &at in &t {
            let i = (at * SR as f64) as usize;
            let peak = out[i..i + 200].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.7, "pressed {late} s late: a quiet beat at {at}");
        }
        // The track went on underneath.
        assert!((r.h.shared.position(0) - 0.5 - 8.0 - late).abs() < 0.02);
        // Half the length gives twice the clicks only if the piece starts on the beat.
        r.h.send(Command::FxBeats(0, 0, 0.5));
        r.run(0.5);
        assert_even(&onsets(&r.run(2.0)), 0.25, 0.004);
        // A stopped deck is silent.
        r.h.send(Command::Play(0, false));
        r.run(0.2);
        assert!(r.run(1.0).iter().all(|x| x.abs() < 1e-3));
    }
}

#[test]
fn drive_folds_back_less_than_plain_clipping() {
    // A 9 kHz tone: its third harmonic, 27 kHz, would come back at 21 kHz, the fifth, 45 kHz, at 3 kHz.
    let mut r = tone_rig(9000.0);
    for (k, v) in [1.0, 1.0, 0.0].into_iter().enumerate() { r.h.send(Command::FxParam(0, 0, k, v)); }
    r.h.send(Command::Fx(0, 0, FxKind::Drive));
    r.h.send(Command::FxWet(0, 0, 1.0));
    r.run(0.5);
    let out = r.run(1.0);
    let level = |x: &[f32], hz: f64| {
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let a = i as f64 * hz * std::f64::consts::TAU / SR as f64;
            (s, c) = (s + *v as f64 * a.sin(), c + *v as f64 * a.cos());
        }
        s.hypot(c) / x.len() as f64
    };
    let plain: Vec<f32> = (0..out.len()).map(|i| (40.0 * 0.5 * (i as f64 * 9000.0 * std::f64::consts::TAU / SR as f64).sin()).tanh() as f32).collect();
    let share = |x: &[f32]| level(x, 3000.0) / level(x, 9000.0);
    assert!(share(&out) < share(&plain) * 0.5, "{} against {}", share(&out), share(&plain));
}

#[test]
fn the_master_deck_can_be_handed_over() {
    let deck = |bpm| (bpm, Meter::new(4, 4), 48000);
    let mut r = Rig::new(&[deck(120.0), deck(126.0), deck(124.0)]);
    for d in 0..3 {
        r.h.send(Command::Sync(d, SyncMode::Beat));
    }
    r.h.send(Command::Play(0, true));
    r.run(1.3);
    r.h.send(Command::Play(1, true));
    r.run(1.0);
    assert_eq!(r.h.shared.leader(), Some(0));
    // Placed by ear, 20 ms from where the grids say.
    r.h.send(Command::Nudge(1, 0.04));
    r.run(0.5);
    r.h.send(Command::Nudge(1, 0.0));
    r.run(1.0);
    let before = r.phase_error_ms(1.0);
    assert!(before > 15.0, "{before} ms");

    // Handing over is not heard: same tempo, same place.
    r.h.send(Command::Leader(1));
    r.run(3.0);
    assert_eq!((r.h.shared.leader(), r.h.shared.next_leader()), (Some(1), None));
    assert!((r.h.shared.tempo(1) - 120.0 / 126.0).abs() < 1e-3);
    assert!((r.phase_error_ms(1.0) - before).abs() < 1.5, "{} ms, was {before}", r.phase_error_ms(1.0));
    // Now the old master follows.
    r.h.send(Command::Rate(1, 1.0));
    r.run(1.0);
    assert!((r.h.shared.tempo(0) - 126.0 / 120.0).abs() < 1e-3);

    // A stopped deck waits, can be called off, and leads once it plays.
    r.h.send(Command::Leader(2));
    r.run(0.1);
    assert_eq!((r.h.shared.leader(), r.h.shared.next_leader()), (Some(1), Some(2)));
    r.h.send(Command::Leader(2));
    r.run(0.1);
    assert_eq!(r.h.shared.next_leader(), None);
    r.h.send(Command::Leader(2));
    r.h.send(Command::Play(2, true));
    r.run(0.1);
    assert_eq!((r.h.shared.leader(), r.h.shared.next_leader()), (Some(2), None));

    // When it stops another deck takes over, and keeps the lead when it comes back.
    r.h.send(Command::Play(2, false));
    r.run(0.2);
    let heir = r.h.shared.leader();
    assert_ne!(heir, Some(2));
    let tempo = r.h.shared.tempo(heir.unwrap());
    r.h.send(Command::Rate(2, 1.05));
    r.h.send(Command::Play(2, true));
    r.run(0.5);
    assert_eq!((r.h.shared.leader(), r.h.shared.tempo(heir.unwrap())), (heir, tempo));
}

#[test]
fn a_new_master_never_leaves_the_decks_apart() {
    let deck = |bpm| (bpm, Meter::new(4, 4), 48000);
    // An unsynced deck becomes the master: the synced one lines up with it at once.
    let mut r = Rig::new(&[deck(120.0), deck(126.0)]);
    r.h.send(Command::Sync(0, SyncMode::Bar));
    r.h.send(Command::Play(0, true));
    r.run(1.37);
    r.h.send(Command::Play(1, true));
    r.run(1.0);
    r.h.send(Command::Leader(1));
    r.run(0.1);
    assert!((r.h.shared.tempo(1) - 1.0).abs() < 1e-9);
    let bars = (r.pulse(1) - r.pulse(0)) / 4.0;
    assert!((bars - bars.round()).abs() < 0.003, "{bars} bars");

    // A synced deck that is chosen before it plays fits in; the deck being heard stays.
    let mut r = Rig::new(&[deck(120.0), deck(126.0)]);
    for d in 0..2 {
        r.h.send(Command::Sync(d, SyncMode::Beat));
    }
    r.h.send(Command::Play(0, true));
    r.run(1.37);
    r.h.send(Command::Leader(1));
    let start = r.h.shared.position(0);
    r.h.send(Command::Play(1, true));
    let n = r.run(1.0).len() as f64 / SR as f64;
    assert_eq!(r.h.shared.leader(), Some(1));
    assert!((r.h.shared.position(0) - start - n).abs() < 1e-3);
    assert!(r.phase_error_ms(1.0).abs() < 1.0, "{} ms", r.phase_error_ms(1.0));

    // The master stops: a deck that followed it goes before one that runs on its own.
    let mut r = Rig::new(&[deck(120.0), deck(131.0), deck(126.0)]);
    r.h.send(Command::Play(0, true));
    r.h.send(Command::Sync(2, SyncMode::Beat));
    r.h.send(Command::Play(1, true));
    r.h.send(Command::Play(2, true));
    r.run(1.0);
    r.h.send(Command::Play(0, false));
    r.run(0.2);
    assert_eq!(r.h.shared.leader(), Some(2));
    assert!((r.h.shared.tempo(2) - 120.0 / 126.0).abs() < 1e-3);
}

#[test]
fn an_empty_deck_rests_but_lets_its_echo_ring() {
    let mut r = tone_rig(220.0);
    r.h.send(Command::Play(0, false));
    r.h.send(Command::Play(15, true));
    r.h.send(Command::Fx(15, 0, FxKind::Echo));
    r.h.send(Command::FxBeats(15, 0, 4.0));
    r.h.send(Command::FxWet(15, 0, 0.6));
    r.run(2.5);
    r.h.send(Command::Unload(15));
    r.run(0.1);
    assert!(rms(&r.run(3.0)) > 0.02, "the echo was cut off");
    r.run(30.0);
    // Rested by now. A new track is heard at once, with what was set in the meantime.
    r.h.send(Command::FxWet(15, 0, 0.0));
    r.h.send(Command::Fader(15, 0.5));
    let grid = Arc::new(Grid::constant(0.0, 120.0, Meter::new(4, 4)).compile());
    r.h.send(Command::Load { deck: 15, track: Arc::new(PcmTrack::from_frames(48000, &vec![[0.5; 2]; 48000 * 5])), grid, auto_gain: 1.0 });
    r.h.send(Command::Play(15, true));
    r.run(0.2);
    assert!((r.run(0.1).last().unwrap() - 0.125).abs() < 0.01);
}

#[test]
fn decks_can_follow_the_clock() {
    let deck = |bpm| (bpm, Meter::new(4, 4), 48000);
    let mut r = Rig::new(&[deck(120.0), deck(126.0), deck(124.0)]);
    for d in 0..3 {
        r.h.send(Command::Sync(d, SyncMode::Bar));
    }
    // Follower and clock, in pulses.
    let apart = |r: &Rig, d: usize| {
        let x = (r.pulse(d) - r.grids[d].downbeat_before(0.0) - r.h.shared.clock().beat) / 4.0;
        (x - x.round()).abs() * 4.0
    };
    // While a deck leads, the clock shows its tempo and beat.
    r.h.send(Command::Rate(0, 1.02));
    r.h.send(Command::Play(0, true));
    r.run(1.37);
    r.h.send(Command::Play(1, true));
    r.run(2.0);
    let c = r.h.shared.clock();
    assert!(!c.leads && (c.bpm - 122.4).abs() < 1e-6 && c.beats == 4 && apart(&r, 0) < 0.02, "{c:?}");

    // Taking over is not heard: both decks go on as they were.
    let was = [r.h.shared.position(0), r.h.shared.position(1)];
    r.h.send(Command::ClockLeader(true));
    let n = r.run(3.0).len() as f64 / SR as f64;
    assert_eq!((r.h.shared.leader(), r.h.shared.clock().leads), (None, true));
    assert!((r.h.shared.position(0) - was[0] - n * 1.02).abs() < 1e-3);
    assert!((r.h.shared.position(1) - was[1] - n * 122.4 / 126.0).abs() < 1e-3);

    // A new tempo takes all of them along, and they stay together.
    r.h.send(Command::ClockBpm(128.0));
    r.run(10.0);
    assert!((r.h.shared.tempo(0) - 128.0 / 120.0).abs() < 1e-9 && (r.h.shared.tempo(1) - 128.0 / 126.0).abs() < 1e-9);
    assert!(apart(&r, 0) < 0.02 && apart(&r, 1) < 0.02 && r.phase_error_ms(1.0).abs() < 1.0);
    // The clock leads on when the decks stop, and a deck that starts now fits in.
    r.h.send(Command::Play(0, false));
    r.run(0.33);
    r.h.send(Command::Play(2, true));
    r.run(1.0);
    assert!(r.h.shared.clock().leads && apart(&r, 2) < 0.02, "{}", apart(&r, 2));

    // Giving the lead back changes nothing until the DJ does.
    r.h.send(Command::ClockLeader(false));
    r.run(0.5);
    let l = r.h.shared.leader().unwrap();
    assert!((r.h.shared.tempo(l) * [120.0, 126.0, 124.0][l] - 128.0).abs() < 1e-6);
    // Choosing a deck takes it from the clock as well.
    r.h.send(Command::ClockLeader(true));
    r.run(0.1);
    r.h.send(Command::Leader(2));
    r.run(0.1);
    assert_eq!((r.h.shared.leader(), r.h.shared.clock().leads), (Some(2), false));
}

#[test]
fn a_track_that_starts_alone_under_the_clock_does_not_jump() {
    let mut r = Rig::new(&[(116.0, Meter::new(3, 4), 44100), (120.0, Meter::new(3, 4), 48000)]);
    r.h.send(Command::ClockBpm(118.0));
    r.run(1.234);
    for d in 0..2 {
        r.h.send(Command::Sync(d, SyncMode::Bar));
    }
    r.h.send(Command::Play(0, true));
    let n = r.run(3.3).len() as f64 / SR as f64;
    assert!((r.h.shared.position(0) - 0.5 - n * 118.0 / 116.0).abs() < 1e-3, "{}", r.h.shared.position(0));
    assert_eq!(r.h.shared.clock().beats, 3);
    // The next one starts its bars with the first.
    r.h.send(Command::Play(1, true));
    r.run(1.0);
    let bars = (r.pulse(1) - r.pulse(0)) / 3.0;
    assert!((bars - bars.round()).abs() < 0.005, "{bars} bars");
}
