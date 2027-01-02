//! Named actions such as `deck1.loop.beats.7`. Buttons in the UI, keys and MIDI controls
//! all use the same names, so everything on screen can be mapped.

use crate::{Event, Length, Session, State};
use core_model::{Cue, CueKind, HOT_CUE_COLORS, Ratio};
use engine::{Command, DECKS, EqBand, FX_UNITS, FxKind, Side, SyncMode};
use midi::Input;
use std::time::Duration;

/// "7", "0.5" or "1/3".
fn number(s: &str) -> Option<f64> {
    let v = match s.split_once('/') {
        Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok()?,
        None => s.parse().ok()?,
    };
    v.is_finite().then_some(v)
}

fn split(action: &str) -> Option<(usize, &str)> {
    let rest = action.strip_prefix("deck")?;
    let (d, tail) = rest.split_once('.')?;
    let d: usize = d.parse().ok()?;
    (1..=DECKS).contains(&d).then(|| (d - 1, tail))
}

/// The effect unit and the rest of the name: `fx.wet` is the first unit, `fx2.wet` the second.
fn unit(tail: &str) -> Option<(usize, &str)> {
    let (n, rest) = tail.strip_prefix("fx")?.split_once('.')?;
    let u = if n.is_empty() { 1 } else { n.parse().ok()? };
    (1..=FX_UNITS).contains(&u).then(|| (u - 1, rest))
}

/// Number of an effect knob. The first one had its name before there were others.
fn fx_knob(name: &str) -> Option<usize> {
    ["param", "tone", "mod"].iter().position(|k| *k == name)
}

/// Knob to gain: silent at 0, unchanged in the middle, +6 dB at the top.
fn eq_gain(v: f32) -> f32 {
    if v <= 0.5 { (2.0 * v).powi(2) } else { 10f32.powf((v - 0.5) * 2.0 * 6.0 / 20.0) }
}

fn trim_gain(v: f32) -> f32 {
    10f32.powf((v - 0.5) * 24.0 / 20.0)
}

fn level(v: f32) -> f32 {
    v * v * 1.25
}

impl Session {
    /// Runs an action. Unknown names are ignored, so an old mapping file keeps working.
    pub fn act(&self, action: &str, input: Input) {
        match split(action) {
            Some((d, tail)) => self.deck_action(d, tail, input),
            None => self.global_action(action, input),
        }
    }

    fn global_action(&self, action: &str, input: Input) {
        match (action, input) {
            ("record.toggle", Input::Press) => {
                let running = self.state().recording.is_some();
                let s = self.clone();
                // Stopping waits for the disk; a MIDI callback must not.
                std::thread::spawn(move || {
                    if running {
                        s.finish_recording();
                    } else if let Err(e) = s.start_recording(None) {
                        s.error(format!("{e:#}"));
                    }
                });
            }
            ("record.pause", Input::Press) => self.toggle_record_pause(),
            ("clock.leader", Input::Press) => self.send(Command::ClockLeader(!self.shared().clock().leads)),
            (a, Input::Press) if a.starts_with("clock.bpm.") => {
                if let Some(bpm) = number(&a["clock.bpm.".len()..]).filter(|b| (20.0..=600.0).contains(b)) {
                    self.send(Command::ClockBpm(bpm));
                }
            }
            ("library.scroll", Input::Relative(n)) => self.emit(Event::Browse { steps: n.round() as i32 }),
            ("library.down", Input::Press) => self.emit(Event::Browse { steps: 1 }),
            ("library.up", Input::Press) => self.emit(Event::Browse { steps: -1 }),
            _ => {
                let mut st = self.state();
                let m = &mut st.mixer;
                let slot = match action {
                    "mixer.crossfader" => &mut m.crossfader,
                    "mixer.master" => &mut m.master,
                    "mixer.cuemix" => &mut m.cue_mix,
                    "mixer.cuelevel" => &mut m.cue_level,
                    _ => return,
                };
                let Some(v) = moved(*slot, input) else { return };
                *slot = v;
                let mixer = m.clone();
                drop(st);
                self.send(match action {
                    "mixer.crossfader" => Command::Crossfader(v * 2.0 - 1.0),
                    "mixer.master" => Command::Master(level(v)),
                    "mixer.cuemix" => Command::CueMix(v),
                    _ => Command::CueLevel(level(v)),
                });
                self.emit(Event::Mixer { mixer });
            }
        }
    }

    fn deck_action(&self, d: usize, tail: &str, input: Input) {
        use Command as C;
        let press = input == Input::Press;
        // Things that only the engine knows about.
        let direct = match (tail, input) {
            ("play", Input::Press) => Some(C::TogglePlay(d)),
            ("cue", Input::Press) => Some(C::CuePress(d)),
            ("cue", Input::Release) => Some(C::CueRelease(d)),
            ("leader", Input::Press) => Some(C::Leader(d)),
            ("loop.in", Input::Press) => Some(C::LoopIn(d)),
            ("loop.out", Input::Press) => Some(C::LoopOut(d)),
            ("loop.toggle", Input::Press) => Some(C::LoopToggle(d)),
            ("loop.exit", Input::Press) => Some(C::LoopExit(d)),
            ("loop.halve", Input::Press) => Some(C::LoopScale(d, 0.5)),
            ("loop.double", Input::Press) => Some(C::LoopScale(d, 2.0)),
            ("loop.longer.beat", Input::Press) => Some(C::LoopAddBeats(d, 1.0)),
            ("loop.shorter.beat", Input::Press) => Some(C::LoopAddBeats(d, -1.0)),
            ("loop.longer.bar", Input::Press) => Some(C::LoopAddBars(d, 1)),
            ("loop.shorter.bar", Input::Press) => Some(C::LoopAddBars(d, -1)),
            ("nudge.up", Input::Press) => Some(C::Nudge(d, 0.03)),
            ("nudge.down", Input::Press) => Some(C::Nudge(d, -0.03)),
            ("nudge.up" | "nudge.down", Input::Release) => Some(C::Nudge(d, 0.0)),
            // One step of a typical jog wheel.
            ("jog", Input::Relative(n)) => Some(C::Jog(d, n as f64 * 0.004)),
            ("jog.touch", Input::Press) => Some(C::JogTouch(d, true)),
            ("jog.touch", Input::Release) => Some(C::JogTouch(d, false)),
            _ => None,
        };
        if let Some(c) = direct {
            // An empty deck has nothing to play.
            if self.state().decks[d].track.is_some() || tail == "leader" {
                self.send(c);
            }
            return;
        }
        if let Some(x) = tail.strip_prefix("loop.beats.") {
            if let (true, Some(n)) = (press, number(x)) {
                self.loop_button(d, Length::Beats(n));
            }
        } else if let Some(x) = tail.strip_prefix("loop.bars.") {
            if let (true, Some(n)) = (press, number(x)) {
                self.loop_button(d, Length::Bars(n as u32));
            }
        } else if let Some(x) = tail.strip_prefix("jump.beats.") {
            if let (true, Some(n)) = (press, number(x)) {
                self.send(C::BeatJump(d, n));
            }
        } else if let Some(x) = tail.strip_prefix("jump.bars.") {
            if let (true, Some(n)) = (press, number(x)) {
                self.send(C::BarJump(d, n as i32));
            }
        } else if let Some(x) = tail.strip_prefix("hotcue.") {
            let (n, clear) = x.strip_suffix(".clear").map_or((x, false), |n| (n, true));
            if let (true, Some(n @ 1..=8)) = (press, n.parse::<u8>().ok()) {
                self.hot_cue(d, n - 1, clear);
            }
        } else {
            self.control(d, tail, input);
        }
    }

    /// Pressing the button of the running loop again leaves the loop.
    fn loop_button(&self, d: usize, len: Length) {
        let (start, end, active) = self.shared().loop_range(d);
        let st = self.state();
        let Some(t) = &st.decks[d].track else { return };
        let grid = t.analysis.grid.compile();
        let same = active && !grid.is_empty() && {
            let (a, b) = (grid.pulse_at(start), grid.pulse_at(end));
            let want = match len {
                Length::Beats(n) => n,
                Length::Bars(n) => grid.move_bars(a, n as i32) - a,
            };
            (b - a - want).abs() < 0.02
        };
        drop(st);
        self.send(match len {
            _ if same => Command::LoopExit(d),
            Length::Beats(n) => Command::LoopBeats(d, n),
            Length::Bars(n) => Command::LoopBars(d, n),
        });
    }

    /// Everything that has a position on screen.
    fn control(&self, d: usize, tail: &str, input: Input) {
        use Command as C;
        let press = input == Input::Press;
        if tail == "load" {
            if press {
                let id = self.state().selected;
                if let Some(id) = id {
                    self.load(d, id);
                }
            }
            return;
        }
        if tail == "eject" {
            if press {
                self.eject(d);
            }
            return;
        }
        if tail == "close" {
            if press {
                self.close_deck(d);
            }
            return;
        }
        if tail == "grid.downbeat" {
            if press {
                self.report(self.edit_grid(d, crate::GridEdit::Downbeat));
            }
            return;
        }
        if let Some((u, name)) = unit(tail) {
            return self.fx_action(d, u, name, input);
        }
        if let Some(side) = tail.strip_prefix("side") {
            if press {
                self.set_side(d, side);
            }
            return;
        }
        let mut st = self.state();
        let c = &mut st.decks[d].controls;
        let knob = match tail {
            "trim" => Some(&mut c.trim),
            "eq.low" => Some(&mut c.low),
            "eq.mid" => Some(&mut c.mid),
            "eq.high" => Some(&mut c.high),
            "filter" => Some(&mut c.filter),
            "fader" => Some(&mut c.fader),
            "pitch" => Some(&mut c.pitch),
            _ => None,
        };
        let command = if let Some(slot) = knob {
            let Some(v) = moved(*slot, input) else { return };
            *slot = v;
            match tail {
                "trim" => C::Trim(d, trim_gain(v)),
                "eq.low" => C::Eq(d, EqBand::Low, eq_gain(v)),
                "eq.mid" => C::Eq(d, EqBand::Mid, eq_gain(v)),
                "eq.high" => C::Eq(d, EqBand::High, eq_gain(v)),
                "filter" => C::Filter(d, detent(v * 2.0 - 1.0)),
                "fader" => C::Fader(d, v),
                _ => {
                    c.rate = 1.0 + detent(v * 2.0 - 1.0) as f64 * c.pitch_range;
                    C::Rate(d, c.rate)
                }
            }
        } else if !press {
            return;
        } else {
            match tail {
                "pfl" => {
                    c.pfl = !c.pfl;
                    C::Pfl(d, c.pfl)
                }
                "keylock" => {
                    c.keylock = !c.keylock;
                    C::Keylock(d, c.keylock)
                }
                "quantise" => {
                    c.quantise = !c.quantise;
                    C::Quantise(d, c.quantise)
                }
                "pitch.reset" => {
                    (c.pitch, c.rate) = (0.5, 1.0);
                    C::Rate(d, 1.0)
                }
                "sync" => {
                    // Bars as well as beats, so tracks in 3/4 and 4/4 meet on beat 1.
                    let mode = if c.sync == SyncMode::Off { SyncMode::Bar } else { SyncMode::Off };
                    drop(st);
                    return self.set_sync(d, mode);
                }
                _ => {
                    if let Some(m) = tail.strip_prefix("sync.") {
                        let mode = match m {
                            "off" => SyncMode::Off,
                            "beat" => SyncMode::Beat,
                            "bar" => SyncMode::Bar,
                            r => {
                                let Some((a, b)) = r.split_once(':') else { return };
                                let (Ok(a), Ok(b)) = (a.parse(), b.parse()) else { return };
                                SyncMode::Ratio { ratio: Ratio::new(a, b) }
                            }
                        };
                        drop(st);
                        return self.set_sync(d, mode);
                    }
                    return;
                }
            }
        };
        drop(st);
        self.send(command);
        self.emit_deck(d);
    }

    fn fx_action(&self, d: usize, u: usize, name: &str, input: Input) {
        use Command as C;
        let mut st = self.state();
        let slot = &mut st.decks[d];
        let fx = &mut slot.controls.fx[u];
        if name == "wet" {
            let Some(v) = moved(fx.wet, input) else { return };
            fx.wet = v;
            self.send(C::FxWet(d, u, fx.heard()));
        } else if let Some(k) = fx_knob(name) {
            let Some(v) = moved(fx.params[k], input) else { return };
            fx.params[k] = v;
            self.send(C::FxParam(d, u, k, v));
        } else if input != Input::Press {
            return;
        } else if name == "on" {
            fx.on = !fx.on;
            self.send(C::FxWet(d, u, fx.heard()));
        } else if let Some(k) = name.strip_prefix("kind.") {
            let Some(kind) = FxKind::ALL.into_iter().find(|f| *f != FxKind::None && f.name() == k) else { return };
            fx.choose(kind);
            self.send_fx(d, u, fx);
        } else if let Some(n) = name.strip_prefix("beats.").and_then(number).filter(|n| *n > 0.0) {
            fx.length = Length::Beats(n);
            self.send(C::FxBeats(d, u, n));
        } else if let Some(n) = name.strip_prefix("bars.").and_then(|n| n.parse().ok()).filter(|n| *n > 0) {
            // The tick turns bars into beats for the meter that is playing.
            fx.length = Length::Bars(n);
            slot.fx_sent[u] = 0.0;
        } else {
            return;
        }
        drop(st);
        self.emit_deck(d);
    }

    fn send_fx(&self, d: usize, u: usize, fx: &crate::FxUnit) {
        self.send(Command::Fx(d, u, fx.kind));
        for (k, v) in fx.params.into_iter().enumerate() {
            self.send(Command::FxParam(d, u, k, v));
        }
        self.send(Command::FxWet(d, u, fx.heard()));
    }

    /// `.a`, `.thru` or `.b`; without a name the next one, for controllers with one button.
    fn set_side(&self, d: usize, name: &str) {
        let mut st = self.state();
        let side = match (name, st.mixer.sides[d]) {
            (".a", _) | ("", Side::B) => Side::A,
            (".thru", _) | ("", Side::A) => Side::Thru,
            (".b", _) | ("", Side::Thru) => Side::B,
            _ => return,
        };
        st.mixer.sides[d] = side;
        let mixer = st.mixer.clone();
        drop(st);
        self.send(Command::Side(d, side));
        self.emit(Event::Mixer { mixer });
    }

    fn set_sync(&self, d: usize, mode: SyncMode) {
        self.send(Command::Sync(d, mode));
        let mut st = self.state();
        let c = &mut st.decks[d].controls;
        let was = std::mem::replace(&mut c.sync, mode);
        if mode == SyncMode::Off && was != SyncMode::Off {
            // Keep the synced tempo and show it on the pitch fader.
            let r = self.shared().rate(d);
            if r > 0.1 {
                c.show_rate(r);
            }
            self.send(Command::Rate(d, c.rate));
        }
        drop(st);
        self.emit_deck(d);
    }

    fn hot_cue(&self, d: usize, n: u8, clear: bool) {
        let now = self.shared().position(d);
        let playing = self.shared().playing(d);
        let (loop_start, loop_end, looping) = self.shared().loop_range(d);
        let mut st = self.state();
        let c = st.decks[d].controls.clone();
        let Some(t) = st.decks[d].track.as_mut() else { return };
        let at = t.cues.iter().position(|c| c.kind == CueKind::Hot(n));
        match (at, clear) {
            (Some(i), true) => {
                t.cues.remove(i);
            }
            (None, true) => return,
            (Some(i), false) => {
                let (time, end) = (t.cues[i].time, t.cues[i].loop_end);
                drop(st);
                self.send(match end {
                    Some(end) => Command::LoopSet { deck: d, start: time, end },
                    None => Command::Jump(d, time),
                });
                if end.is_some() {
                    self.send(Command::Jump(d, time));
                }
                if !playing {
                    self.send(Command::Play(d, true));
                }
                return;
            }
            (None, false) => {
                let grid = t.analysis.grid.compile();
                let mut time = if looping { loop_start } else { now };
                if c.quantise && !looping && !grid.is_empty() {
                    time = grid.time_of(grid.pulse_at(time).round()).max(0.0);
                }
                t.cues.push(Cue {
                    kind: CueKind::Hot(n),
                    time,
                    loop_end: looping.then_some(loop_end),
                    label: String::new(),
                    color: HOT_CUE_COLORS[n as usize % 8],
                });
            }
        }
        drop(st);
        self.save_cues(d);
        self.emit_deck(d);
    }

    /// Position of a fader or knob, for soft takeover.
    pub fn value(&self, action: &str) -> Option<f32> {
        let st = self.state();
        let Some((d, tail)) = split(action) else {
            return match action {
                "mixer.crossfader" => Some(st.mixer.crossfader),
                "mixer.master" => Some(st.mixer.master),
                "mixer.cuemix" => Some(st.mixer.cue_mix),
                "mixer.cuelevel" => Some(st.mixer.cue_level),
                _ => None,
            };
        };
        let c = &st.decks[d].controls;
        if let Some((u, name)) = unit(tail) {
            let fx = &c.fx[u];
            return if name == "wet" { Some(fx.wet) } else { fx_knob(name).map(|k| fx.params[k]) };
        }
        Some(match tail {
            "trim" => c.trim,
            "eq.low" => c.low,
            "eq.mid" => c.mid,
            "eq.high" => c.high,
            "filter" => c.filter,
            "fader" => c.fader,
            "pitch" => c.pitch,
            _ => return None,
        })
    }

    /// Whether the light of a button is on.
    pub(crate) fn lit(&self, action: &str) -> Option<bool> {
        let st = self.state();
        let sh = self.shared();
        let Some((d, tail)) = split(action) else {
            return match action {
                "record.toggle" => Some(st.recording.is_some()),
                "clock.leader" => Some(sh.clock().leads),
                "record.pause" => Some(st.recording.as_ref().is_some_and(|r| r.view().paused)),
                _ => None,
            };
        };
        let c = &st.decks[d].controls;
        if let Some((u, name)) = unit(tail) {
            return (name == "on").then(|| c.fx[u].on);
        }
        Some(match tail {
            "side.a" => st.mixer.sides[d] == Side::A,
            "side.thru" => st.mixer.sides[d] == Side::Thru,
            "side.b" => st.mixer.sides[d] == Side::B,
            "play" => sh.playing(d),
            "cue" => !sh.playing(d) && st.decks[d].track.is_some(),
            "pfl" => c.pfl,
            "keylock" => c.keylock,
            "quantise" => c.quantise,
            "sync" => c.sync != SyncMode::Off,
            "leader" => sh.leader() == Some(d),
            "loop.toggle" | "loop.in" | "loop.out" => sh.loop_range(d).2,
            _ => {
                let n: u8 = tail.strip_prefix("hotcue.")?.parse().ok()?;
                let t = st.decks[d].track.as_ref();
                t.is_some_and(|t| t.cues.iter().any(|c| c.kind == CueKind::Hot(n.wrapping_sub(1))))
            }
        })
    }

    /// Clicks in the waveform. Not mappable, because it needs a time.
    pub fn seek(&self, d: usize, seconds: f64) {
        if d < DECKS && self.state().decks[d].track.is_some() {
            self.send(Command::Seek(d, seconds.max(0.0)));
        }
    }

    pub fn rename_cue(&self, d: usize, n: u8, label: &str) {
        if let Some(t) = self.state().decks[d.min(DECKS - 1)].track.as_mut()
            && let Some(c) = t.cues.iter_mut().find(|c| c.kind == CueKind::Hot(n))
        {
            c.label = label.trim().to_string();
        }
        self.save_cues(d.min(DECKS - 1));
        self.emit_deck(d.min(DECKS - 1));
    }

    pub(crate) fn report(&self, r: anyhow::Result<()>) {
        if let Err(e) = r {
            self.error(format!("{e:#}"));
        }
    }

    /// Tells a new engine about every control.
    pub(crate) fn send_controls(&self) {
        let st = self.state();
        self.send(Command::Crossfader(st.mixer.crossfader * 2.0 - 1.0));
        self.send(Command::Master(level(st.mixer.master)));
        self.send(Command::CueMix(st.mixer.cue_mix));
        self.send(Command::CueLevel(level(st.mixer.cue_level)));
        self.send(Command::CrossfaderCut(st.settings.crossfader_cut));
        self.send(Command::CueDelay(st.settings.main_delay_ms / 1000.0));
        for d in 0..DECKS {
            self.send_deck(&st, d);
        }
    }

    fn send_deck(&self, st: &State, d: usize) {
        let c = &st.decks[d].controls;
        self.send(Command::Trim(d, trim_gain(c.trim)));
        self.send(Command::Eq(d, EqBand::Low, eq_gain(c.low)));
        self.send(Command::Eq(d, EqBand::Mid, eq_gain(c.mid)));
        self.send(Command::Eq(d, EqBand::High, eq_gain(c.high)));
        self.send(Command::Filter(d, detent(c.filter * 2.0 - 1.0)));
        self.send(Command::Fader(d, c.fader));
        self.send(Command::Pfl(d, c.pfl));
        self.send(Command::Sync(d, c.sync));
        self.send(Command::Rate(d, c.rate));
        self.send(Command::Keylock(d, c.keylock));
        self.send(Command::Quantise(d, c.quantise));
        self.send(Command::Side(d, st.mixer.sides[d]));
        for (u, fx) in c.fx.iter().enumerate() {
            self.send_fx(d, u, fx);
        }
    }

    /// Puts a deck away: it lets go of its track, and is as new when it is needed again.
    fn close_deck(&self, d: usize) {
        if !self.eject(d) {
            return;
        }
        let mut st = self.state();
        let pitch_range = st.settings.pitch_range;
        st.decks[d].controls = crate::Controls { pitch_range, ..Default::default() };
        st.decks[d].fx_sent = Default::default();
        st.mixer.sides[d] = Side::usual(d);
        let mixer = st.mixer.clone();
        self.send_deck(&st, d);
        drop(st);
        self.emit_deck(d);
        self.emit(Event::Mixer { mixer });
    }

    pub(crate) fn wait(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

fn moved(old: f32, input: Input) -> Option<f32> {
    let v = match input {
        Input::Absolute(v) if v.is_finite() => v,
        Input::Relative(n) => old + n / 128.0,
        _ => return None,
    };
    Some(v.clamp(0.0, 1.0))
}

/// A small dead zone, because hardware rarely stops exactly in the middle.
fn detent(v: f32) -> f32 {
    if v.abs() < 0.012 { 0.0 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_curves() {
        assert_eq!(split("deck2.loop.beats.1/3"), Some((1, "loop.beats.1/3")));
        assert_eq!(split("deck4.play"), Some((3, "play")));
        assert_eq!(split("deck17.play"), None);
        assert_eq!((unit("fx.wet"), unit("fx2.kind.echo")), (Some((0, "wet")), Some((1, "kind.echo"))));
        assert_eq!((unit("fx3.wet"), unit("filter")), (None, None));
        assert_eq!(split("mixer.master"), None);
        assert_eq!(number("1/4"), Some(0.25));
        assert_eq!(number("1/0"), None);
        assert!((eq_gain(0.5) - 1.0).abs() < 1e-6 && eq_gain(0.0) == 0.0 && (eq_gain(1.0) - 1.995).abs() < 0.01);
        assert!((level(0.8) - 0.8).abs() < 1e-6);
    }
}
