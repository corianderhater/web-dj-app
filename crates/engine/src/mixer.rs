use crate::clock::Clock;
use crate::command::{Command, EqBand, Side, SyncMode};
use crate::deck::Deck;
use crate::dsp::{Eq, KnobFilter, Limiter, NoDenormals, Smooth};
use crate::fx::{FX_PARAMS, FX_UNITS, Fx, Timing};
use crate::shared::Shared;
use crate::{BLOCK, DECKS};
use core_model::{CompiledGrid, Ratio};
use decode::PcmTrack;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

/// Longest headphone delay, in seconds.
pub const MAX_CUE_DELAY: f32 = 1.0;
/// An empty deck is skipped after this many silent seconds: longer than any echo waits.
const REST: f32 = 7.0;

struct Channel {
    deck: Deck,
    trim: Smooth,
    auto_gain: f32,
    user_trim: f32,
    eq: Eq,
    filter: KnobFilter,
    fx: [Fx; FX_UNITS],
    fader: Smooth,
    side: Side,
    cross: Smooth,
    pfl: Smooth,
    /// Frames since anything was heard from this channel without a track.
    quiet: usize,
}

/// Things that must be freed, which the audio thread may not do itself.
#[allow(dead_code)]
enum Garbage {
    Track(Option<Arc<PcmTrack>>, Arc<CompiledGrid>),
    Grid(Arc<CompiledGrid>),
    Tap(Producer<[f32; 2]>),
}

pub struct Engine {
    sample_rate: f64,
    commands: Consumer<Command>,
    garbage: Producer<Garbage>,
    shared: Arc<Shared>,
    channels: [Channel; DECKS],
    leader: Option<usize>,
    wanted_leader: Option<usize>,
    clock: Clock,
    crossfader: f32,
    cut: bool,
    master: Smooth,
    cue_level: Smooth,
    cue_mix: Smooth,
    limiter: Limiter,
    cue_limiter: Limiter,
    cue_line: Box<[[f32; 2]]>,
    cue_at: usize,
    cue_delay: usize,
    record: Option<Producer<[f32; 2]>>,
}

/// Sends commands to the engine from any normal thread.
pub struct EngineHandle {
    /// Only senders ever contend for this lock; the audio thread reads the other end.
    commands: Mutex<Producer<Command>>,
    garbage: Mutex<Consumer<Garbage>>,
    pub shared: Arc<Shared>,
}

impl EngineHandle {
    /// Returns false if the queue is full, which means audio is not running.
    pub fn send(&self, c: Command) -> bool {
        self.collect();
        self.commands.lock().unwrap_or_else(|e| e.into_inner()).push(c).is_ok()
    }

    /// Frees what the audio thread has let go of.
    pub fn collect(&self) {
        let mut g = self.garbage.lock().unwrap_or_else(|e| e.into_inner());
        while g.pop().is_ok() {}
    }
}

pub fn new_engine(sample_rate: u32) -> (Engine, EngineHandle) {
    let (tx, rx) = RingBuffer::new(4096);
    let (gtx, grx) = RingBuffer::new(1024);
    let shared = Arc::new(Shared::default());
    let mut e = Engine {
        sample_rate: sample_rate as f64,
        commands: rx,
        garbage: gtx,
        shared: shared.clone(),
        channels: std::array::from_fn(|_| Channel::new(sample_rate as f32)),
        leader: None,
        wanted_leader: None,
        clock: Clock::new(),
        crossfader: 0.0,
        cut: false,
        master: Smooth::new(0.8, sample_rate as f32),
        cue_level: Smooth::new(0.8, sample_rate as f32),
        cue_mix: Smooth::new(0.0, sample_rate as f32),
        limiter: Limiter::new(sample_rate as f32),
        cue_limiter: Limiter::new(sample_rate as f32),
        cue_line: vec![[0.0; 2]; (sample_rate as f32 * MAX_CUE_DELAY) as usize + 1].into(),
        cue_at: 0,
        cue_delay: 0,
        record: None,
    };
    for (i, ch) in e.channels.iter_mut().enumerate() {
        ch.side = Side::usual(i);
    }
    e.update_crossfader();
    e.publish();
    (e, EngineHandle { commands: Mutex::new(tx), garbage: Mutex::new(grx), shared })
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            deck: Deck::new(sr as f64),
            trim: Smooth::new(1.0, sr),
            auto_gain: 1.0,
            user_trim: 1.0,
            eq: Eq::new(sr),
            filter: KnobFilter::new(sr),
            fx: std::array::from_fn(|_| Fx::new(sr)),
            fader: Smooth::new(1.0, sr),
            side: Side::Thru,
            cross: Smooth::new(1.0, sr),
            pfl: Smooth::new(0.0, sr),
            quiet: (sr * REST) as usize,
        }
    }
}

impl Engine {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate as u32
    }

    /// Rebuilds everything that depends on the sample rate. Allocates, so it is only
    /// called while no stream is running.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        if sample_rate as f64 == self.sample_rate {
            return;
        }
        self.sample_rate = sample_rate as f64;
        let sr = sample_rate as f32;
        let again = |s: &Smooth| Smooth::new(s.target, sr);
        for ch in &mut self.channels {
            let old = std::mem::replace(ch, Channel::new(sr));
            ch.trim = again(&old.trim);
            (ch.auto_gain, ch.user_trim) = (old.auto_gain, old.user_trim);
            for i in 0..3 {
                ch.eq.gains[i] = again(&old.eq.gains[i]);
            }
            ch.filter.knob = again(&old.filter.knob);
            (ch.fader, ch.cross, ch.pfl) = (again(&old.fader), again(&old.cross), again(&old.pfl));
            ch.side = old.side;
            for (fx, old) in ch.fx.iter_mut().zip(&old.fx) {
                fx.select(old.chosen());
                fx.beats = old.beats;
                fx.params = std::array::from_fn(|i| again(&old.params[i]));
                fx.wet = again(&old.wet);
            }
            let d = old.deck;
            ch.deck.pos = d.pos;
            ch.deck.cue = d.cue;
            ch.deck.lp = d.lp;
            ch.deck.playing = d.playing;
            ch.deck.user_rate = d.user_rate;
            (ch.deck.sync, ch.deck.sync_rate, ch.deck.ratio) = (d.sync, d.sync_rate, d.ratio);
            (ch.deck.keylock, ch.deck.quantise) = (d.keylock, d.quantise);
            (ch.deck.track, ch.deck.grid) = (d.track, d.grid);
        }
        let delay = self.cue_delay as f32 / self.cue_line.len() as f32;
        self.master = again(&self.master);
        self.cue_level = again(&self.cue_level);
        self.cue_mix = again(&self.cue_mix);
        self.limiter = Limiter::new(sr);
        self.cue_limiter = Limiter::new(sr);
        self.cue_line = vec![[0.0; 2]; (sr * MAX_CUE_DELAY) as usize + 1].into();
        self.cue_at = 0;
        self.cue_delay = (delay * self.cue_line.len() as f32) as usize;
    }

    /// Renders the next `master.len()` frames of the main and headphone mixes.
    pub fn render(&mut self, master: &mut [[f32; 2]], cue: &mut [[f32; 2]]) {
        debug_assert_eq!(master.len(), cue.len());
        let _mode = NoDenormals::new();
        while let Ok(c) = self.commands.pop() {
            self.apply(c);
        }
        for (m, c) in master.chunks_mut(BLOCK).zip(cue.chunks_mut(BLOCK)) {
            self.block(m, c);
        }
        self.publish();
    }

    fn block(&mut self, master: &mut [[f32; 2]], cue: &mut [[f32; 2]]) {
        self.pick_leader();
        self.sync();
        master.fill([0.0; 2]);
        cue.fill([0.0; 2]);
        let n = master.len();
        // The leader renders first, so followers were aimed at where it is now.
        for i in 0..DECKS {
            let mut buf = [[0.0f32; 2]; BLOCK];
            let buf = &mut buf[..n];
            let ch = &mut self.channels[i];
            if ch.deck.track.is_none() && ch.quiet as f64 >= self.sample_rate * REST as f64 {
                self.shared.decks[i].gain.set(ch.fader.target * ch.fader.target * ch.cross.target);
                continue;
            }
            let timing = {
                let d = &ch.deck;
                if d.grid.is_empty() {
                    Timing { pulse: 0.0, total: 0.0, bar: 4.0, step: 2.0 / self.sample_rate, playing: d.playing }
                } else {
                    let p = d.pulse();
                    let bpm = d.grid.bpm_at(d.seconds());
                    let speed = if d.playing { d.rate.abs().max(0.05) } else { d.base_rate() };
                    let (at, pulse) = (d.grid.bar_pos(p), p - d.grid.downbeat_before(p));
                    let bar = at.beats as f64;
                    let step = bpm / 60.0 * speed / self.sample_rate;
                    Timing { pulse, total: at.bar as f64 * bar + pulse, bar, step, playing: d.playing }
                }
            };
            ch.deck.render(buf);
            ch.filter.update();
            for x in buf.iter_mut() {
                let g = ch.trim.next();
                *x = ch.filter.run(ch.eq.run([x[0] * g, x[1] * g]));
            }
            for fx in &mut ch.fx {
                fx.run(buf, timing);
            }
            let mut peak = 0.0f32;
            for (k, x) in buf.iter().enumerate() {
                let (f, c, p) = (ch.fader.next(), ch.cross.next(), ch.pfl.next());
                // Squared fader: closer to how loudness is heard.
                let g = f * f * c;
                for s in 0..2 {
                    master[k][s] += x[s] * g;
                    cue[k][s] += x[s] * p;
                }
                peak = peak.max(x[0].abs()).max(x[1].abs());
            }
            ch.quiet = if ch.deck.track.is_none() && peak < 1e-5 { ch.quiet + n } else { 0 };
            self.shared.decks[i].level.raise(peak);
            self.shared.decks[i].gain.set(ch.fader.target * ch.fader.target * ch.cross.target);
        }
        let (mut pl, mut pr) = (0.0f32, 0.0f32);
        for (m, c) in master.iter_mut().zip(cue.iter_mut()) {
            let g = self.master.next();
            *m = self.limiter.run([m[0] * g, m[1] * g]);
            pl = pl.max(m[0].abs());
            pr = pr.max(m[1].abs());
            let (mix, level) = (self.cue_mix.next(), self.cue_level.next());
            let v = self.cue_limiter.run(std::array::from_fn(|s| (c[s] * (1.0 - mix) + m[s] * mix) * level));
            self.cue_line[self.cue_at] = v;
            let len = self.cue_line.len();
            *c = self.cue_line[(self.cue_at + len - self.cue_delay) % len];
            self.cue_at = (self.cue_at + 1) % len;
        }
        self.clock.advance(n as f64 / self.sample_rate);
        self.shared.master_l.raise(pl);
        self.shared.master_r.raise(pr);
        if let Some(tap) = &mut self.record {
            for m in master.iter() {
                if tap.push(*m).is_err() {
                    self.shared.record_dropped.fetch_add(1, Relaxed);
                }
            }
        }
    }

    /// The leader is the deck the DJ chose, or else the one that is playing. A choice
    /// holds until that deck stops: when it plays again, the deck that took over is the
    /// one being heard, and its tempo must not move. The clock leads until it is switched
    /// off or a chosen deck takes over.
    fn pick_leader(&mut self) {
        let usable = |i: usize| {
            let d = &self.channels[i].deck;
            d.playing && !d.grid.is_empty()
        };
        let follows = |i: usize| self.channels[i].deck.sync_rate.is_some();
        // A synced deck that just started first finds its place, then leads. Otherwise
        // the decks that are already heard would have to jump to it.
        let settled = |i: usize| {
            let d = &self.channels[i].deck;
            let reference = self.leader.filter(|&l| l != i && usable(l)).map(|l| &self.channels[l].deck);
            let steady = self.clock.leads || reference.is_some_and(|l| !l.touched && l.phase_valid());
            !(d.want_align && follows(i) && d.phase_valid() && steady)
        };
        let chosen = self.wanted_leader.filter(|&i| usable(i) && settled(i));
        if self.clock.leads && chosen.is_none() {
            return;
        }
        self.clock.leads = false;
        let next = chosen
            .or(self.leader.filter(|&i| usable(i)))
            // A deck that followed goes on at the same tempo, so nothing changes.
            .or((0..DECKS).find(|&i| usable(i) && follows(i)))
            .or((0..DECKS).find(|&i| usable(i)))
            .or(self.wanted_leader)
            .or(self.leader);
        if chosen.is_some() {
            self.wanted_leader = None;
        }
        if next != self.leader {
            if let Some(i) = next {
                // A follower that takes over keeps the tempo it had.
                let d = &mut self.channels[i].deck;
                let (offset, ratio) = (d.offset, d.ratio.value());
                let followed = d.sync_rate.take();
                d.ratio = Ratio::new(1, 1);
                if let Some(r) = followed {
                    d.user_rate = r;
                }
                d.trim = 0.0;
                d.offset = 0.0;
                let aligned = followed.is_some() && !d.want_align;
                for (j, ch) in self.channels.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                    let d = &mut ch.deck;
                    if !aligned {
                        // The new leader runs on its own: line up with it at once.
                        d.want_align = d.sync != SyncMode::Off;
                    } else {
                        // Where the DJ placed the decks by ear is kept, seen from the new leader.
                        let r = if Some(j) == self.leader { 1.0 } else { d.ratio.value() };
                        d.offset -= offset * r / ratio;
                    }
                }
            }
            self.leader = next;
        }
    }

    /// The clock takes over at the tempo and on the beat of the deck that led.
    fn clock_leads(&mut self) {
        self.clock.leads = true;
        self.leader = None;
        self.wanted_leader = None;
    }

    /// Nobody hears the clock. So with no deck in time with it yet, the clock goes to the
    /// first one that starts, instead of making that track jump.
    fn fit_clock(&mut self) {
        let synced = |d: &Deck| d.playing && d.sync != SyncMode::Off && d.phase_valid();
        if self.channels.iter().any(|c| synced(&c.deck) && !c.deck.want_align) {
            return;
        }
        let Some(ch) = self.channels.iter_mut().find(|c| synced(&c.deck)) else { return };
        let d = &mut ch.deck;
        let r = follow_ratio(d.sync, self.clock.bpm, d.grid.bpm_at(d.seconds()));
        let p = d.pulse();
        self.clock.fit(p - d.grid.downbeat_before(p), d.grid.bar_pos(p).beats, r.num as u32, r.den as u32);
        (d.want_align, d.offset, d.trim) = (false, 0.0, 0.0);
    }

    /// Pulse, tempo and last downbeat of the clock or the master deck, and whether it is
    /// steady enough to line up with.
    fn reference(&mut self) -> Option<(f64, f64, f64, bool)> {
        if self.clock.leads {
            self.fit_clock();
            return Some((self.clock.pulse, self.clock.bpm, self.clock.downbeat(), true));
        }
        let l = self.leader?;
        if self.channels[l].deck.playing {
            // The others line up with the leader. Left standing, this would make it jump
            // when it hands over.
            self.channels[l].deck.want_align = false;
        }
        let d = &self.channels[l].deck;
        if d.grid.is_empty() {
            return None;
        }
        let (p, bpm) = (d.pulse(), d.grid.bpm_at(d.seconds()));
        let down = d.grid.downbeat_before(p);
        // A leader being scratched is no tempo reference; followers hold theirs.
        let ok = d.playing && !d.touched && d.phase_valid();
        self.clock.bpm = bpm * d.base_rate();
        if ok {
            self.clock.follow(p, down, d.grid.bar_pos(p).beats);
        }
        Some((p, bpm * d.base_rate() * (1.0 + d.nudge), down, ok))
    }

    fn sync(&mut self) {
        let Some((lead_pulse, lead_bpm, lead_down, lead_ok)) = self.reference() else { return };
        let leader = self.leader;
        for i in (0..DECKS).filter(|&i| Some(i) != leader) {
            let d = &mut self.channels[i].deck;
            if d.sync == SyncMode::Off || d.grid.is_empty() {
                d.sync_rate = None;
                d.trim = 0.0;
                continue;
            }
            let own = d.grid.bpm_at(d.seconds());
            d.ratio = follow_ratio(d.sync, lead_bpm, own);
            let r = d.ratio.value();
            d.sync_rate = Some((lead_bpm * r / own).clamp(0.2, 4.0));
            if !d.playing || !lead_ok || !d.phase_valid() {
                d.trim = 0.0;
                continue;
            }
            let p = d.pulse();
            let den = d.ratio.den as f64;
            // How far the follower is ahead, in its own pulses. With a ratio like 3:2
            // its beats may also line up with every half beat of the leader.
            let error = |p: f64| {
                let x = p - lead_pulse * r;
                x - (x * den).round() / den
            };
            if d.want_align {
                d.want_align = false;
                d.offset = 0.0;
                let to = if d.sync == SyncMode::Bar {
                    // Put a downbeat of ours where the leader's last downbeat was.
                    let since = (lead_pulse - lead_down) * r;
                    let start = p - since;
                    let before = d.grid.downbeat_before(start);
                    let after = d.grid.downbeat_after(start);
                    (if start - before <= after - start { before } else { after }) + since
                } else {
                    p - error(p)
                };
                if (to - p).abs() > 1e-4 {
                    let frame = d.grid.time_of(to) * d.sr();
                    if d.lp.active {
                        let shift = frame - d.pos;
                        d.lp.start += shift;
                        d.lp.end += shift;
                    }
                    d.jump(frame);
                }
                d.trim = 0.0;
                continue;
            }
            if d.bending() {
                // The DJ is placing the track by ear; hold whatever they choose.
                d.offset = error(p);
                d.trim = 0.0;
                continue;
            }
            let mut e = error(p) - d.offset;
            e -= (e * den).round() / den;
            // Close the gap within about a third of a second, by at most 2 %.
            d.trim = (-e * 60.0 / own / 0.3).clamp(-0.02, 0.02);
        }
    }

    fn update_crossfader(&mut self) {
        let x = self.crossfader.clamp(-1.0, 1.0);
        let (a, b) = if self.cut {
            (((1.0 - x) * 12.0).min(1.0), ((1.0 + x) * 12.0).min(1.0))
        } else {
            // Both sides at full level in the middle, constant power towards the ends.
            let side = |v: f32| (v.min(1.0) * std::f32::consts::FRAC_PI_2).sin();
            (side(1.0 - x), side(1.0 + x))
        };
        for ch in &mut self.channels {
            ch.cross.target = match ch.side {
                Side::A => a,
                Side::Thru => 1.0,
                Side::B => b,
            };
        }
    }

    fn discard(&mut self, g: Garbage) {
        if let Err(rtrb::PushError::Full(g)) = self.garbage.push(g) {
            // Leaking is better than freeing memory on the audio thread.
            std::mem::forget(g);
        }
    }

    fn apply(&mut self, c: Command) {
        use Command::*;
        let decks = |i: usize| i.min(DECKS - 1);
        macro_rules! deck {
            ($i:expr) => {
                self.channels[decks($i)].deck
            };
        }
        macro_rules! fx {
            ($i:expr, $u:expr) => {
                self.channels[decks($i)].fx[$u.min(FX_UNITS - 1)]
            };
        }
        match c {
            Load { deck, track, grid, auto_gain } => {
                let ch = &mut self.channels[decks(deck)];
                let (t, g) = ch.deck.load(Some(track), grid);
                ch.auto_gain = auto_gain;
                ch.fx.iter_mut().for_each(|fx| fx.forget_roll());
                ch.trim.target = ch.user_trim * auto_gain;
                self.discard(Garbage::Track(t, g));
            }
            Unload(i) => {
                let grid = deck!(i).grid.clone();
                let (t, g) = deck!(i).load(None, grid);
                // An empty deck neither leads nor waits to.
                self.leader = self.leader.filter(|&l| l != decks(i));
                self.wanted_leader = self.wanted_leader.filter(|&l| l != decks(i));
                self.discard(Garbage::Track(t, g));
            }
            SetGrid(i, g) => {
                let old = std::mem::replace(&mut deck!(i).grid, g);
                self.discard(Garbage::Grid(old));
            }
            Play(i, on) => deck!(i).play(on),
            TogglePlay(i) => {
                let on = !deck!(i).playing;
                deck!(i).play(on)
            }
            CuePress(i) => deck!(i).cue_press(),
            CueRelease(i) => deck!(i).cue_release(),
            SetCue(i, t) => {
                let sr = deck!(i).sr();
                deck!(i).cue = t * sr
            }
            Jump(i, t) => {
                let sr = deck!(i).sr();
                deck!(i).quantised_jump(t * sr)
            }
            Seek(i, t) => {
                let d = &mut deck!(i);
                d.jump(t * d.sr());
                d.want_align = d.sync != SyncMode::Off;
            }
            BeatJump(i, b) => deck!(i).beat_jump(b),
            BarJump(i, b) => deck!(i).bar_jump(b),
            LoopBeats(i, b) => {
                if b > 0.0 {
                    deck!(i).loop_beats(b)
                }
            }
            LoopBars(i, b) => {
                if b > 0 {
                    deck!(i).loop_bars(b)
                }
            }
            LoopIn(i) => deck!(i).loop_in(),
            LoopOut(i) => deck!(i).loop_out(),
            LoopSet { deck, start, end } => {
                let sr = deck!(deck).sr();
                deck!(deck).loop_set(start * sr, end * sr)
            }
            LoopToggle(i) => deck!(i).loop_toggle(),
            LoopExit(i) => deck!(i).loop_exit(),
            LoopScale(i, f) => deck!(i).loop_scale(f),
            LoopAddBeats(i, b) => deck!(i).loop_add(b),
            LoopAddBars(i, b) => deck!(i).loop_add_bars(b),
            Rate(i, r) => deck!(i).user_rate = r.clamp(0.1, 4.0),
            Nudge(i, n) => deck!(i).nudge = n.clamp(-0.5, 0.5),
            Jog(i, s) => deck!(i).jog(s),
            JogTouch(i, on) => deck!(i).touched = on,
            Keylock(i, on) => deck!(i).keylock = on,
            Quantise(i, on) => deck!(i).quantise = on,
            Sync(i, mode) => {
                let leads = self.leader == Some(decks(i));
                let d = &mut deck!(i);
                if mode == SyncMode::Off
                    && let Some(r) = d.sync_rate.take()
                {
                    // Leaving sync keeps the tempo instead of snapping to the fader.
                    d.user_rate = r;
                }
                d.sync = mode;
                d.offset = 0.0;
                d.want_align = mode != SyncMode::Off && !leads;
            }
            Leader(i) => {
                let i = decks(i);
                let waits = self.wanted_leader == Some(i) && self.leader != Some(i);
                self.wanted_leader = (!waits).then_some(i);
            }
            ClockLeader(true) => self.clock_leads(),
            ClockLeader(false) => self.clock.leads = false,
            ClockBpm(bpm) => {
                self.clock_leads();
                self.clock.bpm = bpm.clamp(20.0, 600.0);
            }
            AutoGain(i, g) => {
                let ch = &mut self.channels[decks(i)];
                ch.auto_gain = g.clamp(0.0, 4.0);
                ch.trim.target = ch.user_trim * ch.auto_gain;
            }
            Trim(i, g) => {
                let ch = &mut self.channels[decks(i)];
                ch.user_trim = g.clamp(0.0, 4.0);
                ch.trim.target = ch.user_trim * ch.auto_gain;
            }
            Eq(i, band, g) => {
                let b = match band {
                    EqBand::Low => 0,
                    EqBand::Mid => 1,
                    EqBand::High => 2,
                };
                self.channels[decks(i)].eq.gains[b].target = g.clamp(0.0, 4.0);
            }
            Filter(i, k) => self.channels[decks(i)].filter.knob.target = k.clamp(-1.0, 1.0),
            Fader(i, f) => self.channels[decks(i)].fader.target = f.clamp(0.0, 1.0),
            Pfl(i, on) => self.channels[decks(i)].pfl.target = if on { 1.0 } else { 0.0 },
            Fx(i, u, kind) => fx!(i, u).select(kind),
            FxBeats(i, u, b) => fx!(i, u).beats = b.clamp(1.0 / 32.0, 256.0),
            FxWet(i, u, w) => fx!(i, u).wet.target = w.clamp(0.0, 1.0),
            FxParam(i, u, k, p) => fx!(i, u).params[k.min(FX_PARAMS - 1)].target = p.clamp(0.0, 1.0),
            Side(i, side) => {
                self.channels[decks(i)].side = side;
                self.update_crossfader();
            }
            Crossfader(x) => {
                self.crossfader = x;
                self.update_crossfader();
            }
            CrossfaderCut(on) => {
                self.cut = on;
                self.update_crossfader();
            }
            Master(g) => self.master.target = g.clamp(0.0, 2.0),
            CueLevel(g) => self.cue_level.target = g.clamp(0.0, 2.0),
            CueMix(m) => self.cue_mix.target = m.clamp(0.0, 1.0),
            CueDelay(s) => {
                self.cue_delay = ((s.clamp(0.0, MAX_CUE_DELAY) as f64 * self.sample_rate) as usize).min(self.cue_line.len() - 1)
            }
            Record(tap) => {
                if let Some(old) = std::mem::replace(&mut self.record, tap) {
                    self.discard(Garbage::Tap(old));
                }
            }
        }
    }

    fn publish(&self) {
        for (ch, s) in self.channels.iter().zip(&self.shared.decks) {
            let d = &ch.deck;
            let sr = d.sr();
            s.position.set(d.pos / sr);
            s.rate.set(if d.playing || d.touched { d.rate } else { 0.0 });
            s.tempo.set(d.base_rate());
            s.pulse.set(d.pulse());
            s.cue.set(d.cue / sr);
            s.playing.store(d.playing, Relaxed);
            s.loop_start.set(d.lp.start / sr);
            s.loop_end.set(d.lp.end / sr);
            s.loop_active.store(d.lp.active, Relaxed);
            s.ratio.store((d.ratio.num as u32) << 16 | d.ratio.den as u32, Relaxed);
        }
        self.shared.clock_bpm.set(self.clock.bpm);
        self.shared.clock_beat.set(self.clock.beat());
        self.shared.clock_beats.store(self.clock.beats, Relaxed);
        self.shared.clock_leads.store(self.clock.leads, Relaxed);
        let number = |d: Option<usize>| d.map_or(0, |i| i as u32 + 1);
        self.shared.leader.store(number(self.leader), Relaxed);
        self.shared.next_leader.store(number(self.wanted_leader.filter(|_| self.wanted_leader != self.leader)), Relaxed);
    }
}

fn follow_ratio(sync: SyncMode, lead: f64, own: f64) -> Ratio {
    match sync {
        SyncMode::Ratio { ratio } => ratio,
        _ => octave_ratio(lead, own),
    }
}

/// Beat and bar sync normally lock pulses one to one. When that would play a track at
/// half or double speed, because one grid counts eighths and the other quarters, they
/// lock two to one instead.
fn octave_ratio(lead: f64, own: f64) -> Ratio {
    let k = (own / lead).log2().round().clamp(-2.0, 2.0) as i32;
    if k >= 0 { Ratio::new(1 << k, 1) } else { Ratio::new(1, 1 << -k) }
}
