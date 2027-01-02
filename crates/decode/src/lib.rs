//! Audio decoding: whole files for analysis, progressive decoding for decks.

mod mp3;
mod pcm;
mod tags;

pub use mp3::rekordbox_lag;
pub use pcm::{CHUNK_FRAMES, Loader, PcmTrack, load_progressive};
pub use tags::{artwork, copy_tags, read_meta};

use anyhow::{Context, Result, bail};
use std::io::Cursor;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::{MediaSource, MediaSourceStream};

pub const EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "mp4", "flac", "wav", "wave", "aif", "aiff", "aifc", "ogg", "oga"];

pub fn is_audio_file(path: &Path) -> bool {
    // macOS leaves "._name.mp3" resource forks on FAT sticks; they are not audio.
    let hidden = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("._"));
    !hidden
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

#[derive(Debug, Clone, Copy)]
pub struct AudioInfo {
    pub sample_rate: u32,
    /// Playable frames as stated by the container. Can be missing or slightly off.
    pub frames: Option<u64>,
}

/// Decodes a whole file held in memory. `sink` receives interleaved stereo and
/// returns `false` to stop early. Returns the number of frames delivered.
pub fn decode_bytes<B>(
    bytes: B,
    extension: Option<&str>,
    sink: impl FnMut(AudioInfo, &[f32]) -> bool,
) -> Result<u64>
where
    B: AsRef<[u8]> + Send + Sync + 'static,
{
    decode(Box::new(Cursor::new(bytes)), extension, sink)
}

/// Like [`decode_bytes`], but reads the file bit by bit, for files too long for memory.
pub fn decode_file(path: &Path, extension: Option<&str>, sink: impl FnMut(AudioInfo, &[f32]) -> bool) -> Result<u64> {
    decode(Box::new(std::fs::File::open(path)?), extension, sink)
}

fn decode(
    source: Box<dyn MediaSource>,
    extension: Option<&str>,
    mut sink: impl FnMut(AudioInfo, &[f32]) -> bool,
) -> Result<u64> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(e) = extension {
        hint.with_extension(e);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, Default::default(), Default::default())
        .context("unrecognised audio format")?;
    let track = format.default_track(TrackType::Audio).context("no audio track")?;
    let track_id = track.id;
    let frames = track.num_frames;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).context("unknown codec")?.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .context("unsupported codec")?;

    let mut raw: Vec<f32> = Vec::new();
    let mut stereo: Vec<f32> = Vec::new();
    let mut info: Option<AudioInfo> = None;
    let mut delivered = 0u64;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // A truncated file still plays up to the point where it was cut.
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::DecodeError(_)) => continue,
            Err(Error::ResetRequired) => break,
            Err(e) if delivered == 0 => return Err(e.into()),
            Err(_) => break,
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let channels = buf.spec().channels().count();
                let rate = buf.spec().rate();
                if channels == 0 || rate == 0 {
                    continue;
                }
                let i = *info.get_or_insert(AudioInfo { sample_rate: rate, frames });
                if i.sample_rate != rate {
                    bail!("sample rate changes inside the file");
                }
                buf.copy_to_vec_interleaved(&mut raw);
                to_stereo(&raw, channels, &mut stereo);
            }
            // Keep the timeline intact: a broken packet becomes silence of the same length.
            Err(Error::DecodeError(_)) => {
                stereo.clear();
                stereo.resize(packet.dur.get() as usize * 2, 0.0);
            }
            Err(e) if delivered == 0 => return Err(e.into()),
            Err(_) => break,
        }
        let Some(i) = info else { continue };
        delivered += stereo.len() as u64 / 2;
        if !stereo.is_empty() && !sink(i, &stereo) {
            break;
        }
    }
    if delivered == 0 {
        bail!("the file contains no decodable audio");
    }
    Ok(delivered)
}

fn to_stereo(raw: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    match channels {
        1 => out.extend(raw.iter().flat_map(|&s| [s, s])),
        2 => out.extend_from_slice(raw),
        // Surround files: front left and right carry the mix.
        n => out.extend(raw.chunks_exact(n).flat_map(|f| [f[0], f[1]])),
    }
}
