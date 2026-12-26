use crate::decode_bytes;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

pub const CHUNK_FRAMES: usize = 1 << 16;

type Chunk = Box<[[f32; 2]]>;

/// Decoded audio that one thread fills while the audio thread plays it.
///
/// Finished chunks are published through `OnceLock`, so reading is wait-free and
/// a track is playable as soon as its first chunk exists. The whole track stays in
/// memory, which is what makes loops and hot cues instant and lets a deck keep
/// playing after its USB stick is pulled out.
pub struct PcmTrack {
    pub sample_rate: u32,
    chunks: Box<[OnceLock<Chunk>]>,
    /// Real length once decoding is done, `u64::MAX` before.
    total: AtomicU64,
    decoded: AtomicU64,
    estimate: u64,
}

impl PcmTrack {
    fn with_capacity(sample_rate: u32, estimate: u64, capacity: u64) -> Self {
        let n = (capacity as usize).div_ceil(CHUNK_FRAMES).max(1);
        Self {
            sample_rate,
            chunks: (0..n).map(|_| OnceLock::new()).collect(),
            total: AtomicU64::new(u64::MAX),
            decoded: AtomicU64::new(0),
            estimate,
        }
    }

    pub fn from_frames(sample_rate: u32, frames: &[[f32; 2]]) -> Self {
        let t = Self::with_capacity(sample_rate, frames.len() as u64, frames.len() as u64);
        for (slot, c) in t.chunks.iter().zip(frames.chunks(CHUNK_FRAMES)) {
            let _ = slot.set(c.into());
        }
        t.decoded.store(frames.len() as u64, Ordering::Release);
        t.total.store(frames.len() as u64, Ordering::Release);
        t
    }

    /// Silence outside the track and in parts that are not decoded yet.
    #[inline]
    pub fn frame(&self, i: i64) -> [f32; 2] {
        if i < 0 {
            return [0.0; 2];
        }
        let i = i as usize;
        match self.chunks.get(i / CHUNK_FRAMES).and_then(|c| c.get()) {
            Some(c) => c.get(i % CHUNK_FRAMES).copied().unwrap_or([0.0; 2]),
            None => [0.0; 2],
        }
    }

    /// Length in frames; the container's estimate until decoding has finished.
    pub fn len(&self) -> u64 {
        match self.total.load(Ordering::Acquire) {
            u64::MAX => self.estimate,
            n => n,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_complete(&self) -> bool {
        self.total.load(Ordering::Acquire) != u64::MAX
    }

    pub fn decoded(&self) -> u64 {
        self.decoded.load(Ordering::Acquire)
    }

    pub fn duration(&self) -> f64 {
        self.len() as f64 / self.sample_rate as f64
    }
}

/// Cancels the background decode when dropped.
pub struct Loader {
    cancel: Arc<AtomicBool>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Reads `path` into memory, starts decoding on its own thread and returns once the
/// first chunk is playable.
pub fn load_progressive(path: &Path) -> Result<(Arc<PcmTrack>, Loader)> {
    let path: PathBuf = path.into();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let (tx, rx) = mpsc::sync_channel::<Result<Arc<PcmTrack>>>(1);
    std::thread::Builder::new().name("deck-decode".into()).spawn(move || {
        let bytes = match std::fs::read(&path).with_context(|| format!("cannot read {}", path.display())) {
            Ok(b) => b,
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        let file_size = bytes.len() as u64;
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_owned);
        let mut track: Option<Arc<PcmTrack>> = None;
        let mut announced = false;
        let mut pending: Vec<[f32; 2]> = Vec::with_capacity(CHUNK_FRAMES);
        let mut index = 0usize;
        let mut done = 0u64;
        let result = decode_bytes(bytes, ext.as_deref(), |info, samples| {
            let t = track.get_or_insert_with(|| {
                // Without a stated length, assume nothing is denser than 32 kbit/s.
                let guess = file_size * 8 / 32_000 * info.sample_rate as u64;
                let estimate = info.frames.unwrap_or(guess);
                let capacity = info.frames.map_or(guess, |f| f + f / 50) + 10 * info.sample_rate as u64;
                Arc::new(PcmTrack::with_capacity(info.sample_rate, estimate, capacity))
            });
            for f in samples.as_chunks::<2>().0 {
                pending.push(*f);
                if pending.len() == CHUNK_FRAMES {
                    let full = std::mem::replace(&mut pending, Vec::with_capacity(CHUNK_FRAMES));
                    let Some(slot) = t.chunks.get(index) else { return false };
                    let _ = slot.set(full.into_boxed_slice());
                    index += 1;
                    done += CHUNK_FRAMES as u64;
                    t.decoded.store(done, Ordering::Release);
                    if !announced {
                        announced = true;
                        let _ = tx.send(Ok(t.clone()));
                    }
                }
            }
            !stop.load(Ordering::Relaxed)
        });
        match (result, track) {
            (Ok(_), Some(t)) => {
                if !pending.is_empty() && let Some(slot) = t.chunks.get(index) {
                    done += pending.len() as u64;
                    let _ = slot.set(pending.into_boxed_slice());
                }
                t.decoded.store(done, Ordering::Release);
                t.total.store(done, Ordering::Release);
                if !announced {
                    let _ = tx.send(Ok(t));
                }
            }
            (Err(e), _) => {
                let _ = tx.send(Err(e));
            }
            (Ok(_), None) => {
                let _ = tx.send(Err(anyhow::anyhow!("empty file")));
            }
        }
    })?;
    let track = rx.recv().context("the decoder stopped unexpectedly")??;
    Ok((track, Loader { cancel }))
}
