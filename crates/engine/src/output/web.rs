//! Sound output in a browser. The page opens the devices and calls [`render_main`] and
//! [`render_cue`] from its audio threads, on the same memory.

use super::{CueOutput, DeviceInfo, DriftReader, OutputConfig, OutputStatus};
use crate::Engine;
use crate::shared::Shared;
use anyhow::{Result, bail};
use rtrb::{Producer, RingBuffer};
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};

pub fn devices() -> Vec<DeviceInfo> {
    web_host::ask("audio.devices", ()).unwrap_or_default()
}

struct Main {
    engine: Engine,
    shared: Arc<Shared>,
    /// To the second device, if the headphones are on one.
    cue: Option<Producer<[f32; 2]>>,
}

/// The locks are only ever held by a normal thread while no sound runs, so the audio
/// threads, which must not wait, always get them.
static MAIN: OnceLock<Mutex<Main>> = OnceLock::new();
static CUE: Mutex<Option<DriftReader>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Fills the next frames of the main mix and of the headphones. `load` is the share of
/// the available time that rendering took lately; `latency_ms` how late it is heard.
pub fn render_main(master: &mut [[f32; 2]], phones: &mut [[f32; 2]], load: f32, latency_ms: f32) {
    let main = MAIN.get().filter(|_| RUNNING.load(Acquire)).and_then(|m| m.try_lock().ok());
    let Some(mut m) = main else {
        master.fill([0.0; 2]);
        phones.fill([0.0; 2]);
        return;
    };
    m.engine.render(master, phones);
    if let Some(tx) = m.cue.as_mut() {
        for f in phones {
            // Full only if the headphone device stalled; dropping is right then.
            let _ = tx.push(*f);
        }
    }
    m.shared.load.raise(load);
    m.shared.latency_ms.set(latency_ms);
}

pub fn render_cue(out: &mut [[f32; 2]]) {
    out.fill([0.0; 2]);
    let Some(mut r) = CUE.try_lock().ok().filter(|_| RUNNING.load(Acquire)) else { return };
    let Some(r) = r.as_mut() else { return };
    if !r.begin(out.len())
        && let Some(m) = MAIN.get().and_then(|m| m.try_lock().ok())
    {
        m.shared.underruns.fetch_add(1, Relaxed);
    }
    out.fill_with(|| r.next());
}

/// What the page opened, before any sound runs.
#[derive(Deserialize)]
struct Opened {
    main: String,
    cue: Option<String>,
    channels: u16,
    sample_rate: u32,
    cue_rate: Option<u32>,
    buffer: Option<u32>,
}

pub struct AudioOutput(());

impl AudioOutput {
    pub fn new(engine: Engine, shared: Arc<Shared>) -> Self {
        let _ = MAIN.set(Mutex::new(Main { engine, shared, cue: None }));
        Self(())
    }

    /// True once after a device disappeared; call [`start`](Self::start) again.
    pub fn take_lost(&self) -> bool {
        LOST.swap(false, Relaxed)
    }

    pub fn stop(&mut self) {
        RUNNING.store(false, Release);
        let _ = web_host::ask::<()>("audio.stop", ());
    }

    pub fn start(&mut self, cfg: &OutputConfig) -> Result<OutputStatus> {
        self.stop();
        LOST.store(false, Relaxed);
        if let (CueOutput::Device { id }, Some(main)) = (&cfg.cue, &cfg.main)
            && id == main
        {
            bail!("choose a different device for headphones than for the main output");
        }
        let o: Opened = web_host::ask("audio.open", cfg)?;
        if cfg.cue == CueOutput::Channels34 && o.channels < 4 {
            bail!("{} has only {} channels here, so it has no separate headphone output", o.main, o.channels);
        }
        {
            let mut m = MAIN.get().expect("made in new").lock().unwrap_or_else(|e| e.into_inner());
            m.engine.set_sample_rate(o.sample_rate);
            let mut reader = CUE.lock().unwrap_or_else(|e| e.into_inner());
            (m.cue, *reader) = match o.cue_rate {
                Some(rate) => {
                    let (tx, rx) = RingBuffer::new(o.sample_rate as usize);
                    // Browsers mix in steps of about 10 ms, whatever buffer was asked for.
                    (Some(tx), Some(DriftReader::new(rx, o.sample_rate, rate, cfg.buffer.max(512))))
                }
                None => (None, None),
            };
        }
        RUNNING.store(true, Release);
        web_host::ask::<()>("audio.run", json!({}))?;
        Ok(OutputStatus { main: o.main, cue: o.cue, sample_rate: o.sample_rate, buffer: o.buffer })
    }
}

static LOST: AtomicBool = AtomicBool::new(false);

/// The page noticed that a device is gone.
pub fn lost() {
    LOST.store(true, Relaxed);
}
