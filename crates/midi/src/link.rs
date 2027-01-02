//! One connected controller, through midir. `link_web.rs` does the same in a browser.

use anyhow::{Context, Result};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

pub struct Link {
    out: Option<MidiOutputConnection>,
    _in: MidiInputConnection<()>,
}

pub fn names() -> Result<Vec<String>> {
    let scan = MidiInput::new("offline-dj scan")?;
    Ok(scan.ports().iter().filter_map(|p| scan.port_name(p).ok()).collect())
}

impl Link {
    pub fn open(name: &str, mut on_message: impl FnMut(&[u8]) + Send + 'static) -> Result<Self> {
        let mut input = MidiInput::new("offline-dj")?;
        input.ignore(Ignore::All);
        let port = input.ports().into_iter().find(|p| input.port_name(p).is_ok_and(|n| n == name));
        let port = port.context("this controller is not connected")?;
        let _in = input.connect(&port, "controller", move |_, msg, _| on_message(msg), ()).map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = MidiOutput::new("offline-dj").ok().and_then(|o| {
            let port = o.ports().into_iter().find(|p| o.port_name(p).is_ok_and(|n| n == name))?;
            o.connect(&port, "lights").ok()
        });
        Ok(Self { out, _in })
    }

    pub fn send(&mut self, msg: &[u8]) {
        if let Some(o) = &mut self.out {
            let _ = o.send(msg);
        }
    }
}
