//! Deterministic test tracks with a known grid. Used by tests and by `bench`.

use core_model::Meter;

#[derive(Debug, Clone)]
pub struct Spec {
    pub bpm: f64,
    pub meter: Meter,
    /// Time of the first downbeat in seconds.
    pub start: f64,
    pub seconds: f64,
    pub sample_rate: u32,
    /// Kick on every pulse instead of only on group accents.
    pub four_floor: bool,
    /// If not empty, kicks on these sixteenths of a 4/4 bar replace the usual drums.
    pub kicks: &'static [u8],
    /// MIDI note of the minor tonic.
    pub tonic: u8,
}

impl Spec {
    pub fn new(bpm: f64, meter: Meter) -> Self {
        Self { bpm, meter, start: 0.4, seconds: 90.0, sample_rate: 44100, four_floor: false, kicks: &[], tonic: 45 }
    }
}

struct Rng(u32);
impl Rng {
    fn noise(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Renders drums, a bass line that changes per bar, and a soft chord.
pub fn render(s: &Spec) -> Vec<[f32; 2]> {
    let sr = s.sample_rate as f64;
    let n = (s.seconds * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut rng = Rng(0x1234_5678);
    let pulse = 60.0 / s.bpm;
    let beats = s.meter.beats as usize;
    let mut add = |t: f64, len: f64, f: &mut dyn FnMut(f64) -> f32| {
        let a = (t * sr).round() as usize;
        for i in 0..(len * sr) as usize {
            if let Some(x) = out.get_mut(a + i) {
                *x += f(i as f64 / sr);
            }
        }
    };
    let tau = std::f64::consts::TAU;
    let hz = |note: f64| 440.0 * 2f64.powf((note - 69.0) / 12.0);
    let bars = ((s.seconds - s.start) / (pulse * beats as f64)) as usize;
    for bar in 0..bars {
        let bar_t = s.start + bar as f64 * pulse * beats as f64;
        let section = bar / 8 % 4;
        let root = s.tonic as f64 + [0.0, 0.0, -4.0, -2.0][bar % 4];
        if !s.kicks.is_empty() {
            for &k in s.kicks {
                let g = if k == 0 { 0.8 } else { 0.55 };
                add(bar_t + k as f64 * pulse / 4.0, 0.15, &mut |x| {
                    let phase = tau * (50.0 * x + 110.0 / 30.0 * (1.0 - (-30.0 * x).exp()));
                    (phase.sin() * (-16.0 * x).exp()) as f32 * g
                });
            }
            add(bar_t + 2.0 * pulse, 0.12, &mut |x| rng.noise() * (-28.0 * x).exp() as f32 * 0.4);
        }
        for beat in 0..if s.kicks.is_empty() { beats } else { 0 } {
            let t = bar_t + beat as f64 * pulse;
            let accent = s.meter.is_accent(beat as u32) && (beat == 0 || !s.meter.grouping.is_empty());
            let kick = s.four_floor || accent || (s.meter.grouping.is_empty() && beats >= 4 && beat == beats / 2);
            if kick && section != 3 {
                let g = if beat == 0 { 0.8 } else { 0.62 };
                add(t, 0.18, &mut |x| {
                    let phase = tau * (50.0 * x + 110.0 / 30.0 * (1.0 - (-30.0 * x).exp()));
                    (phase.sin() * (-14.0 * x).exp()) as f32 * g
                });
            }
            let snare = if s.meter.grouping.is_empty() {
                if beats == 3 { beat > 0 } else { beat % 2 == 1 }
            } else {
                accent && beat != 0
            };
            if snare && section != 0 {
                add(t, 0.12, &mut |x| rng.noise() * (-28.0 * x).exp() as f32 * 0.28);
            }
            for half in 0..2 {
                let g = if half == 0 { 0.10 } else { 0.06 };
                add(t + half as f64 * pulse / 2.0, 0.03, &mut |x| rng.noise() * (-110.0 * x).exp() as f32 * g);
            }
            if beat == 0 || accent {
                let f = hz(root - if beat == 0 { 0.0 } else { -7.0 });
                add(t, pulse * 1.2, &mut |x| {
                    ((tau * f * x).sin() + 0.4 * (tau * 2.0 * f * x).sin()) as f32 * (-3.0 * x).exp() as f32 * 0.22
                });
            }
        }
        if section > 0 {
            for iv in [12.0, 15.0, 19.0] {
                let f = hz(root + iv);
                let len = pulse * beats as f64;
                add(bar_t, len, &mut |x| {
                    (tau * f * x).sin() as f32 * 0.05 * ((x * 30.0).min(1.0) * ((len - x) * 30.0).min(1.0)) as f32
                });
            }
        }
    }
    out.iter().map(|&x| { let v = (x * 0.9).clamp(-1.0, 1.0); [v, v] }).collect()
}

/// Renders and writes a 16-bit WAV without needing an encoder dependency.
pub fn write_wav(path: &std::path::Path, s: &Spec) -> std::io::Result<()> {
    let frames = render(s);
    let data = frames.len() as u32 * 4;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    b.extend(s.sample_rate.to_le_bytes());
    b.extend((s.sample_rate * 4).to_le_bytes());
    b.extend(b"\x04\0\x10\0data");
    b.extend(data.to_le_bytes());
    for f in frames {
        for v in f {
            b.extend(((v * 32767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, b)
}
