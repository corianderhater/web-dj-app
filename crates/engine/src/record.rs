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
    /// Take the tap out of the engine first so the queue can run empty.
    pub fn stop(mut self) -> Result<Vec<RecordedFile>> {
        self.state.stop.store(true, Release);
        let t = self.thread.take().expect("stop runs once");
        t.join().map_err(|_| anyhow::anyhow!("the recorder crashed"))?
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

/// Feeds a WAV file to the FLAC encoder piece by piece.
struct WavSource {
    wav: hound::WavReader<io::BufReader<File>>,
    buf: Vec<i32>,
}

impl flacenc::source::Source for WavSource {
    fn channels(&self) -> usize {
        self.wav.spec().channels as usize
    }
    fn bits_per_sample(&self) -> usize {
        self.wav.spec().bits_per_sample as usize
    }
    fn sample_rate(&self) -> usize {
        self.wav.spec().sample_rate as usize
    }
    fn read_samples<F: flacenc::source::Fill>(
        &mut self,
        block: usize,
        dest: &mut F,
    ) -> Result<usize, flacenc::error::SourceError> {
        let ch = self.channels();
        self.buf.clear();
        for s in self.wav.samples::<i32>().take(block * ch) {
            self.buf.push(s.map_err(|_| flacenc::error::SourceError::by_reason(flacenc::error::SourceErrorReason::IO(None)))?);
        }
        dest.fill_interleaved(&self.buf)?;
        Ok(self.buf.len() / ch)
    }
    fn len_hint(&self) -> Option<usize> {
        Some(self.wav.duration() as usize)
    }
}

/// Converts and then removes the WAV, but only after the FLAC decoded to full length.
fn to_flac(wav: &Path) -> Result<PathBuf> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let reader = hound::WavReader::open(wav)?;
    let frames = reader.duration() as u64;
    ensure!(frames > 0, "the recording is empty");
    let config = flacenc::config::Encoder::default().into_verified().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let block = config.block_size;
    let stream = flacenc::encode_with_fixed_block_size(&config, WavSource { wav: reader, buf: Vec::new() }, block)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let out = wav.with_extension("flac");
    ensure!(!out.exists(), "{} already exists", out.display());
    let part = wav.with_extension("flac.part");
    std::fs::write(&part, sink.as_slice())?;
    let mut decoded = 0u64;
    let check = decode::decode_bytes(std::fs::read(&part)?, Some("flac"), |_, s| {
        decoded += s.len() as u64 / 2;
        true
    });
    if check.is_err() || decoded != frames {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("the converted file did not verify");
    }
    std::fs::rename(&part, &out)?;
    std::fs::remove_file(wav)?;
    Ok(out)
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
            let files = r.stop().unwrap();
            assert_eq!(files.len(), 1);
            let got = read(&files[0].path);
            assert_eq!(got.len(), 150_000);
            check(&got, 0);
            // The WAV is gone after a successful conversion.
            assert_eq!(std::fs::read_dir(dir.path().join("stick")).unwrap().count(), 1);
        }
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
        let files = r.stop().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].start, files[0].start + files[0].frames);
        assert_eq!(files[1].start + files[1].frames, 48000 * 12);
        let first = read(&files[0].path);
        assert!(first.len() as u64 >= files[0].frames);
        check(&first[..files[0].frames as usize], 0);
        check(&read(&files[1].path), files[1].start as u32);
    }
}
