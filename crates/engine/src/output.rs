//! Sound card output through cpal: CoreAudio on macOS, WASAPI (or ASIO, as a build
//! feature) on Windows. The headphone cue can use channels 3/4 of the main device or
//! a second device with its own clock.

use crate::dsp::cubic;
use crate::shared::Shared;
use crate::Engine;
use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub enum CueOutput {
    /// No headphone cue.
    #[default]
    Off,
    /// Channels 3 and 4 of the main device, as on a DJ controller.
    Channels34,
    /// A separate device, for example the laptop's headphone jack.
    Device { id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    /// `None` follows the system default.
    pub main: Option<String>,
    pub cue: CueOutput,
    /// Requested frames per buffer.
    pub buffer: u32,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self { main: None, cue: CueOutput::Off, buffer: 256 }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OutputStatus {
    pub main: String,
    pub cue: Option<String>,
    pub sample_rate: u32,
    pub buffer: Option<u32>,
}

pub fn devices() -> Vec<DeviceInfo> {
    let mut out = Vec::new();
    for id in cpal::available_hosts() {
        let Ok(host) = cpal::host_from_id(id) else { continue };
        let default = host.default_output_device().and_then(|d| d.id().ok());
        let Ok(list) = host.output_devices() else { continue };
        for d in list {
            // Devices that are listed but cannot be opened are left out.
            let (Ok(id), Ok(cfg)) = (d.id(), d.default_output_config()) else { continue };
            out.push(DeviceInfo {
                name: name(&d),
                channels: cfg.channels(),
                sample_rate: cfg.sample_rate(),
                is_default: Some(&id) == default.as_ref(),
                id: id.to_string(),
            });
        }
    }
    out
}

fn name(d: &Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "Unknown device".into())
}

fn find(id: Option<&str>) -> Result<Device> {
    match id {
        None => cpal::default_host().default_output_device().context("no sound output found"),
        Some(id) => {
            let parsed: cpal::DeviceId = id.parse().map_err(|_| anyhow::anyhow!("unknown sound device"))?;
            cpal::available_hosts()
                .into_iter()
                .filter_map(|h| cpal::host_from_id(h).ok())
                .find_map(|h| h.device_by_id(&parsed))
                .context("the chosen sound device is not connected")
        }
    }
}

/// Tells iOS that this app plays music: it is heard with the ringer off, and goes on
/// while the screen is locked.
#[cfg(target_os = "ios")]
fn open_session() -> Result<()> {
    use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryPlayback};
    // SAFETY: the session is a singleton that any thread may use.
    unsafe {
        let session = AVAudioSession::sharedInstance();
        let playback = AVAudioSessionCategoryPlayback.context("iOS has no playback category")?;
        session.setCategory_error(playback).map_err(|e| anyhow::anyhow!("iOS refused playback: {e}"))?;
        session.setActive_error(true).map_err(|e| anyhow::anyhow!("iOS refused to start the sound: {e}"))?;
    }
    Ok(())
}

pub struct AudioOutput {
    /// The audio callback is the only user while a stream runs; the lock is taken from
    /// other threads only between streams, so the callback never waits for it.
    engine: Arc<Mutex<Engine>>,
    shared: Arc<Shared>,
    streams: Vec<Stream>,
    lost: Arc<AtomicBool>,
}

impl AudioOutput {
    pub fn new(engine: Engine, shared: Arc<Shared>) -> Self {
        Self { engine: Arc::new(Mutex::new(engine)), shared, streams: Vec::new(), lost: Default::default() }
    }

    /// True once after a device disappeared or changed; call [`start`](Self::start) again.
    pub fn take_lost(&self) -> bool {
        self.lost.swap(false, Relaxed)
    }

    pub fn stop(&mut self) {
        self.streams.clear();
    }

    pub fn start(&mut self, cfg: &OutputConfig) -> Result<OutputStatus> {
        self.stop();
        self.lost = Default::default();
        #[cfg(target_os = "ios")]
        open_session()?;
        let main = find(cfg.main.as_deref())?;
        let main_cfg = main.default_output_config().context("the sound device refused to open")?;
        let (channels, rate) = (main_cfg.channels() as usize, main_cfg.sample_rate());
        if channels == 0 {
            bail!("the sound device has no output channels");
        }
        self.engine.lock().unwrap_or_else(|e| e.into_inner()).set_sample_rate(rate);

        let mut cue_name = None;
        let mut cue_tx = None;
        let mut cue_stream = None;
        match &cfg.cue {
            CueOutput::Off => {}
            CueOutput::Channels34 if channels >= 4 => cue_name = Some(format!("{} (channels 3/4)", name(&main))),
            CueOutput::Channels34 => bail!("{} has only {channels} channels, so it has no separate headphone output", name(&main)),
            CueOutput::Device { id } => {
                let dev = find(Some(id))?;
                if dev.id().ok() == main.id().ok() {
                    bail!("choose a different device for headphones than for the main output");
                }
                let c = dev.default_output_config().context("the headphone device refused to open")?;
                let (tx, rx) = RingBuffer::new(rate as usize);
                let reader = DriftReader::new(rx, rate, c.sample_rate(), cfg.buffer);
                cue_stream = Some(self.open_cue(&dev, &c, cfg.buffer, reader)?);
                cue_tx = Some(tx);
                cue_name = Some(name(&dev));
            }
        }
        let on_34 = cfg.cue == CueOutput::Channels34;
        let stream = self.open_main(&main, &main_cfg, cfg.buffer, cue_tx, on_34)?;
        stream.play().context("could not start the sound output")?;
        let buffer = stream.buffer_size().ok();
        self.streams.push(stream);
        if let Some(s) = cue_stream {
            s.play().context("could not start the headphone output")?;
            self.streams.push(s);
        }
        Ok(OutputStatus { main: name(&main), cue: cue_name, sample_rate: rate, buffer })
    }

    fn open_main(
        &self,
        dev: &Device,
        cfg: &cpal::SupportedStreamConfig,
        buffer: u32,
        cue: Option<Producer<[f32; 2]>>,
        on_34: bool,
    ) -> Result<Stream> {
        let channels = cfg.channels() as usize;
        let rate = cfg.sample_rate();
        // The producer moves into whichever attempt succeeds.
        let cue = Arc::new(Mutex::new(cue));
        open(dev, cfg, buffer, &self.lost, || {
            let (engine, shared, cue) = (self.engine.clone(), self.shared.clone(), cue.clone());
            let mut master = vec![[0.0f32; 2]; 8192];
            let mut phones = vec![[0.0f32; 2]; 8192];
            move |out: &mut dyn Sink, latency: f32| {
                let start = Instant::now();
                let (Ok(mut e), Ok(mut cue)) = (engine.try_lock(), cue.try_lock()) else {
                    out.silence();
                    return;
                };
                let frames = out.frames();
                let mut at = 0;
                while at < frames {
                    let n = (frames - at).min(master.len());
                    e.render(&mut master[..n], &mut phones[..n]);
                    for i in 0..n {
                        let (m, c) = (master[i], phones[i]);
                        if channels == 1 {
                            out.put(at + i, 0, (m[0] + m[1]) * 0.5);
                        } else {
                            for ch in 0..channels {
                                let v = match ch {
                                    0 | 1 => m[ch],
                                    2 | 3 if on_34 => c[ch - 2],
                                    _ => 0.0,
                                };
                                out.put(at + i, ch, v);
                            }
                        }
                        if let Some(tx) = cue.as_mut() {
                            // Full only if the headphone device stalled; dropping is right then.
                            let _ = tx.push(c);
                        }
                    }
                    at += n;
                }
                shared.load.raise(start.elapsed().as_secs_f32() / (frames as f32 / rate as f32));
                shared.latency_ms.set(latency);
            }
        })
    }

    fn open_cue(&self, dev: &Device, cfg: &cpal::SupportedStreamConfig, buffer: u32, reader: DriftReader) -> Result<Stream> {
        let channels = cfg.channels() as usize;
        let reader = Arc::new(Mutex::new(reader));
        open(dev, cfg, buffer, &self.lost, || {
            let (reader, shared) = (reader.clone(), self.shared.clone());
            move |out: &mut dyn Sink, _| {
                let Ok(mut r) = reader.try_lock() else { return out.silence() };
                let frames = out.frames();
                if !r.begin(frames) {
                    shared.underruns.fetch_add(1, Relaxed);
                }
                for i in 0..frames {
                    let v = r.next();
                    if channels == 1 {
                        out.put(i, 0, (v[0] + v[1]) * 0.5);
                    } else {
                        for ch in 0..channels {
                            out.put(i, ch, v.get(ch).copied().unwrap_or(0.0));
                        }
                    }
                }
            }
        })
    }
}

/// Lets one callback write to any sample format.
trait Sink {
    fn frames(&self) -> usize;
    fn put(&mut self, frame: usize, channel: usize, v: f32);
    fn silence(&mut self);
}

struct Typed<'a, T> {
    data: &'a mut [T],
    channels: usize,
}

impl<T: SizedSample + FromSample<f32>> Sink for Typed<'_, T> {
    fn frames(&self) -> usize {
        self.data.len() / self.channels
    }
    #[inline(always)]
    fn put(&mut self, frame: usize, channel: usize, v: f32) {
        self.data[frame * self.channels + channel] = T::from_sample(v);
    }
    fn silence(&mut self) {
        self.data.fill(T::EQUILIBRIUM);
    }
}

/// Opens a stream with the requested buffer size, or the device's own if it refuses.
fn open<F>(dev: &Device, cfg: &cpal::SupportedStreamConfig, buffer: u32, lost: &Arc<AtomicBool>, make: impl Fn() -> F) -> Result<Stream>
where
    F: FnMut(&mut dyn Sink, f32) + Send + 'static,
{
    let mut last = None;
    for size in [BufferSize::Fixed(buffer.clamp(32, 8192)), BufferSize::Default] {
        let mut c: StreamConfig = cfg.config();
        c.buffer_size = size;
        let r = match cfg.sample_format() {
            SampleFormat::F32 => build::<f32, _>(dev, c, lost, make()),
            SampleFormat::I16 => build::<i16, _>(dev, c, lost, make()),
            SampleFormat::I24 => build::<cpal::I24, _>(dev, c, lost, make()),
            SampleFormat::I32 => build::<i32, _>(dev, c, lost, make()),
            SampleFormat::U16 => build::<u16, _>(dev, c, lost, make()),
            SampleFormat::U8 => build::<u8, _>(dev, c, lost, make()),
            SampleFormat::F64 => build::<f64, _>(dev, c, lost, make()),
            f => bail!("the sound device uses an unsupported format ({f})"),
        };
        match r {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(last.expect("two attempts were made")).context(format!("could not open {}", name(dev)))
}

fn build<T, F>(dev: &Device, cfg: StreamConfig, lost: &Arc<AtomicBool>, mut f: F) -> Result<Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
    F: FnMut(&mut dyn Sink, f32) + Send + 'static,
{
    let channels = cfg.channels as usize;
    let lost = lost.clone();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let t = info.timestamp();
            f(&mut Typed { data, channels }, t.playback.duration_since(t.callback).as_secs_f32() * 1000.0);
        },
        move |e: cpal::Error| {
            use cpal::ErrorKind::*;
            if !matches!(e.kind(), Xrun | RealtimeDenied) {
                lost.store(true, Relaxed);
            }
        },
        None,
    )
}

/// Reads the headphone mix on another device's clock.
///
/// Two sound cards never run at exactly the same rate. The reader watches how full the
/// queue between them is and resamples by a tiny amount to hold it steady.
struct DriftReader {
    rx: Consumer<[f32; 2]>,
    rate_in: f64,
    ratio: f64,
    target: f64,
    level: f64,
    integral: f64,
    adjust: f64,
    frac: f64,
    hist: [[f32; 2]; 4],
    running: bool,
}

impl DriftReader {
    fn new(rx: Consumer<[f32; 2]>, rate_in: u32, rate_out: u32, buffer: u32) -> Self {
        // Room for both callbacks to be late once. Shared-mode WASAPI works in 10 ms steps.
        let target = (buffer as f64 * 3.0).max(rate_in as f64 * 0.03);
        Self {
            rx,
            rate_in: rate_in as f64,
            ratio: rate_in as f64 / rate_out as f64,
            target,
            level: target,
            integral: 0.0,
            adjust: 0.0,
            frac: 0.0,
            hist: [[0.0; 2]; 4],
            running: false,
        }
    }

    /// Call at the start of each device callback. Returns false after an underrun.
    fn begin(&mut self, frames: usize) -> bool {
        let have = self.rx.slots() as f64;
        let need = frames as f64 * self.ratio + 4.0;
        if !self.running {
            if have < self.target + need {
                return true;
            }
            self.running = true;
            self.level = self.target;
        }
        if have < need {
            self.running = false;
            return false;
        }
        // Far too much queued, for example after a stall: skip ahead once.
        if have > (self.target + need) * 4.0 {
            for _ in 0..(have - self.target - need) as usize {
                let _ = self.rx.pop();
            }
            self.level = self.target;
        }
        let dt = frames as f64 * self.ratio / self.rate_in;
        let now = (self.rx.slots() as f64 - need).max(0.0);
        self.level += (now - self.level) * (dt / 1.0).min(1.0);
        let error = (self.level - self.target) / self.rate_in;
        self.integral = (self.integral + error * dt * 0.02).clamp(-0.003, 0.003);
        self.adjust = (error * 0.2 + self.integral).clamp(-0.005, 0.005);
        true
    }

    #[inline(always)]
    fn next(&mut self) -> [f32; 2] {
        if !self.running {
            return [0.0; 2];
        }
        let h = &self.hist;
        let v = cubic(h[0], h[1], h[2], h[3], self.frac as f32);
        self.frac += self.ratio * (1.0 + self.adjust);
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.hist.rotate_left(1);
            self.hist[3] = self.rx.pop().unwrap_or(self.hist[2]);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two clocks 200 ppm apart (far worse than real sound cards) for ten minutes.
    #[test]
    fn two_clocks_stay_together() {
        for ppm in [-200.0, 200.0] {
            let (mut tx, rx) = RingBuffer::new(48000);
            let mut r = DriftReader::new(rx, 48000, 44100, 256);
            let (mut in_t, mut out_t) = (0.0f64, 0.0f64);
            let mut phase = 0u64;
            let (mut underruns, mut lo, mut hi) = (0, usize::MAX, 0);
            while out_t < 600.0 {
                if in_t <= out_t {
                    for _ in 0..480 {
                        tx.push([(phase as f32 * 0.05).sin(); 2]).expect("queue overflowed");
                        phase += 1;
                    }
                    in_t += 480.0 / 48000.0 * (1.0 + ppm * 1e-6);
                } else {
                    if !r.begin(441) {
                        underruns += 1;
                    }
                    for _ in 0..441 {
                        r.next();
                    }
                    out_t += 441.0 / 44100.0;
                    if out_t > 60.0 {
                        lo = lo.min(r.rx.slots());
                        hi = hi.max(r.rx.slots());
                    }
                }
            }
            assert_eq!(underruns, 0);
            assert!(hi - lo < 1400, "queue wandered between {lo} and {hi}");
        }
    }
}
