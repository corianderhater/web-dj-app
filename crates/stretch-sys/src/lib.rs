//! Stereo time-stretching with [Signalsmith Stretch](https://signalsmith-audio.co.uk/code/stretch/).
//!
//! The library is header-only C++. It is vendored and bound by hand here, so
//! building needs a C++ compiler but not libclang.

use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn dj_stretch_new(channels: c_int, block: c_int, interval: c_int) -> *mut c_void;
    fn dj_stretch_free(h: *mut c_void);
    fn dj_stretch_reset(h: *mut c_void);
    fn dj_stretch_input_latency(h: *mut c_void) -> c_int;
    fn dj_stretch_output_latency(h: *mut c_void) -> c_int;
    fn dj_stretch_seek(h: *mut c_void, input: *const *const f32, n: c_int, rate: f64);
    fn dj_stretch_process(h: *mut c_void, input: *const *const f32, nin: c_int, output: *const *mut f32, nout: c_int);
}

pub struct Stretch {
    handle: *mut c_void,
}

// SAFETY: the C++ object owns all of its state and has no thread affinity.
unsafe impl Send for Stretch {}

impl Stretch {
    /// `block` and `interval` are in frames. Larger blocks sound smoother and add latency.
    pub fn new(block: usize, interval: usize) -> Self {
        // SAFETY: plain constructor call; the result is checked before use.
        let handle = unsafe { dj_stretch_new(2, block as c_int, interval as c_int) };
        assert!(!handle.is_null(), "out of memory creating the time-stretcher");
        Self { handle }
    }

    pub fn reset(&mut self) {
        // SAFETY: `handle` is valid for the lifetime of `self`, here and below.
        unsafe { dj_stretch_reset(self.handle) }
    }

    pub fn input_latency(&self) -> usize {
        unsafe { dj_stretch_input_latency(self.handle) as usize }
    }

    pub fn output_latency(&self) -> usize {
        unsafe { dj_stretch_output_latency(self.handle) as usize }
    }

    /// Primes the input history without producing output.
    pub fn seek(&mut self, left: &[f32], right: &[f32], rate: f64) {
        assert_eq!(left.len(), right.len());
        let input = [left.as_ptr(), right.as_ptr()];
        unsafe { dj_stretch_seek(self.handle, input.as_ptr(), left.len() as c_int, rate) }
    }

    /// Turns all of `left`/`right` into exactly `out_left.len()` frames.
    pub fn process(&mut self, left: &[f32], right: &[f32], out_left: &mut [f32], out_right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        assert_eq!(out_left.len(), out_right.len());
        let input = [left.as_ptr(), right.as_ptr()];
        let output = [out_left.as_mut_ptr(), out_right.as_mut_ptr()];
        unsafe {
            dj_stretch_process(self.handle, input.as_ptr(), left.len() as c_int, output.as_ptr(), out_left.len() as c_int)
        }
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        unsafe { dj_stretch_free(self.handle) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_pitch_while_changing_speed() {
        let sr = 48000.0;
        let mut s = Stretch::new(4800, 1200);
        let tone: Vec<f32> = (0..96000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / sr).sin() * 0.5).collect();
        let mut out = vec![0.0; 80000];
        let mut out_r = vec![0.0; 80000];
        s.process(&tone, &tone, &mut out, &mut out_r);
        let mid = &out[30000..60000];
        let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = crossings as f32 * sr / mid.len() as f32;
        assert!((hz - 440.0).abs() < 4.0, "pitch moved to {hz}");
    }
}
