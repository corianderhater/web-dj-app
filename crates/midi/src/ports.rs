use crate::{Input, Mapper, Mapping, Mode, Trigger, mapping::Binding, parse_message};
use anyhow::{Context, Result};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Receives actions on the MIDI thread and answers with on-screen values.
pub trait Handler: Send + Sync + 'static {
    fn action(&self, action: &str, input: Input);
    fn value(&self, action: &str) -> Option<f32>;
    /// A control was learned for `action`.
    fn learned(&self, action: &str, control: &str);
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PortInfo {
    pub name: String,
    pub mapping: Option<String>,
    pub bindings: usize,
}

struct Port {
    mapper: Arc<Mutex<Mapper>>,
    file: PathBuf,
    out: Option<MidiOutputConnection>,
    lit: HashMap<usize, bool>,
    _in: MidiInputConnection<()>,
}

/// Keeps every connected controller open and finds the mapping that fits it.
pub struct Midi {
    dir: PathBuf,
    ports: Mutex<HashMap<String, Port>>,
    learning: Arc<Mutex<Option<String>>>,
    handler: Arc<dyn Handler>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Midi {
    /// `dir` holds one TOML file per controller.
    pub fn new(dir: &Path, handler: Arc<dyn Handler>) -> Self {
        Self { dir: dir.into(), ports: Default::default(), learning: Default::default(), handler }
    }

    /// Opens new controllers and forgets unplugged ones. Returns true if anything changed.
    pub fn refresh(&self) -> Result<bool> {
        let scan = MidiInput::new("offline-dj scan")?;
        let found: Vec<_> = scan.ports().into_iter().filter_map(|p| Some((scan.port_name(&p).ok()?, p))).collect();
        let mut ports = lock(&self.ports);
        let before = ports.len();
        // Closing a port waits for its callback, which may be waiting for this lock.
        let gone: Vec<_> = ports.extract_if(|n, _| !found.iter().any(|(f, _)| f == n)).collect();
        let mut changed = ports.len() != before;
        for (name, p) in found {
            if ports.contains_key(&name) || name.contains("Midi Through") {
                continue;
            }
            // One controller that another program holds must not block the others.
            if let Ok(port) = self.connect(&name, &p) {
                ports.insert(name, port);
                changed = true;
            }
        }
        drop(ports);
        drop(gone);
        Ok(changed)
    }

    fn connect(&self, name: &str, p: &midir::MidiInputPort) -> Result<Port> {
        let (mapping, file) = self.mapping_for(name);
        let mapper = Arc::new(Mutex::new(Mapper::new(mapping)));
        let mut input = MidiInput::new("offline-dj")?;
        input.ignore(Ignore::All);
        let (m, handler, learning, save) = (mapper.clone(), self.handler.clone(), self.learning.clone(), file.clone());
        let conn = input
            .connect(
                p,
                "controller",
                move |_, msg, _| {
                    if let Some((action, control)) = learn(&learning, &m, msg, &save) {
                        handler.learned(&action, &control);
                        return;
                    }
                    // The lock is released before acting, so an action may use MIDI too.
                    let hit = lock(&m).handle(msg, |a| handler.value(a));
                    if let Some((action, input)) = hit {
                        handler.action(&action, input);
                    }
                },
                (),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = MidiOutput::new("offline-dj").ok().and_then(|o| {
            let port = o.ports().into_iter().find(|p| o.port_name(p).is_ok_and(|n| n == name))?;
            o.connect(&port, "lights").ok()
        });
        Ok(Port { mapper, file, out, lit: HashMap::new(), _in: conn })
    }

    /// The user's file for this port, or an empty mapping that learning will fill.
    fn mapping_for(&self, port: &str) -> (Mapping, PathBuf) {
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "toml")
                && let Ok(text) = std::fs::read_to_string(e.path())
                && let Ok(m) = Mapping::from_toml(&text)
                && !m.port.is_empty()
                && port.to_lowercase().contains(&m.port.to_lowercase())
            {
                return (m, e.path());
            }
        }
        // Windows and Linux may add a number that changes between connections.
        let base = port.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ').to_string();
        let base = if base.is_empty() { port.to_string() } else { base };
        let safe: String = base.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
        (Mapping { name: base.clone(), port: base, ..Default::default() }, self.dir.join(format!("{safe}.toml")))
    }

    pub fn ports(&self) -> Vec<PortInfo> {
        let mut v: Vec<_> = lock(&self.ports)
            .iter()
            .map(|(name, p)| {
                let m = lock(&p.mapper);
                let n = m.mapping.bindings.len();
                PortInfo { name: name.clone(), mapping: (n > 0).then(|| m.mapping.name.clone()), bindings: n }
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    /// The next control that moves gets bound to `action`. `None` cancels.
    pub fn learn(&self, action: Option<String>) {
        *lock(&self.learning) = action;
    }

    /// Saves a mapping for one connected port, replacing the one it had. The old file is
    /// kept next to it with the ending `.bak`.
    pub fn install(&self, port: &str, mut mapping: Mapping) -> Result<()> {
        let ports = lock(&self.ports);
        let p = ports.get(port).context("this controller is not connected")?;
        mapping.port = lock(&p.mapper).mapping.port.clone();
        if p.file.exists() {
            std::fs::copy(&p.file, p.file.with_extension("toml.bak"))?;
        }
        save(&p.file, &mapping)?;
        *lock(&p.mapper) = Mapper::new(mapping);
        Ok(())
    }

    /// Updates button lights. `state` returns whether an action is on.
    pub fn lights(&self, state: impl Fn(&str) -> Option<bool>) {
        for p in lock(&self.ports).values_mut() {
            let Some(out) = p.out.as_mut() else { continue };
            for (i, l) in lock(&p.mapper).mapping.leds.iter().enumerate() {
                let Some(on) = state(&l.action) else { continue };
                if p.lit.insert(i, on) == Some(on) {
                    continue;
                }
                let v = if on { l.on } else { l.off };
                let _ = match l.to {
                    Trigger::Note(c, n) => out.send(&[0x90 | c, n, v]),
                    Trigger::Cc(c, n) => out.send(&[0xb0 | c, n, v]),
                    Trigger::Pitch(_) => Ok(()),
                };
            }
        }
    }
}

fn save(file: &Path, m: &Mapping) -> Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(file, m.to_toml()?)?;
    Ok(())
}

fn learn(learning: &Mutex<Option<String>>, mapper: &Mutex<Mapper>, msg: &[u8], file: &Path) -> Option<(String, String)> {
    let mut want = lock(learning);
    want.as_ref()?;
    let (on, value) = parse_message(msg)?;
    // Letting go of a button is not a new control.
    if matches!(on, Trigger::Note(..)) && value == 0 {
        return None;
    }
    let action = want.take()?;
    drop(want);
    let jog = action.ends_with(".jog");
    let mode = match on {
        Trigger::Note(..) => Mode::Button,
        _ if jog && (32..96).contains(&value) => Mode::Relative64,
        _ if jog => Mode::Relative,
        _ if is_continuous(&action) => Mode::Absolute,
        _ => Mode::Button,
    };
    let mut m = lock(mapper);
    m.mapping.bind(Binding {
        on,
        action: action.clone(),
        mode,
        lsb: None,
        invert: false,
        soft_takeover: mode == Mode::Absolute,
        shift: false,
        scale: None,
    });
    if let (Trigger::Note(..), false) = (on, action == "shift") {
        m.mapping.leds.retain(|l| l.to != on);
        m.mapping.leds.push(crate::Led { action: action.clone(), to: on, on: 127, off: 0 });
    }
    let _ = save(file, &m.mapping);
    let control = match on {
        Trigger::Note(c, n) => format!("button {n} on channel {}", c + 1),
        Trigger::Cc(c, n) => format!("control {n} on channel {}", c + 1),
        Trigger::Pitch(c) => format!("pitch fader on channel {}", c + 1),
    };
    Some((action, control))
}

fn is_continuous(action: &str) -> bool {
    let tail = action.split_once('.').map_or(action, |x| x.1);
    action.starts_with("mixer.")
        || matches!(tail, "fader" | "trim" | "pitch" | "filter" | "fx.wet" | "fx.param" | "eq.low" | "eq.mid" | "eq.high")
}
