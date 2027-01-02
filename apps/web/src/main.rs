//! The app as a web page. `npm run build:web` compiles this for wasm32-wasip1-threads;
//! `ui/src/web` provides the threads, the disk, sound and MIDI around it. For other
//! systems there is only a stub, so that the workspace builds everywhere.

#[cfg(target_os = "wasi")]
mod audio;
#[cfg(target_os = "wasi")]
mod commands;

#[cfg(target_os = "wasi")]
fn main() -> anyhow::Result<()> {
    commands::run()
}

#[cfg(not(target_os = "wasi"))]
fn main() {
    eprintln!("This program runs in a browser. Build it with: npm run build:web");
}
