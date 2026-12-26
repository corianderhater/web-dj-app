use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What a control did, independent of MIDI details.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Press,
    Release,
    /// Knobs and faders, 0..=1.
    Absolute(f32),
    /// Jog wheels and endless encoders, in steps.
    Relative(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    /// Note on and off: channel 0-15, note number.
    Note(u8, u8),
    /// Control change: channel 0-15, controller number.
    Cc(u8, u8),
    Pitch(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Button,
    /// 0..127, or 0..16383 with `lsb`.
    Absolute,
    /// Two's complement: 1 = +1, 127 = -1.
    Relative,
    /// Offset: 65 = +1, 63 = -1.
    Relative64,
}

/// One line of a mapping file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub on: Trigger,
    /// Action name, for example `deck1.play`.
    pub action: String,
    #[serde(default)]
    pub mode: Mode,
    /// Controller number of the fine half of a 14-bit fader.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsb: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
    /// Ignore the fader until it passes the on-screen value.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft_takeover: bool,
    /// Only while the shift button is held.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    /// Multiplier for relative controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Led {
    /// Lit while this action's state is on.
    pub action: String,
    pub to: Trigger,
    #[serde(default = "full")]
    pub on: u8,
    #[serde(default)]
    pub off: u8,
}

fn full() -> u8 {
    127
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub name: String,
    /// The mapping is used for ports whose name contains this text.
    pub port: String,
    #[serde(default, rename = "bind", skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
    #[serde(default, rename = "led", skip_serializing_if = "Vec::is_empty")]
    pub leds: Vec<Led>,
}

impl Mapping {
    pub fn from_toml(s: &str) -> Result<Self> {
        toml::from_str(s).context("the mapping file has an error")
    }

    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string(self)?)
    }

    /// Adds a binding, replacing whatever the same control did before.
    pub fn bind(&mut self, b: Binding) {
        self.bindings.retain(|x| (x.on, x.shift) != (b.on, b.shift));
        self.bindings.push(b);
    }
}

/// Splits a raw message into its trigger and a 7- or 14-bit value.
pub fn parse_message(m: &[u8]) -> Option<(Trigger, u16)> {
    let (&status, data) = m.split_first()?;
    let ch = status & 0x0f;
    match (status & 0xf0, data) {
        (0x90, [n, v, ..]) => Some((Trigger::Note(ch, *n), *v as u16)),
        (0x80, [n, ..]) => Some((Trigger::Note(ch, *n), 0)),
        (0xb0, [n, v, ..]) => Some((Trigger::Cc(ch, *n), *v as u16)),
        (0xe0, [l, h, ..]) => Some((Trigger::Pitch(ch), (*h as u16) << 7 | *l as u16)),
        _ => None,
    }
}

/// Turns messages of one controller into actions. Keeps the state that needs: shift,
/// fader halves and soft takeover.
pub struct Mapper {
    pub mapping: Mapping,
    shift: bool,
    halves: HashMap<Trigger, (u8, u8)>,
    /// Faders under soft takeover: last hardware value and whether it has taken over.
    takeover: HashMap<Trigger, (f32, bool)>,
}

impl Mapper {
    pub fn new(mapping: Mapping) -> Self {
        Self { mapping, shift: false, halves: HashMap::new(), takeover: HashMap::new() }
    }

    /// `current` returns the on-screen value of an action, for soft takeover.
    pub fn handle(&mut self, msg: &[u8], current: impl Fn(&str) -> Option<f32>) -> Option<(String, Input)> {
        let (mut trigger, mut value) = parse_message(msg)?;
        let mut fourteen = matches!(trigger, Trigger::Pitch(_));
        if let Trigger::Cc(ch, n) = trigger {
            // The fine half belongs to the binding of the coarse half.
            let coarse = self.mapping.bindings.iter().find_map(|b| match b.on {
                Trigger::Cc(c, msb) if c == ch && b.lsb == Some(n) => Some(msb),
                _ => None,
            });
            let whole = Trigger::Cc(ch, coarse.unwrap_or(n));
            if coarse.is_some() || self.mapping.bindings.iter().any(|b| b.on == whole && b.lsb.is_some()) {
                let h = self.halves.entry(whole).or_default();
                if coarse.is_some() { h.1 = value as u8 } else { h.0 = value as u8 }
                (trigger, value, fourteen) = (whole, (h.0 as u16) << 7 | h.1 as u16, true);
            }
        }
        let shift = self.shift;
        let find = |s: bool| self.mapping.bindings.iter().find(|b| b.on == trigger && b.shift == s);
        // Without a shifted meaning a control does the same as always.
        let b = if shift { find(true).or_else(|| find(false)) } else { find(false) }?.clone();
        if b.action == "shift" {
            self.shift = value > 0;
            return None;
        }
        let input = match b.mode {
            Mode::Button if value > 0 => Input::Press,
            Mode::Button => Input::Release,
            Mode::Absolute => {
                let mut v = value as f32 / if fourteen { 16383.0 } else { 127.0 };
                if b.invert {
                    v = 1.0 - v;
                }
                if b.soft_takeover && !self.takes_over(trigger, v, current(&b.action)) {
                    return None;
                }
                Input::Absolute(v)
            }
            Mode::Relative | Mode::Relative64 => {
                let v = value as i32;
                let steps = if b.mode == Mode::Relative64 { v - 64 } else if v >= 64 { v - 128 } else { v };
                Input::Relative(steps as f32 * b.scale.unwrap_or(1.0) * if b.invert { -1.0 } else { 1.0 })
            }
        };
        Some((b.action, input))
    }

    fn takes_over(&mut self, t: Trigger, v: f32, current: Option<f32>) -> bool {
        const NEAR: f32 = 0.03;
        let Some(cur) = current else { return true };
        let (last, had) = self.takeover.get(&t).copied().unwrap_or((v, false));
        // Taken over while the screen still shows what the fader last sent; picked up
        // again when it comes close or moves across.
        let holds = had && (cur - last).abs() < NEAR;
        let crosses = (v - cur).abs() < NEAR || (last - cur) * (v - cur) < 0.0;
        let ok = holds || crosses;
        self.takeover.insert(t, (v, ok));
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapper(s: &str) -> Mapper {
        Mapper::new(Mapping::from_toml(&format!("name='t'\nport='t'\n{s}")).unwrap())
    }

    #[test]
    fn buttons_shift_and_jog() {
        let mut m = mapper(
            "[[bind]]\non={note=[0,11]}\naction='deck1.play'\n
             [[bind]]\non={note=[0,63]}\naction='shift'\n
             [[bind]]\non={note=[0,11]}\nshift=true\naction='deck1.reverse'\n
             [[bind]]\non={cc=[0,34]}\nmode='relative64'\nscale=0.5\naction='deck1.jog'\n",
        );
        let none = |_: &str| None;
        assert_eq!(m.handle(&[0x90, 11, 127], none), Some(("deck1.play".into(), Input::Press)));
        assert_eq!(m.handle(&[0x80, 11, 0], none), Some(("deck1.play".into(), Input::Release)));
        assert_eq!(m.handle(&[0x90, 63, 127], none), None);
        assert_eq!(m.handle(&[0x90, 11, 127], none), Some(("deck1.reverse".into(), Input::Press)));
        m.handle(&[0x90, 63, 0], none);
        assert_eq!(m.handle(&[0xb0, 34, 62], none), Some(("deck1.jog".into(), Input::Relative(-1.0))));
        assert_eq!(m.handle(&[0xf8], none), None);
        assert_eq!(m.handle(&[0x90], none), None);
    }

    #[test]
    fn fourteen_bit_fader() {
        let mut m = mapper("[[bind]]\non={cc=[1,0]}\nlsb=32\nmode='absolute'\naction='deck2.pitch'\n");
        m.handle(&[0xb1, 0, 64], |_| None);
        let Some((_, Input::Absolute(v))) = m.handle(&[0xb1, 32, 1], |_| None) else { panic!() };
        assert!((v - 8193.0 / 16383.0).abs() < 1e-6);
    }

    #[test]
    fn soft_takeover_waits_for_the_fader() {
        let mut m = mapper("[[bind]]\non={cc=[0,1]}\nmode='absolute'\nsoft_takeover=true\naction='deck1.fader'\n");
        let at = |x: f32| move |_: &str| Some(x);
        assert_eq!(m.handle(&[0xb0, 1, 10], at(0.8)), None);
        assert_eq!(m.handle(&[0xb0, 1, 60], at(0.8)), None);
        // Jumps across 0.8: picked up.
        assert!(m.handle(&[0xb0, 1, 120], at(0.8)).is_some());
        assert!(m.handle(&[0xb0, 1, 90], at(120.0 / 127.0)).is_some());
        // Someone moved it on screen: wait again.
        assert_eq!(m.handle(&[0xb0, 1, 88], at(0.1)), None);
    }

    #[test]
    fn learned_mapping_survives_saving() {
        let mut m = Mapping { name: "X".into(), port: "X".into(), ..Default::default() };
        let b = |a: &str| Binding { on: Trigger::Cc(0, 5), action: a.into(), mode: Mode::Absolute, lsb: None, invert: true, soft_takeover: true, shift: false, scale: None };
        m.bind(b("deck1.fader"));
        m.bind(b("deck2.fader"));
        assert_eq!(m.bindings.len(), 1);
        m.leds.push(Led { action: "deck1.play".into(), to: Trigger::Note(0, 1), on: 127, off: 0 });
        assert_eq!(Mapping::from_toml(&m.to_toml().unwrap()).unwrap(), m);
    }
}
