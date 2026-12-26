//! Draws both decks' scrolling waveforms with meter-aware beatgrids, and between them a
//! ruler that marks the next downbeats the two tracks share.
//!
//! [`scene`] decides what goes where and runs anywhere; `gpu` puts it on a canvas with
//! WebGPU, or WebGL 2 where that is missing.

pub mod scene;

#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(target_arch = "wasm32")]
pub use gpu::View;
