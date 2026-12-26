//! The real-time engine: decks, sync, effects, mixer, recording and audio output.
//!
//! [`Engine::render`] runs on the audio thread. It never allocates, locks or does
//! I/O. Commands arrive through a lock-free queue, positions and levels leave
//! through atomics ([`Shared`]), and anything that has to be freed is sent back to a
//! normal thread. Without a sound card the engine can be driven directly, which is
//! how the tests check timing to the sample.

mod command;
mod deck;
mod dsp;
mod fx;
mod mixer;
pub mod output;
pub mod record;
mod shared;

pub use command::{Command, DeckId, EqBand, FxKind, SyncMode};
pub use mixer::{Engine, EngineHandle, new_engine};
pub use shared::{DeckState, Shared};

pub const DECKS: usize = 2;
/// Audio is rendered in pieces of at most this many frames.
pub const BLOCK: usize = 128;
