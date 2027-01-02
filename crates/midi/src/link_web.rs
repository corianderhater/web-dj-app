//! One connected controller, through the page's Web MIDI. The page says what is plugged
//! in with [`plugged`] and passes on every message with [`receive`].

use anyhow::Result;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

type OnMessage = Arc<Mutex<dyn FnMut(&[u8]) + Send>>;

static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static OPEN: LazyLock<Mutex<HashMap<String, OnMessage>>> = LazyLock::new(Default::default);

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn plugged(names: Vec<String>) {
    *lock(&NAMES) = names;
}

pub fn receive(name: &str, msg: &[u8]) {
    // The list is free again before the message acts.
    let to = lock(&OPEN).get(name).cloned();
    if let Some(f) = to {
        lock(&f)(msg);
    }
}

pub fn names() -> Result<Vec<String>> {
    Ok(lock(&NAMES).clone())
}

pub struct Link {
    name: String,
}

impl Link {
    pub fn open(name: &str, on_message: impl FnMut(&[u8]) + Send + 'static) -> Result<Self> {
        lock(&OPEN).insert(name.into(), Arc::new(Mutex::new(on_message)));
        Ok(Self { name: name.into() })
    }

    pub fn send(&mut self, msg: &[u8]) {
        web_host::tell(&json!({ "type": "midi", "port": self.name, "bytes": msg }));
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        lock(&OPEN).remove(&self.name);
    }
}
