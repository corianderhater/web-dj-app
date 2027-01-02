//! The sound card through cpal: CoreAudio on macOS, WASAPI (or ASIO, as a build feature)
//! on Windows.

use super::{CueOutput, DeviceInfo, DriftReader, OutputConfig, OutputStatus};
use crate::Engine;
use crate::shared::Shared;
use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
