//! Types shared by every part of the app. No I/O and no platform code, so the
//! same crate builds natively and for WebAssembly.

pub mod grid;
pub mod key;
pub mod track;

pub use grid::{BarPos, CompiledGrid, Grid, GridSection, Meter, Ratio, next_shared_downbeat};
pub use key::Key;
pub use track::*;
