//! The real-time engine: decks, sync, effects, mixer, recording and audio output.
//!
//! [`Engine::render`] runs on the audio thread. It never allocates, locks or does
//! I/O. Commands arrive through a lock-free queue, positions and levels leave
//! through atomics ([`Shared`]), and anything that has to be freed is sent back to a
//! normal thread. Without a sound card the engine can be driven directly, which is
//! how the tests check timing to the sample.

mod clock;
mod command;
mod deck;
mod dsp;
mod fx;
mod mixer;
pub mod output;
pub mod record;
mod shared;

pub use command::{Command, DeckId, EqBand, FxKind, Side, SyncMode};
pub use fx::{FX_PARAMS, FX_UNITS};
pub use mixer::{Engine, EngineHandle, new_engine};
pub use shared::{ClockState, DeckState, Shared};

/// The most decks there can be. All exist from the start, because the audio thread cannot
/// make new ones; one without a track costs next to nothing.
pub const DECKS: usize = 16;
/// Audio is rendered in pieces of at most this many frames.
pub const BLOCK: usize = 128;
