//! What the page's audio threads call. They run on the memory of the app but were not
//! started by it, so they need a stack and thread-local storage of their own first.

use std::alloc::{Layout, alloc_zeroed};
use std::cell::UnsafeCell;

const STACK: usize = 1 << 20;
/// Browsers render 128 frames at a time, and may be allowed to choose more one day.
const MOST: usize = 4096;

struct Buffer(UnsafeCell<[[f32; 2]; MOST]>);
// SAFETY: each buffer belongs to one audio thread; see the functions below.
unsafe impl Sync for Buffer {}

static MAIN: Buffer = Buffer(UnsafeCell::new([[0.0; 2]; MOST]));
static PHONES: Buffer = Buffer(UnsafeCell::new([[0.0; 2]; MOST]));
static CUE: Buffer = Buffer(UnsafeCell::new([[0.0; 2]; MOST]));

/// Memory for one audio thread: `tls` bytes for `__wasm_init_tls`, then the stack, which
/// grows down from the end. Returns the start; the end is `tls + STACK` further on.
pub fn thread_memory(tls: usize) -> (usize, usize) {
    let size = tls.next_multiple_of(64) + STACK;
    let layout = Layout::from_size_align(size, 64).expect("a small, aligned block");
    // SAFETY: the size is not zero. The block is kept for as long as the page lives.
    let at = unsafe { alloc_zeroed(layout) } as usize;
    assert!(at != 0, "out of memory");
    (at, at + size)
}

/// Renders the main mix and the headphones. Returns where the main mix is; see `phones`.
#[unsafe(no_mangle)]
pub extern "C" fn render_main(frames: usize, load: f32, latency_ms: f32) -> *const [f32; 2] {
    let n = frames.min(MOST);
    // SAFETY: only the page's main audio thread calls this, one call at a time.
    let (main, phones) = unsafe { (&mut *MAIN.0.get(), &mut *PHONES.0.get()) };
    let (main, phones) = (&mut main[..n], &mut phones[..n]);
    engine::output::render_main(main, phones, load, latency_ms);
    main.as_ptr()
}

/// The headphones that the last `render_main` made.
#[unsafe(no_mangle)]
pub extern "C" fn phones() -> *const [f32; 2] {
    PHONES.0.get().cast()
}

/// Renders for a second device, on its own clock.
#[unsafe(no_mangle)]
pub extern "C" fn render_cue(frames: usize) -> *const [f32; 2] {
    // SAFETY: only the page's headphone audio thread calls this, one call at a time.
    let out = unsafe { &mut *CUE.0.get() };
    let out = &mut out[..frames.min(MOST)];
    engine::output::render_cue(out);
    out.as_ptr()
}
