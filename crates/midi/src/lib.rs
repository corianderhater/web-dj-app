//! MIDI controllers: ports, mapping files, MIDI learn and Mixxx mapping import.

#[cfg_attr(target_os = "wasi", path = "link_web.rs")]
mod link;
mod mapping;
mod mixxx;
mod ports;

#[cfg(target_os = "wasi")]
pub use link::{plugged, receive};
pub use mapping::{Binding, Input, Led, Mapper, Mapping, Mode, Trigger, parse_message};
pub use mixxx::import_mixxx;
pub use ports::{Handler, Midi, PortInfo};
