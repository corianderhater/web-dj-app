use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// Calls back with a folder when something inside it changed and has settled.
pub struct FolderWatcher {
    _watcher: RecommendedWatcher,
}

impl FolderWatcher {
    pub fn new(folders: Vec<PathBuf>, on_change: impl Fn(PathBuf) + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if let Ok(e) = e
                && !e.kind.is_access()
            {
                for p in e.paths {
                    let _ = tx.send(p);
                }
            }
        })?;
        for f in &folders {
            // An unreachable folder, such as a cloud drive that is offline, is skipped.
            let _ = watcher.watch(f, RecursiveMode::Recursive);
        }
        std::thread::Builder::new().name("folder-watch".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                // Wait for downloads and unzipping to go quiet before looking.
                let mut touched = vec![first];
                while let Ok(p) = rx.recv_timeout(Duration::from_secs(2)) {
                    touched.push(p);
                }
                for f in &folders {
                    if touched.iter().any(|p| p.starts_with(f)) {
                        on_change(f.clone());
                    }
                }
            }
        })?;
        Ok(Self { _watcher: watcher })
    }
}
