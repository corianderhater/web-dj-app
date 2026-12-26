//! Track analysis: tempo, beatgrid, meter, key, waveform and loudness.
//!
//! The file is decoded once. While it streams past, the full-rate signal feeds the
//! waveform and loudness meters, and a mono copy decimated to about 11 kHz is kept
//! for everything rhythmic and harmonic.

mod dsp;
mod key;
mod meter;
mod rhythm;
pub mod synth;
mod waveform;

use anyhow::Result;
use core_model::{Analysis, Grid, GridSection, GridSource, TrackMeta, Waveform};
use std::path::Path;

/// Weight of repeating bars against well-placed hits when choosing the tempo.
const STRUCTURE: f64 = 0.8;
/// How much better than an even cut an odd one has to fit to be shown as certain.
const CLEAR_LEAD: f64 = 1.25;
/// Share of hits on the grid from which a pulse counts as clear.
const CLEAR_PULSE: f64 = 0.2;

fn score((m, t): &(meter::Detected, rhythm::Tempo)) -> f64 {
    t.fit + STRUCTURE * m.structure.max(0.0) as f64
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub min_bpm: f64,
    pub max_bpm: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { min_bpm: 70.0, max_bpm: 180.0 }
    }
}

#[derive(Debug, Clone)]
pub struct Analysed {
    pub hash: String,
    pub duration: f64,
    pub sample_rate: u32,
    pub analysis: Analysis,
    pub waveform: Waveform,
}

/// Content hash used as the cache key, so moved or renamed files are recognised.
pub fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..32].to_string()
}

pub fn analyse_file(path: &Path, opts: Options) -> Result<Analysed> {
    let bytes = std::fs::read(path)?;
    let hash = hash_bytes(&bytes);
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_owned);
    let mut a: Option<Analyser> = None;
    decode::decode_bytes(bytes, ext.as_deref(), |info, s| {
        a.get_or_insert_with(|| Analyser::new(info.sample_rate)).push(s);
        true
    })?;
    let mut r = a.expect("decode_bytes fails on empty audio").finish(opts);
    r.hash = hash;
    Ok(r)
}

/// Reads tags and analyses in one go.
pub fn analyse_with_tags(path: &Path, opts: Options) -> Result<(TrackMeta, Analysed)> {
    let (mut meta, tagged_key) = decode::read_meta(path);
    let mut a = analyse_file(path, opts)?;
    meta.duration = a.duration;
    meta.sample_rate = a.sample_rate;
    // A key written by the label or another tool was often checked by ear.
    a.analysis.key = tagged_key.or(a.analysis.key);
    Ok((meta, a))
}

/// Streaming front end; feed interleaved stereo, then call [`Analyser::finish`].
pub struct Analyser {
    sample_rate: u32,
    frames: u64,
    wave: waveform::WaveformBuilder,
    loud: waveform::Loudness,
    dec: dsp::Decimator,
}

impl Analyser {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            frames: 0,
            wave: waveform::WaveformBuilder::new(sample_rate),
            loud: waveform::Loudness::new(sample_rate),
            dec: dsp::Decimator::new(sample_rate),
        }
    }

    pub fn push(&mut self, stereo: &[f32]) {
        self.frames += stereo.len() as u64 / 2;
        self.wave.push(stereo);
        self.loud.push(stereo);
        self.dec.push(stereo);
    }

    pub fn finish(self, opts: Options) -> Analysed {
        let duration = self.frames as f64 / self.sample_rate as f64;
        let (mono, rate) = self.dec.finish();
        let onsets = rhythm::Onsets::new(&mono, rate);
        let mut grid = Grid::default();
        let (mut meter_confidence, mut drifting) = (0.0, false);
        let harmony = key::Harmony::new(&mono, rate);
        let opening = &mono[..mono.len().min((rate * 40.0) as usize)];
        let loudest = opening.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        let first = opening.iter().position(|x| x.abs() > loudest * 0.05).unwrap_or(0) as f64 / rate;
        let read = |t: rhythm::Tempo| (meter::detect(&onsets, &harmony, first, &t), t);
        let choice = rhythm::tempo_candidates(&onsets, opts)
            .into_iter()
            .map(read)
            .max_by(|a, b| score(a).total_cmp(&score(b)));
        if let Some((mut m, mut t)) = choice {
            if m.meter.beats != 4 {
                // An uneven cut of the bar makes its parts look less alike, which flatters
                // the score. So it also has to match the hits better than an even cut.
                let bar = 60.0 / m.bpm * m.meter.beats as f64;
                let plain = rhythm::plain_readings(&onsets, bar, opts)
                    .into_iter()
                    .map(read)
                    .filter(|(m, _)| m.meter.beats == 4)
                    .max_by(|a, b| a.1.evidence().total_cmp(&b.1.evidence()));
                if let Some(p) = plain {
                    let lead = t.evidence() / p.1.evidence().max(1e-6);
                    if lead < 1.0 {
                        (m, t) = p;
                    }
                    if lead < CLEAR_LEAD {
                        m.confidence = 0.0;
                    }
                }
            }
            // Without a clear pulse the meter is a guess, and the app should ask.
            m.confidence *= ((t.grid / CLEAR_PULSE) as f32).min(1.0).powi(2);
            let before = t.phase;
            rhythm::finish(&mut t, &onsets, &mono, rate);
            m.downbeat += t.phase - before;
            drifting = t.drifting;
            meter_confidence = m.confidence;
            let period = 60.0 / m.bpm;
            // Start the grid on the first downbeat inside the file.
            let bar = period * m.meter.beats as f64;
            let start = m.downbeat - (m.downbeat / bar).floor() * bar;
            grid.sections.push(GridSection { start, bpm: m.bpm, meter: m.meter, phase: 0 });
        }
        let (loudness, peak) = self.loud.finish();
        Analysed {
            hash: String::new(),
            duration,
            sample_rate: self.sample_rate,
            analysis: Analysis {
                grid,
                source: GridSource::Analysed,
                meter_confidence,
                drifting,
                key: key::detect(&mono, rate),
                loudness,
                peak,
            },
            waveform: self.wave.finish(),
        }
    }
}
