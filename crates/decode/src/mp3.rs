//! Where Rekordbox starts counting time in an MP3.
//!
//! Many MP3s begin with an extra frame that holds a Xing/Info tag, and with silence the
//! encoder needed to get going. We skip both. Rekordbox keeps the silence, and it also
//! counts the tag frame as sound unless the tag looks a certain way. Its grids and cues
//! are therefore up to 51 ms later than ours for the same moment in the music.
//!
//! The rule comes from comparing waveforms of 615 MP3s on a real stick; all of them fit.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;

/// Seconds by which Rekordbox's clock is ahead of ours in this file. Zero for anything
/// that is not an MP3.
pub fn rekordbox_lag(path: &Path) -> f64 {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3")) {
        return 0.0;
    }
    let Some(tag) = first_frame(path).and_then(|f| TagFrame::read(&f)) else { return 0.0 };
    let counted = if tag.skipped_by_rekordbox { 0 } else { tag.samples };
    (trimmed(path) + counted) as f64 / tag.sample_rate as f64
}

/// Samples our decoder leaves out at the start.
fn trimmed(path: &Path) -> u32 {
    let Ok(file) = File::open(path) else { return 0 };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    symphonia::default::get_probe()
        .probe(&hint, mss, Default::default(), Default::default())
        .ok()
        .and_then(|f| f.default_track(TrackType::Audio)?.delay)
        .unwrap_or(0)
}

/// The bytes from the first MPEG frame on, after any ID3 tags.
fn first_frame(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut at = 0u64;
    loop {
        let mut h = [0; 10];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut h).ok()?;
        if &h[..3] != b"ID3" {
            break;
        }
        at += 10 + h[6..].iter().fold(0, |n, b| n << 7 | (b & 0x7f) as u64);
    }
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = Vec::new();
    file.take(1 << 16).read_to_end(&mut buf).ok()?;
    let start = buf.windows(4).position(is_layer3)?;
    Some(buf.split_off(start))
}

fn is_layer3(h: &[u8]) -> bool {
    h[0] == 0xff && h[1] & 0xe6 == 0xe2 && h[1] >> 3 & 3 != 1 && !matches!(h[2] >> 4, 0 | 15) && h[2] >> 2 & 3 != 3
}

struct TagFrame {
    sample_rate: u32,
    samples: u32,
    skipped_by_rekordbox: bool,
}

impl TagFrame {
    fn read(f: &[u8]) -> Option<Self> {
        let version = f[1] >> 3 & 3;
        let mono = f[3] >> 6 == 3;
        let (samples, side_info, divide) = match (version, mono) {
            (3, false) => (1152, 32, 1),
            (3, true) => (1152, 17, 1),
            (v, false) => (576, 17, if v == 2 { 2 } else { 4 }),
            (v, true) => (576, 9, if v == 2 { 2 } else { 4 }),
        };
        let sample_rate = [44100, 48000, 32000][(f[2] >> 2 & 3) as usize] / divide;
        let id = 4 + side_info;
        if !matches!(f.get(id..id + 4)?, b"Xing" | b"Info") {
            return None;
        }
        let flags = f.get(id + 7)?;
        let encoder = id + 8 + [(1, 4), (2, 4), (4, 100), (8, 4)].iter().filter(|(bit, _)| flags & bit != 0).map(|(_, n)| n).sum::<usize>();
        let crc = f.get(encoder + 34..encoder + 36)?;
        let intact = crc16(&f[..encoder + 34]) == u16::from_be_bytes([crc[0], crc[1]]);
        // LAME itself always fills this byte with its settings; other programs leave it empty.
        Some(Self { sample_rate, samples, skipped_by_rekordbox: intact && f[encoder + 19] == 0 })
    }
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, b| (0..8).fold(crc ^ *b as u16, |c, _| if c & 1 == 1 { c >> 1 ^ 0xa001 } else { c >> 1 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A silent 44.1 kHz stereo MP3 that starts with a tag frame.
    fn mp3(encoder: &[u8; 9], settings: u8, good_crc: bool) -> Vec<u8> {
        const FRAME: usize = 417;
        let silent = |tag: &[u8]| {
            let mut f = vec![0xff, 0xfb, 0x90, 0x00];
            f.extend([0; 32]);
            f.extend(tag);
            f.resize(FRAME, 0);
            f
        };
        let mut tag = b"Info\0\0\0\x0f".to_vec();
        tag.extend(100u32.to_be_bytes());
        tag.extend([0; 108]);
        tag.extend(encoder);
        tag.extend([0; 10]);
        tag.extend([settings, 0, 0x24, 0x02, 0x40]);
        tag.extend([0; 10]);
        let mut first = silent(&tag);
        let crc = crc16(&first[..190]) ^ u16::from(!good_crc);
        first[190..192].copy_from_slice(&crc.to_be_bytes());
        // An ID3 tag in front, as most files have.
        let mut out = b"ID3\x04\0\0\0\0\x01\x00".to_vec();
        out.extend([0; 128]);
        out.extend(first);
        (0..100).for_each(|_| out.extend(silent(&[])));
        out
    }

    fn lag_in_samples(bytes: &[u8]) -> u32 {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.MP3");
        std::fs::write(&file, bytes).unwrap();
        (rekordbox_lag(&file) * 44100.0).round() as u32
    }

    #[test]
    fn lag_depends_on_who_wrote_the_tag() {
        // 576 samples of encoder delay, 529 of decoder delay and 1152 of tag frame.
        assert_eq!(lag_in_samples(&mp3(b"LAME3.99r", 0x34, true)), 2257);
        assert_eq!(lag_in_samples(&mp3(b"LAME3.99r", 0, true)), 1105);
        assert_eq!(lag_in_samples(&mp3(b"Lavc57.10", 0, true)), 1105);
        assert_eq!(lag_in_samples(&mp3(b"Lame3.100", 0, true)), 0);
        assert_eq!(lag_in_samples(&mp3(b"LAME3.99r", 0x34, false)), 1152);
        assert_eq!(lag_in_samples(&mp3(b"LAME3.99r", 0x34, true)[138 + 417..]), 0, "no tag at all");
        assert_eq!(lag_in_samples(b"not an mp3"), 0);
        assert_eq!(rekordbox_lag(Path::new("a.flac")), 0.0);
    }
}
