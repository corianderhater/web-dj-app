use crate::{Grid, Key};
use serde::{Deserialize, Serialize};

/// Waveform columns per second. Matches the resolution Rekordbox uses.
pub const WAVEFORM_RATE: f64 = 150.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: u16,
    pub track_number: u32,
    pub comment: String,
    pub duration: f64,
    pub sample_rate: u32,
    pub bitrate: u32,
    pub bit_depth: u16,
    pub file_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridSource {
    /// Our analyser.
    Analysed,
    /// Read from Rekordbox.
    Rekordbox,
    /// Edited by hand; never overwritten by re-analysis.
    User,
}

/// Everything the analyser, or an imported library, knows about a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub grid: Grid,
    pub source: GridSource,
    /// 0..1. Low values mean the app fell back to 4/4 and should offer the meter picker.
    pub meter_confidence: f32,
    /// Set when one constant tempo does not fit the track well.
    pub drifting: bool,
    pub key: Option<Key>,
    /// Integrated loudness in LUFS, `None` for silence.
    pub loudness: Option<f32>,
    pub peak: f32,
}

/// Three peak bands per column: low, mid, high, each 0..=255.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Waveform {
    pub columns: Vec<[u8; 3]>,
}

impl Waveform {
    /// Moves the picture later by `seconds`, or earlier if negative.
    pub fn shift(&mut self, seconds: f64) {
        let n = (seconds * WAVEFORM_RATE).round() as i64;
        if n >= 0 {
            self.columns.splice(..0, std::iter::repeat_n([0; 3], n as usize));
        } else {
            self.columns.drain(..(n.unsigned_abs() as usize).min(self.columns.len()));
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.columns.as_flattened().to_vec()
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self { columns: bytes.as_chunks::<3>().0.to_vec() }
    }

    /// One height per column for a small, single-coloured picture of the whole track.
    /// Averages, because the peaks of modern music would draw a solid block.
    pub fn outline(&self, n: usize) -> Vec<u8> {
        let len = self.columns.len();
        if len == 0 || n == 0 {
            return vec![0; n];
        }
        let mean: Vec<f32> = (0..n)
            .map(|i| {
                let a = (i * len / n).min(len - 1);
                let part = &self.columns[a..((i + 1) * len / n).clamp(a + 1, len)];
                part.iter().map(|c| c[0].max(c[1]).max(c[2]) as f32).sum::<f32>() / part.len() as f32
            })
            .collect();
        let top = mean.iter().copied().fold(1.0, f32::max);
        mean.iter().map(|v| (v / top * 255.0).round() as u8).collect()
    }

    /// Peak-reduces to `n` columns, for overviews.
    pub fn resample(&self, n: usize) -> Vec<[u8; 3]> {
        let len = self.columns.len();
        if len == 0 {
            return vec![[0; 3]; n];
        }
        (0..n)
            .map(|i| {
                let a = i * len / n;
                let b = ((i + 1) * len / n).clamp(a + 1, len.max(a + 1)).min(len);
                self.columns[a.min(len - 1)..b.max(a.min(len - 1) + 1)].iter().fold([0; 3], |m, c| {
                    [m[0].max(c[0]), m[1].max(c[1]), m[2].max(c[2])]
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CueKind {
    /// Hot cue pad, 0-based.
    Hot(u8),
    Memory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub kind: CueKind,
    /// Seconds.
    pub time: f64,
    /// End time in seconds if this cue is a loop.
    pub loop_end: Option<f64>,
    #[serde(default)]
    pub label: String,
    pub color: [u8; 3],
}

pub const HOT_CUE_COLORS: [[u8; 3]; 8] = [
    [0x3d, 0xd6, 0x8c], [0xff, 0x8a, 0x3d], [0x4f, 0xa8, 0xff], [0xff, 0xd2, 0x3f],
    [0xe0, 0x5c, 0xff], [0x2f, 0xd9, 0xd9], [0xff, 0x5a, 0x6e], [0xb4, 0xe0, 0x4a],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_fits_any_width() {
        let w = Waveform { columns: vec![[10, 0, 0], [30, 5, 0], [0, 100, 20], [0, 0, 60]] };
        assert_eq!(w.outline(2), [64, 255]);
        assert_eq!(w.outline(8).len(), 8);
        assert_eq!(Waveform::default().outline(3), [0, 0, 0]);
        assert_eq!(Waveform { columns: vec![[0; 3]; 5] }.outline(2), [0, 0]);
    }
}
