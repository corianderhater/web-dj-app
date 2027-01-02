//! The browser version runs in worker threads, which cannot reach the sound card, MIDI
//! or the window. This crate passes requests to the page, as JSON. The other side is
//! `ui/src/web/host.ts`. On other systems the crate is empty.
#![cfg(target_os = "wasi")]

use anyhow::{Result, bail};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    /// Waits for the page's answer, which stays in the worker until `answer` copies it.
    fn call(request: *const u8, len: usize) -> usize;
    fn answer(into: *mut u8);
    fn post(message: *const u8, len: usize);
    fn post_bytes(id: u32, bytes: *const u8, len: usize);
    fn next(timeout_ms: i32) -> usize;
}

/// Asks the page for something and waits. Must not run on the audio thread.
pub fn ask<T: DeserializeOwned>(what: &str, args: impl Serialize) -> Result<T> {
    let request = serde_json::to_vec(&json!({ "what": what, "args": args }))?;
    // SAFETY: the page only reads `request` during the call.
    let len = unsafe { call(request.as_ptr(), request.len()) };
    match serde_json::from_slice::<Value>(&take(len))? {
        Value::Object(mut o) if o.contains_key("error") => bail!("{}", o.remove("error").as_ref().and_then(Value::as_str).unwrap_or("the browser refused")),
        Value::Object(mut o) => Ok(serde_json::from_value(o.remove("ok").unwrap_or_default())?),
        _ => bail!("the browser gave no answer"),
    }
}

/// Tells the page something without waiting.
pub fn tell(message: &impl Serialize) {
    if let Ok(m) = serde_json::to_vec(message) {
        // SAFETY: the bytes are copied before the call returns.
        unsafe { post(m.as_ptr(), m.len()) }
    }
}

/// Answers command `id` with bytes instead of JSON.
pub fn tell_bytes(id: u32, bytes: &[u8]) {
    // SAFETY: as in `tell`.
    unsafe { post_bytes(id, bytes.as_ptr(), bytes.len()) }
}

/// Waits for the next message from the page. Only one thread may do this.
pub fn receive() -> Vec<u8> {
    // SAFETY: plain call; -1 waits without a limit.
    take(unsafe { next(-1) })
}

fn take(len: usize) -> Vec<u8> {
    let mut v = vec![0; len];
    // SAFETY: the worker writes exactly the length it announced to this thread.
    unsafe { answer(v.as_mut_ptr()) };
    v
}
