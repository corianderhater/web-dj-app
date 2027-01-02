//! Sound output. `native` talks to the sound card through cpal, `web` to the browser. The
//! headphone cue can use channels 3/4 of the main device or a second device with its own
//! clock.

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(target_os = "wasi")]
mod web;

#[cfg(not(target_os = "wasi"))]
pub use native::{AudioOutput, devices};
#[cfg(target_os = "wasi")]
pub use web::{AudioOutput, devices, lost, render_cue, render_main};

use crate::dsp::cubic;
use rtrb::Consumer;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputStatus {
    pub main: String,
    pub cue: Option<String>,
    pub sample_rate: u32,
    pub buffer: Option<u32>,
}

/// Reads the headphone mix on another device's clock.
///
/// Two sound cards never run at exactly the same rate. The reader watches how full the
/// queue between them is and resamples by a tiny amount to hold it steady.
pub(crate) struct DriftReader {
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
    pub fn new(rx: Consumer<[f32; 2]>, rate_in: u32, rate_out: u32, buffer: u32) -> Self {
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
    pub fn begin(&mut self, frames: usize) -> bool {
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
    pub fn next(&mut self) -> [f32; 2] {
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
    use rtrb::RingBuffer;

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
