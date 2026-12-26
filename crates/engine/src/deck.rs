use crate::BLOCK;
use crate::command::SyncMode;
use crate::dsp::cubic;
use core_model::{CompiledGrid, Ratio};
use decode::PcmTrack;
use std::sync::Arc;
use stretch_sys::Stretch;

/// Most input frames one block can need: double speed from a 192 kHz file.
const MAX_FEED: usize = BLOCK * 12;
/// While warming up, the stretcher runs this many times faster than real time.
const WARM_UP: usize = 6;
/// Speeds the time-stretcher handles; outside them the deck behaves like vinyl.
const STRETCH_RANGE: std::ops::RangeInclusive<f64> = 0.4..=2.2;

#[derive(Clone, Copy, Default, Debug)]
pub struct Loop {
    /// Source frames.
    pub start: f64,
    pub end: f64,
    pub active: bool,
    /// False for rolls such as 1/3 beat, which return to the un-looped position on exit.
    pub whole_pulses: bool,
}

pub struct Deck {
    pub track: Option<Arc<PcmTrack>>,
    pub grid: Arc<CompiledGrid>,
    out_rate: f64,
    /// Audible position in source frames.
    pub pos: f64,
    /// Where the track would be without the current loop.
    slip: f64,
    pub playing: bool,
    pub cue: f64,
    cue_held: bool,
    pub lp: Loop,
    /// Speed set by the pitch fader.
    pub user_rate: f64,
    pub sync: SyncMode,
    pub sync_rate: Option<f64>,
    pub ratio: Ratio,
    pub nudge: f64,
    pub touched: bool,
    jog: f64,
    jog_speed: f64,
    /// Small speed correction from the phase lock.
    pub trim: f64,
    /// Phase the DJ dialled in by nudging, in pulses.
    pub offset: f64,
    pub want_align: bool,
    pub keylock: bool,
    pub quantise: bool,
    /// A quantised jump waiting for its beat: (when, where to), in source frames.
    pending: Option<(f64, f64)>,
    /// Speed actually used, in track seconds per second.
    pub rate: f64,
    /// Exact position to return to once the fade after a stop is done.
    stopped_at: Option<f64>,
    env: f32,
    last: [f32; 2],
    residual: [f32; 2],
    smooth_next: bool,

    stretch: Stretch,
    primed: bool,
    /// Stretcher output still to be thrown away before it can take over.
    warming: Option<usize>,
    /// The next block fades from the plain to the stretched signal.
    hand_over: bool,
    /// Next source frame to feed to the stretcher.
    head: f64,
    feed: [Box<[f32]>; 2],
    pre: [Box<[f32]>; 2],
    scratch: [Box<[f32]>; 2],
}

impl Deck {
    pub fn new(out_rate: f64) -> Self {
        // 85 ms blocks: enough for bass, short enough for drums.
        let block = (out_rate * 0.085) as usize;
        let stretch = Stretch::new(block, block / 4);
        let pre = stretch.input_latency() + stretch.output_latency() + block * 2;
        let out = BLOCK * WARM_UP;
        let feed = MAX_FEED * WARM_UP;
        Self {
            track: None,
            grid: Arc::new(CompiledGrid::default()),
            out_rate,
            pos: 0.0,
            slip: 0.0,
            playing: false,
            cue: 0.0,
            cue_held: false,
            lp: Loop::default(),
            user_rate: 1.0,
            sync: SyncMode::Off,
            sync_rate: None,
            ratio: Ratio::ONE,
            nudge: 0.0,
            touched: false,
            jog: 0.0,
            jog_speed: 0.0,
            trim: 0.0,
            offset: 0.0,
            want_align: false,
            keylock: true,
            quantise: true,
            pending: None,
            rate: 0.0,
            stopped_at: None,
            env: 0.0,
            last: [0.0; 2],
            residual: [0.0; 2],
            smooth_next: false,
            stretch,
            primed: false,
            warming: None,
            hand_over: false,
            head: 0.0,
            feed: std::array::from_fn(|_| vec![0.0; feed].into()),
            pre: std::array::from_fn(|_| vec![0.0; pre].into()),
            scratch: std::array::from_fn(|_| vec![0.0; out].into()),
        }
    }

    pub fn load(&mut self, track: Option<Arc<PcmTrack>>, grid: Arc<CompiledGrid>) -> (Option<Arc<PcmTrack>>, Arc<CompiledGrid>) {
        self.playing = false;
        self.cue_held = false;
        self.lp = Loop::default();
        self.pending = None;
        self.offset = 0.0;
        self.sync_rate = None;
        let old = (std::mem::replace(&mut self.track, track), std::mem::replace(&mut self.grid, grid));
        // Cue up on the first downbeat, where a DJ would set it.
        let start = if self.grid.is_empty() { 0.0 } else { self.grid.sections[0].start.max(0.0) };
        self.cue = start * self.sr();
        self.jump(self.cue);
        old
    }

    pub fn sr(&self) -> f64 {
        self.track.as_ref().map_or(self.out_rate, |t| t.sample_rate as f64)
    }

    pub fn seconds(&self) -> f64 {
        self.pos / self.sr()
    }

    pub fn pulse(&self) -> f64 {
        self.grid.pulse_at(self.seconds())
    }

    fn frame_of_pulse(&self, p: f64) -> f64 {
        self.grid.time_of(p) * self.sr()
    }

    fn end(&self) -> f64 {
        self.track.as_ref().map_or(0.0, |t| t.len() as f64)
    }

    /// Moves the playhead at once.
    pub fn jump(&mut self, to: f64) {
        self.pos = to.clamp(-self.sr() * 10.0, self.end().max(1.0));
        self.slip = self.pos;
        self.stopped_at = None;
        self.pending = None;
        if self.lp.active && !(self.lp.start..self.lp.end).contains(&self.pos) {
            self.lp.active = false;
        }
        self.discontinuity();
    }

    /// Sends the stretcher back to the start; the deck plays the plain signal meanwhile.
    fn restart_stretch(&mut self) {
        if self.primed {
            self.smooth_next = true;
        }
        self.primed = false;
        self.warming = None;
        self.hand_over = false;
    }

    /// After a loop changed: what the stretcher has read ahead may no longer be next.
    fn recheck_stretch(&mut self) {
        let wrong = if self.lp.active { self.head > self.lp.end } else { self.head < self.pos };
        if wrong || self.smooth_next {
            self.restart_stretch();
        }
    }

    fn discontinuity(&mut self) {
        self.restart_stretch();
        self.smooth_next = true;
    }

    /// Moves so that the beat keeps running: late presses jump at once and land as far
    /// past the target as they were late; early presses wait for the beat.
    pub fn quantised_jump(&mut self, to: f64) {
        if !self.playing || !self.quantise || self.grid.is_empty() {
            return self.jump(to);
        }
        let p = self.pulse();
        let beat = self.frame_of_pulse(p.round());
        let past = self.pos - beat;
        if past >= 0.0 {
            // Keep the phase in pulses, in case the tempo differs at the target.
            let here = self.grid.bpm_at(self.seconds());
            let there = self.grid.bpm_at(to / self.sr());
            self.jump(to + past * here / there.max(1.0));
        } else {
            self.pending = Some((beat, to));
        }
    }

    pub fn play(&mut self, on: bool) {
        if self.track.is_none() {
            return;
        }
        if on && self.cue_held {
            // Play while the cue button is down keeps the track running.
            self.cue_held = false;
            return;
        }
        if on && !self.playing {
            if let Some(p) = self.stopped_at.take() {
                self.pos = p;
                self.smooth_next = true;
            }
            if self.pos >= self.end() - 1.0 {
                self.jump(self.cue);
            }
            self.want_align = self.sync != SyncMode::Off;
            self.restart_stretch();
        }
        if !on {
            self.pending = None;
        }
        self.playing = on;
    }

    pub fn snap(&self, pos: f64) -> f64 {
        if self.quantise && !self.grid.is_empty() {
            self.frame_of_pulse(self.grid.pulse_at(pos / self.sr()).round()).max(0.0)
        } else {
            pos
        }
    }

    pub fn cue_press(&mut self) {
        if self.track.is_none() {
            return;
        }
        if self.playing && !self.cue_held {
            self.playing = false;
            self.lp.active = false;
            self.jump(self.cue);
        } else if (self.pos - self.cue).abs() < 0.01 * self.sr() {
            self.jump(self.cue);
            self.play(true);
            self.cue_held = true;
        } else {
            self.cue = self.snap(self.pos);
            self.jump(self.cue);
        }
    }

    pub fn cue_release(&mut self) {
        if self.cue_held {
            self.cue_held = false;
            self.playing = false;
            self.jump(self.cue);
        }
    }

    pub fn beat_jump(&mut self, beats: f64) {
        if self.grid.is_empty() {
            return self.jump(self.pos + beats * 0.5 * self.sr());
        }
        let (from, to) = (self.pos, self.frame_of_pulse(self.pulse() + beats));
        self.move_with_loop(from, to);
    }

    pub fn bar_jump(&mut self, bars: i32) {
        if self.grid.is_empty() {
            return self.jump(self.pos + bars as f64 * 2.0 * self.sr());
        }
        let (from, to) = (self.pos, self.frame_of_pulse(self.grid.move_bars(self.pulse(), bars)));
        self.move_with_loop(from, to);
    }

    /// A jump from inside an active loop takes the loop along.
    fn move_with_loop(&mut self, from: f64, to: f64) {
        if self.lp.active {
            self.lp.start += to - from;
            self.lp.end += to - from;
        }
        self.jump(to);
    }

    /// `length` returns the loop's end pulse for a given start pulse.
    fn set_loop(&mut self, step: f64, whole: bool, length: impl Fn(&CompiledGrid, f64) -> f64) {
        if self.track.is_none() || self.grid.is_empty() {
            return;
        }
        if !self.lp.active {
            self.slip = self.pos;
        }
        let p = self.pulse();
        let start = if self.quantise { ((p + 1e-3) / step).floor() * step } else { p };
        let (a, b) = (self.frame_of_pulse(start), self.frame_of_pulse(length(&self.grid, start)));
        self.lp = Loop { start: a, end: b, active: true, whole_pulses: whole };
        self.after_loop_change();
    }

    pub fn loop_beats(&mut self, beats: f64) {
        let whole = (beats - beats.round()).abs() < 1e-6;
        self.set_loop(if whole { 1.0 } else { beats }, whole, |_, p| p + beats);
    }

    pub fn loop_bars(&mut self, bars: u32) {
        self.set_loop(1.0, true, |g, p| g.move_bars(p, bars as i32));
    }

    pub fn loop_in(&mut self) {
        self.lp = Loop { start: self.snap(self.pos), end: 0.0, active: false, whole_pulses: true };
    }

    pub fn loop_out(&mut self) {
        let end = self.snap(self.pos);
        if end > self.lp.start + 0.01 * self.sr() {
            self.lp.end = end;
            self.set_active_loop();
        }
    }

    pub fn loop_set(&mut self, start: f64, end: f64) {
        if end > start + 0.005 * self.sr() {
            self.lp = Loop { start, end, active: false, whole_pulses: true };
            self.set_active_loop();
        }
    }

    fn set_active_loop(&mut self) {
        self.lp.active = true;
        let len = self.grid.pulse_at(self.lp.end / self.sr()) - self.grid.pulse_at(self.lp.start / self.sr());
        self.lp.whole_pulses = self.grid.is_empty() || (len - len.round()).abs() < 0.02;
        self.slip = self.pos;
        self.after_loop_change();
    }

    pub fn loop_toggle(&mut self) {
        if self.lp.active {
            self.loop_exit();
        } else if self.lp.end > self.lp.start {
            if !(self.lp.start..self.lp.end).contains(&self.pos) {
                let start = self.lp.start;
                self.quantised_jump(start);
            }
            self.lp.active = true;
            self.after_loop_change();
        }
    }

    pub fn loop_exit(&mut self) {
        if !self.lp.active {
            return;
        }
        self.lp.active = false;
        if !self.lp.whole_pulses {
            let to = self.slip;
            self.jump(to);
        }
        self.recheck_stretch();
    }

    pub fn loop_scale(&mut self, f: f64) {
        self.resize_loop(|g, a, b| {
            let _ = g;
            a + ((b - a) * f).clamp(1.0 / 64.0, 512.0)
        });
    }

    pub fn loop_add(&mut self, beats: f64) {
        self.resize_loop(|_, a, b| if b + beats - a >= 0.99 { b + beats } else { b });
    }

    pub fn loop_add_bars(&mut self, bars: i32) {
        self.resize_loop(|g, a, b| {
            let e = g.move_bars(b, bars);
            if e > a + 0.5 { e } else { b }
        });
    }

    fn resize_loop(&mut self, f: impl Fn(&CompiledGrid, f64, f64) -> f64) {
        if self.grid.is_empty() || self.lp.end <= self.lp.start {
            return;
        }
        let at = |x: f64| self.grid.pulse_at(x / self.sr());
        let (a, b) = (at(self.lp.start), at(self.lp.end));
        let e = f(&self.grid, a, b);
        self.lp.end = self.frame_of_pulse(e);
        self.lp.whole_pulses = ((e - a) - (e - a).round()).abs() < 1e-3;
        self.after_loop_change();
    }

    /// A shorter loop can leave the playhead outside; fold it back on the beat.
    fn after_loop_change(&mut self) {
        let len = self.lp.end - self.lp.start;
        if self.lp.active && self.pos >= self.lp.end && len > 0.0 {
            self.pos = self.lp.start + (self.pos - self.lp.start) % len;
            self.smooth_next = true;
        }
        self.recheck_stretch();
    }

    pub fn jog(&mut self, seconds: f64) {
        self.jog += seconds * self.sr();
    }

    /// Speed the deck wants before pitch bend, in track seconds per second.
    pub fn base_rate(&self) -> f64 {
        self.sync_rate.unwrap_or(self.user_rate)
    }

    /// True while the DJ is moving the track by hand.
    pub fn bending(&self) -> bool {
        self.touched || self.nudge != 0.0 || self.jog_speed.abs() > 1e-4
    }

    /// True while the beat position is a useful reference for sync.
    pub fn phase_valid(&self) -> bool {
        !self.grid.is_empty() && (!self.lp.active || self.lp.whole_pulses)
    }

    /// Fills `out` with the deck's raw sound and advances the playhead.
    pub fn render(&mut self, mut out: &mut [[f32; 2]]) {
        let Some(track) = self.track.clone() else {
            self.rate = 0.0;
            out.fill([0.0; 2]);
            return;
        };
        let step = self.sr() / self.out_rate;
        let block = out.len() as f64;
        // Jog movement of this block, spread over about 10 ms so it is not stepped.
        let k = (block / (0.010 * self.out_rate)).min(1.0);
        let take = self.jog * k;
        self.jog -= take;
        self.jog_speed = take / (block * step);
        if self.jog.abs() < 0.01 {
            self.jog = 0.0;
        }
        self.rate = if self.touched {
            self.jog_speed
        } else if self.playing {
            // Untouched, the wheel bends the pitch instead of dragging the record.
            (self.base_rate() * (1.0 + self.nudge + self.trim) + self.jog_speed * 0.25).max(0.0)
        } else if self.jog_speed != 0.0 {
            // Stopped: the wheel searches.
            self.jog_speed
        } else {
            0.0
        };
        let audible = self.playing || self.touched || self.jog_speed != 0.0;
        if !audible && self.env < 1e-4 {
            self.env = 0.0;
            if let Some(p) = self.stopped_at.take() {
                self.pos = p;
            }
            self.last = [0.0; 2];
            self.restart_stretch();
            out.fill([0.0; 2]);
            return;
        }
        // While fading out after a stop, keep moving at the old speed.
        let inc = if audible { self.rate * step } else { self.base_rate() * step };
        if !audible && self.stopped_at.is_none() {
            self.stopped_at = Some(self.pos);
        } else if audible {
            self.stopped_at = None;
        }
        while !out.is_empty() {
            // Split the block where a quantised jump is due, so it lands on the sample.
            let mut n = out.len();
            if let Some((when, to)) = self.pending {
                let left = if inc > 1e-9 { (when - self.pos) / inc } else { f64::MAX };
                if left <= 0.0 {
                    let past = self.pos - when;
                    self.jump(to + past);
                } else if left < n as f64 {
                    n = (left.ceil() as usize).clamp(1, n);
                }
            }
            let (now, rest) = out.split_at_mut(n);
            self.piece(&track, now, inc, audible);
            out = rest;
        }
        if self.playing && self.pos >= self.end() && track.is_complete() {
            self.playing = false;
        }
    }

    fn piece(&mut self, track: &PcmTrack, out: &mut [[f32; 2]], inc: f64, audible: bool) {
        let speed = inc * self.out_rate / self.sr();
        let use_stretch = self.keylock
            && !self.touched
            && self.playing
            && STRETCH_RANGE.contains(&speed)
            // At original speed there is nothing to correct.
            && ((speed - 1.0).abs() > 1e-3 || (self.primed && self.sync != SyncMode::Off));
        if !use_stretch {
            self.restart_stretch();
        }
        if use_stretch && self.primed {
            self.stretched(track, out, inc);
        } else {
            if use_stretch {
                self.warm_up(track, out.len(), inc);
            }
            for o in out.iter_mut() {
                *o = self.sample(track, self.pos);
                self.advance(inc);
            }
        }
        let k = 1.0 / (0.003 * self.out_rate as f32);
        let decay = 1.0 - 1.0 / (0.002 * self.out_rate as f32);
        if self.smooth_next && !out.is_empty() {
            self.smooth_next = false;
            for c in 0..2 {
                self.residual[c] = self.last[c] - out[0][c] * self.env;
            }
        }
        let goal = if audible { 1.0 } else { 0.0 };
        for o in out.iter_mut() {
            self.env += (goal - self.env).clamp(-k, k);
            for c in 0..2 {
                o[c] = o[c] * self.env + self.residual[c];
                self.residual[c] *= decay;
            }
        }
        if let Some(l) = out.last() {
            self.last = *l;
        }
    }

    #[inline(always)]
    fn advance(&mut self, inc: f64) {
        self.pos += inc;
        self.slip += inc;
        if self.lp.active && inc > 0.0 && self.pos >= self.lp.end && self.pos - inc < self.lp.end {
            self.pos -= self.lp.end - self.lp.start;
            // The read head runs un-looped; bring it along.
            self.head -= self.lp.end - self.lp.start;
        }
    }

    /// Source position with an active loop folded in, for reading ahead.
    #[inline(always)]
    fn fold(&self, x: f64) -> f64 {
        if self.lp.active && x >= self.lp.end && self.pos < self.lp.end {
            self.lp.start + (x - self.lp.start) % (self.lp.end - self.lp.start)
        } else {
            x
        }
    }

    #[inline(always)]
    fn sample(&self, t: &PcmTrack, x: f64) -> [f32; 2] {
        let i = x.floor();
        let f = (x - i) as f32;
        let i = i as i64;
        if f == 0.0 {
            return t.frame(i);
        }
        cubic(t.frame(i - 1), t.frame(i), t.frame(i + 1), t.frame(i + 2), f)
    }

    /// Gets the stretcher ready to take over a few blocks from now.
    ///
    /// It needs history, and its first output belongs to the time before that. Doing it
    /// all at once would take longer than one audio buffer, so the work is spread out,
    /// aimed at the position the playhead will have reached by then. The stretcher works
    /// at the output rate; a file with another rate is resampled on the way in.
    fn warm_up(&mut self, t: &PcmTrack, frames: usize, inc: f64) {
        let ratio = self.sr() / self.out_rate;
        let speed = inc / ratio;
        let left = match self.warming {
            Some(n) => n,
            None => {
                let (lat_in, lat_out) = (self.stretch.input_latency(), self.stretch.output_latency());
                let takes = lat_out as f64 / WARM_UP as f64;
                self.head = self.pos + takes * inc + lat_in as f64 * ratio;
                self.stretch.reset();
                let n = self.pre[0].len();
                for i in 0..n {
                    let s = self.sample(t, self.fold(self.head + (i as f64 - n as f64) * ratio));
                    (self.pre[0][i], self.pre[1][i]) = (s[0], s[1]);
                }
                self.stretch.seek(&self.pre[0], &self.pre[1], speed);
                lat_out
            }
        };
        let make = (frames * WARM_UP).min(left).min(self.scratch[0].len());
        self.run_stretch(t, make, self.head + make as f64 * inc);
        if left > make {
            self.warming = Some(left - make);
        } else {
            self.warming = None;
            self.primed = true;
            self.hand_over = true;
        }
    }

    /// Feeds the stretcher up to source position `target` and takes `n` frames out.
    fn run_stretch(&mut self, t: &PcmTrack, n: usize, target: f64) {
        let ratio = self.sr() / self.out_rate;
        let feed = (((target - self.head) / ratio).round().max(0.0) as usize).min(self.feed[0].len());
        for i in 0..feed {
            let s = self.sample(t, self.fold(self.head + i as f64 * ratio));
            (self.feed[0][i], self.feed[1][i]) = (s[0], s[1]);
        }
        self.head += feed as f64 * ratio;
        let (l, r) = self.scratch.split_at_mut(1);
        self.stretch.process(&self.feed[0][..feed], &self.feed[1][..feed], &mut l[0][..n], &mut r[0][..n]);
    }

    fn stretched(&mut self, t: &PcmTrack, out: &mut [[f32; 2]], inc: f64) {
        let ratio = self.sr() / self.out_rate;
        let n = out.len();
        let (lat_in, lat_out) = (self.stretch.input_latency() as f64, self.stretch.output_latency() as f64);
        // Working from where the read head belongs at the end of the block, instead of
        // adding up steps, keeps rounding from ever accumulating.
        let target = self.pos + inc * n as f64 + (lat_in + lat_out * inc / ratio) * ratio;
        self.run_stretch(t, n, target);
        for (i, o) in out.iter_mut().enumerate() {
            *o = [self.scratch[0][i], self.scratch[1][i]];
            if self.hand_over {
                let w = (i + 1) as f32 / n as f32;
                let plain = self.sample(t, self.pos);
                *o = std::array::from_fn(|c| plain[c] * (1.0 - w) + o[c] * w);
            }
            self.advance(inc);
        }
        self.hand_over = false;
    }
}
