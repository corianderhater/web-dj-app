//! Records the master to disk from a queue the audio thread fills.
//!
//! The WAV header is rewritten and the file synced every two seconds, so a crash
//! leaves a playable recording. If the target drive disappears, recording goes on in
//! the fallback folder, starting with the audio that had not safely reached the
//! first drive yet, so nothing is lost in between.

use anyhow::{Context, Result, ensure};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordFormat {
    #[default]
    Wav,
    Flac,
}

pub struct RecordOptions {
    pub dir: PathBuf,
    /// Used when `dir` stops working, normally a folder on the laptop.
    pub fallback: PathBuf,
    /// File name without extension.
    pub name: String,
    pub format: RecordFormat,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordedFile {
    pub path: PathBuf,
    /// Where this file starts, in frames from the beginning of the recording.
    pub start: u64,
    pub frames: u64,
}

#[derive(Default)]
struct State {
    frames: AtomicU64,
    paused: AtomicBool,
    stop: AtomicBool,
    files: Mutex<Vec<RecordedFile>>,
    notice: Mutex<Option<String>>,
}

pub struct Recorder {
    state: Arc<State>,
    sample_rate: u32,
    thread: Option<JoinHandle<Result<Vec<RecordedFile>>>>,
}

pub(crate) trait Target: Write + Seek + Send {
    fn sync(&mut self) -> io::Result<()>;
}
impl Target for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_data()
    }
}
type Open = Box<dyn FnMut(&Path) -> io::Result<Box<dyn Target>> + Send>;

const HEADER: u64 = 44;
const FRAME: u64 = 6;
/// WAV sizes are 32-bit; start a new file well before that (about 3 h 50 min).
const MAX_FRAMES: u64 = (u32::MAX as u64 - 1_000_000) / FRAME;

impl Recorder {
    /// Starts the writer thread. Hand the returned producer to the engine.
    pub fn start(opts: RecordOptions) -> Result<(Self, Producer<[f32; 2]>)> {
        Self::start_with(opts, Box::new(|p| Ok(Box::new(File::create_new(p)?))))
    }

    fn start_with(opts: RecordOptions, open: Open) -> Result<(Self, Producer<[f32; 2]>)> {
        let sample_rate = opts.sample_rate;
        // Eight seconds: longer than any pause a slow USB stick takes.
        let (tx, rx) = RingBuffer::new(sample_rate as usize * 8);
        let state = Arc::new(State::default());
        let mut w = Writer { opts, open, state: state.clone(), file: None, tail: Vec::new(), synced: 0, on_fallback: false, buf: Vec::new() };
        w.next_file(0).with_context(|| format!("cannot record to {}", w.opts.dir.display()))?;
        let thread = std::thread::Builder::new().name("recorder".into()).spawn(move || w.run(rx))?;
        Ok((Self { state, sample_rate, thread: Some(thread) }, tx))
    }

    /// Recorded time in seconds, without pauses.
    pub fn seconds(&self) -> f64 {
        self.state.frames.load(Relaxed) as f64 / self.sample_rate as f64
    }

    pub fn bytes(&self) -> u64 {
        self.state.frames.load(Relaxed) * FRAME
    }

    pub fn pause(&self, on: bool) {
        self.state.paused.store(on, Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.state.paused.load(Relaxed)
    }

    pub fn current_file(&self) -> Option<PathBuf> {
        self.state.files.lock().ok()?.last().map(|f| f.path.clone())
    }

    /// A message for the DJ, for example that the stick was unplugged. Returned once.
    pub fn take_notice(&self) -> Option<String> {
        self.state.notice.lock().ok()?.take()
    }

    /// Finishes the file, converting to FLAC if asked. Blocks until it is on disk.
    /// Take the tap out of the engine first so the queue can run empty. Also returns a last
    /// message for the DJ, as from [`take_notice`](Self::take_notice).
    pub fn stop(mut self) -> Result<(Vec<RecordedFile>, Option<String>)> {
        self.state.stop.store(true, Release);
        let t = self.thread.take().expect("stop runs once");
        let files = t.join().map_err(|_| anyhow::anyhow!("the recorder crashed"))??;
        Ok((files, self.take_notice()))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.state.stop.store(true, Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Writer {
    opts: RecordOptions,
    open: Open,
    state: Arc<State>,
    file: Option<Box<dyn Target>>,
    /// Frames written since the last successful sync.
    tail: Vec<[f32; 2]>,
    /// Frames of the current file that are safely on disk.
    synced: u64,
    on_fallback: bool,
    buf: Vec<u8>,
}

impl Writer {
    fn run(mut self, mut rx: Consumer<[f32; 2]>) -> Result<Vec<RecordedFile>> {
        let mut chunk = Vec::with_capacity(16384);
        let mut since_sync = 0;
        loop {
            let stopping = self.state.stop.load(Acquire);
            chunk.clear();
            while chunk.len() < 16384 && let Ok(f) = rx.pop() {
                chunk.push(f);
            }
            if chunk.is_empty() {
                if stopping {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            if self.state.paused.load(Relaxed) {
                continue;
            }
            since_sync += chunk.len();
            let due = since_sync >= self.opts.sample_rate as usize * 2;
            self.tail.extend_from_slice(&chunk);
            if let Err(e) = self.write(&chunk).and_then(|()| if due { self.sync() } else { Ok(()) }) {
                self.fail_over(e)?;
                since_sync = 0;
            }
            if due {
                since_sync = 0;
            }
            if self.current().frames >= MAX_FRAMES {
                self.sync()?;
                let at = self.current();
                self.next_file(at.start + at.frames)?;
            }
        }
        if let Err(e) = self.sync() {
            self.fail_over(e)?;
            self.sync()?;
        }
        self.file = None;
        let mut files = self.state.files.lock().expect("no panics while holding this").clone();
        if self.opts.format == RecordFormat::Flac {
            for f in &mut files {
                // If this fails the WAV is still there, which is what matters.
                match to_flac(&f.path) {
                    Ok(p) => f.path = p,
                    Err(e) => self.notice(format!("The recording was kept as WAV, because converting it to FLAC failed: {e:#}")),
                }
            }
        }
        Ok(files)
    }

    fn current(&self) -> RecordedFile {
        self.state.files.lock().expect("no panics while holding this").last().expect("a file is open").clone()
    }

    fn notice(&self, s: String) {
        if let Ok(mut n) = self.state.notice.lock() {
            *n = Some(s);
        }
    }

    fn next_file(&mut self, start: u64) -> Result<()> {
        let dir = if self.on_fallback { &self.opts.fallback } else { &self.opts.dir };
        std::fs::create_dir_all(dir)?;
        let count = self.state.files.lock().expect("no panics while holding this").len();
        let base = if count == 0 { self.opts.name.clone() } else { format!("{} part {}", self.opts.name, count + 1) };
        let mut n = 1;
        let (path, mut file) = loop {
            let name = if n == 1 { format!("{base}.wav") } else { format!("{base} ({n}).wav") };
            let path = dir.join(name);
            match (self.open)(&path) {
                Ok(f) => break (path, f),
                // Never overwrite an earlier recording.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(e.into()),
            }
        };
        file.write_all(&header(0, self.opts.sample_rate))?;
        self.file = Some(file);
        self.synced = 0;
        self.state.files.lock().expect("no panics while holding this").push(RecordedFile { path, start, frames: 0 });
        Ok(())
    }

    fn write(&mut self, frames: &[[f32; 2]]) -> io::Result<()> {
        self.buf.clear();
        for v in frames.as_flattened() {
            let i = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
            self.buf.extend_from_slice(&i.to_le_bytes()[..3]);
        }
        self.file.as_mut().ok_or(io::ErrorKind::NotConnected)?.write_all(&self.buf)?;
        if let Some(f) = self.state.files.lock().expect("no panics while holding this").last_mut() {
            f.frames += frames.len() as u64;
            self.state.frames.store(f.start + f.frames, Relaxed);
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        let frames = self.current().frames;
        let h = header(frames, self.opts.sample_rate);
        let f = self.file.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&h)?;
        f.seek(SeekFrom::Start(HEADER + frames * FRAME))?;
        f.sync()?;
        self.tail.clear();
        self.synced = frames;
        Ok(())
    }

    fn fail_over(&mut self, cause: io::Error) -> Result<()> {
        ensure!(!self.on_fallback, "recording stopped, the laptop's disk failed too: {cause}");
        self.on_fallback = true;
        self.file = None;
        // Only what was synced is certain to be on the lost drive, and `tail` starts there.
        let safe = {
            let mut files = self.state.files.lock().expect("no panics while holding this");
            let f = files.last_mut().expect("a file is open");
            f.frames = self.synced;
            f.start + f.frames
        };
        let tail = std::mem::take(&mut self.tail);
        self.next_file(safe).context("the drive disappeared and the laptop folder cannot be used either")?;
        self.write(&tail)?;
        self.sync()?;
        self.notice(format!(
            "The recording drive stopped working ({cause}). Recording continues in {}.",
            self.opts.fallback.display()
        ));
        Ok(())
    }
}

fn header(frames: u64, rate: u32) -> [u8; HEADER as usize] {
    let data = (frames * FRAME) as u32;
    let mut h = [0; HEADER as usize];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(data + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16] = 16;
    h[20] = 1;
    h[22] = 2;
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * FRAME as u32).to_le_bytes());
    h[32] = FRAME as u8;
    h[34] = 24;
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

/// Converts and then removes the WAV, but only after the FLAC decoded to full length.
fn to_flac(wav: &Path) -> Result<PathBuf> {
    let out = wav.with_extension("flac");
    ensure!(!out.exists(), "{} already exists", out.display());
    let part = wav.with_extension("flac.part");
    if let Err(e) = write_flac(wav, &part) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &out)?;
    std::fs::remove_file(wav)?;
    Ok(out)
}

/// Goes through the recording in short pieces: a whole night does not fit in memory.
fn write_flac(wav: &Path, to: &Path) -> Result<()> {
    use flacenc::component::{BitRepr, Stream};
    use flacenc::error::Verify;
    use flacenc::source::{Context, Fill, FrameBuf};
    let failed = |e: &dyn std::fmt::Debug| anyhow::anyhow!("{e:?}");

    let mut wav = hound::WavReader::open(wav).context("the recording cannot be read")?;
    let frames = wav.duration() as u64;
    ensure!(frames > 0, "the recording is empty");
    let spec = wav.spec();
    let (channels, bits) = (spec.channels as usize, spec.bits_per_sample as usize);
    let config = flacenc::config::Encoder::default().into_verified().map_err(|e| failed(&e))?;
    let block = config.block_size;
    let mut stream = Stream::new(spec.sample_rate as usize, channels, bits).map_err(|e| failed(&e))?;
    stream.stream_info_mut().set_block_sizes(block, block).map_err(|e| failed(&e))?;
    let bytes = |x: &dyn Fn(&mut flacenc::bitsink::ByteSink) -> bool| {
        let mut sink = flacenc::bitsink::ByteSink::new();
        ensure!(x(&mut sink), "the encoder failed");
        Ok(sink.as_slice().to_vec())
    };

    let mut file = io::BufWriter::new(File::create(to)?);
    // Written again at the end, when the length and the checksum are known.
    file.write_all(&bytes(&|s| stream.write(s).is_ok())?)?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let mut sum = Context::new(bits, channels);
    let (mut smallest, mut largest) = (usize::MAX, 0);
    let mut number = 0;
    loop {
        let mut blocks = Vec::with_capacity(threads * 16);
        while blocks.len() < threads * 16 {
            let samples: Vec<i32> = wav.samples().take(block * channels).collect::<Result<_, _>>()?;
            if samples.is_empty() {
                break;
            }
            sum.fill_interleaved(&samples).map_err(|e| failed(&e))?;
            let mut b = FrameBuf::with_size(channels, block).map_err(|e| failed(&e))?;
            b.fill_interleaved(&samples).map_err(|e| failed(&e))?;
            blocks.push((number, b));
            number += 1;
        }
        if blocks.is_empty() {
            break;
        }
        let encode = |(number, b): &(usize, FrameBuf)| -> Result<Vec<u8>> {
            let f = flacenc::encode_fixed_size_frame(&config, b, *number, stream.stream_info()).map_err(|e| failed(&e))?;
            bytes(&|s| f.write(s).is_ok())
        };
        let encoded: Vec<Result<Vec<u8>>> = std::thread::scope(|s| {
            let work: Vec<_> = blocks
                .chunks(blocks.len().div_ceil(threads))
                .map(|part| s.spawn(move || part.iter().map(encode).collect::<Vec<_>>()))
                .collect();
            work.into_iter().flat_map(|w| w.join().unwrap_or_else(|_| vec![Err(anyhow::anyhow!("the encoder crashed"))])).collect()
        });
        for e in encoded {
            let e = e?;
            (smallest, largest) = (smallest.min(e.len()), largest.max(e.len()));
            file.write_all(&e)?;
        }
    }
    let info = stream.stream_info_mut();
    info.set_total_samples(frames as usize);
    info.set_md5_digest(&sum.md5_digest());
    info.set_frame_sizes(smallest, largest).map_err(|e| failed(&e))?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&bytes(&|s| stream.write(s).is_ok())?)?;
    file.into_inner().map_err(|e| e.into_error())?.sync_data()?;

    let mut decoded = 0u64;
    decode::decode_file(to, Some("flac"), |_, s| {
        decoded += s.len() as u64 / 2;
        true
    })
    .context("the converted file cannot be read")?;
    ensure!(decoded == frames, "the converted file has {decoded} instead of {frames} frames");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(dir: &Path, format: RecordFormat) -> RecordOptions {
        RecordOptions { dir: dir.join("stick"), fallback: dir.join("laptop"), name: "Mix".into(), format, sample_rate: 48000 }
    }

    /// Waits for `done`, and fails instead of hanging when it never comes.
    fn wait(mut done: impl FnMut() -> bool) {
        let start = std::time::Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "the recorder stopped responding");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn feed(tx: &mut Producer<[f32; 2]>, range: std::ops::Range<u32>) {
        for i in range {
            let v = (i % 40000) as f32 / 65536.0;
            if tx.is_full() {
                wait(|| !tx.is_full());
            }
            tx.push([v, -v]).unwrap();
        }
    }

    fn read(p: &Path) -> Vec<[f32; 2]> {
        let mut out = vec![];
        let ext = p.extension().unwrap().to_str().unwrap().to_owned();
        decode::decode_bytes(std::fs::read(p).unwrap(), Some(&ext), |_, s| {
            out.extend_from_slice(s.as_chunks::<2>().0);
            true
        })
        .unwrap();
        out
    }

    fn check(samples: &[[f32; 2]], from: u32) {
        for (i, s) in samples.iter().enumerate() {
            let v = ((from + i as u32) % 40000) as f32 / 65536.0;
            assert!((s[0] - v).abs() < 1e-6 && (s[1] + v).abs() < 1e-6, "frame {i}: {s:?} instead of {v}");
        }
    }

    #[test]
    fn wav_and_flac_are_exact() {
        for format in [RecordFormat::Wav, RecordFormat::Flac] {
            let dir = tempfile::tempdir().unwrap();
            let (r, mut tx) = Recorder::start(opts(dir.path(), format)).unwrap();
            feed(&mut tx, 0..150_000);
            let (files, notice) = r.stop().unwrap();
            assert_eq!((files.len(), notice), (1, None));
            let got = read(&files[0].path);
            assert_eq!(got.len(), 150_000);
            check(&got, 0);
            // The WAV is gone after a successful conversion.
            assert_eq!(std::fs::read_dir(dir.path().join("stick")).unwrap().count(), 1);
        }
    }

    #[test]
    fn the_dj_hears_when_flac_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (r, mut tx) = Recorder::start(opts(dir.path(), RecordFormat::Flac)).unwrap();
        feed(&mut tx, 0..9000);
        std::fs::write(r.current_file().unwrap().with_extension("flac"), "in the way").unwrap();
        let (files, notice) = r.stop().unwrap();
        assert!(notice.unwrap().contains("kept as WAV"));
        check(&read(&files[0].path), 0);
    }

    #[test]
    fn a_crash_leaves_a_playable_file() {
        let dir = tempfile::tempdir().unwrap();
        let (r, mut tx) = Recorder::start(opts(dir.path(), RecordFormat::Wav)).unwrap();
        feed(&mut tx, 0..48000 * 5);
        wait(|| r.seconds() >= 4.99);
        // Copied while recording, as if the laptop had died now.
        let copy = dir.path().join("copy.wav");
        std::fs::copy(r.current_file().unwrap(), &copy).unwrap();
        let got = read(&copy);
        assert!(got.len() >= 48000 * 2, "only {} frames", got.len());
        check(&got, 0);
    }

    struct Unplugged(File, u64);
    impl Write for Unplugged {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.1 < b.len() as u64 {
                return Err(io::Error::other("device removed"));
            }
            self.1 -= b.len() as u64;
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    impl Seek for Unplugged {
        fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
            self.0.seek(p)
        }
    }
    impl Target for Unplugged {
        fn sync(&mut self) -> io::Result<()> {
            self.0.sync_data()
        }
    }

    #[test]
    fn unplugging_the_stick_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let open: Open = Box::new(|p| {
            let f = File::create_new(p)?;
            Ok(if p.components().any(|c| c.as_os_str() == "stick") { Box::new(Unplugged(f, 1_900_000)) } else { Box::new(f) })
        });
        let (r, mut tx) = Recorder::start_with(opts(dir.path(), RecordFormat::Wav), open).unwrap();
        feed(&mut tx, 0..48000 * 12);
        wait(|| r.seconds() >= 11.99);
        assert!(r.take_notice().unwrap().contains("laptop"));
        let (files, _) = r.stop().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].start, files[0].start + files[0].frames);
        assert_eq!(files[1].start + files[1].frames, 48000 * 12);
        let first = read(&files[0].path);
        assert!(first.len() as u64 >= files[0].frames);
        check(&first[..files[0].frames as usize], 0);
        check(&read(&files[1].path), files[1].start as u32);
    }
}
