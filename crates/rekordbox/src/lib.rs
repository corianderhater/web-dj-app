//! Reading Rekordbox USB exports: `export.pdb`, OneLibrary and ANLZ files.

mod anlz;
pub mod onelib;
mod pdb;
pub mod sqlcipher;

pub use anlz::{AnlzData, read_anlz};
pub use onelib::open_database;

use anyhow::{Result, bail};
use core_model::Key;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RbTrack {
    pub id: u32,
    /// Path on the stick, starting with `/Contents/`.
    pub path: String,
    /// ANLZ path on the stick, as stored in the library.
    pub analysis_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub comment: String,
    pub key: Option<Key>,
    pub bpm: f64,
    pub duration: f64,
    pub year: u16,
    pub track_number: u32,
    pub sample_rate: u32,
    pub bitrate: u32,
    pub bit_depth: u16,
    pub file_size: u64,
}

impl RbTrack {
    pub fn audio_path(&self, root: &Path) -> PathBuf {
        on_device(root, &self.path)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RbPlaylist {
    /// Folder names and the playlist name, outermost first.
    pub path: Vec<String>,
    pub tracks: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    DeviceLibrary,
    OneLibrary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RbLibrary {
    pub kind: LibraryKind,
    pub tracks: Vec<RbTrack>,
    pub playlists: Vec<RbPlaylist>,
}

pub fn pdb_path(root: &Path) -> PathBuf {
    root.join("PIONEER").join("rekordbox").join("export.pdb")
}

pub fn onelib_path(root: &Path) -> PathBuf {
    root.join("PIONEER").join("rekordbox").join("exportLibrary.db")
}

/// Joins a device path such as `/Contents/A/B.mp3` onto the stick's root. Paths that
/// try to climb out of the stick are flattened, since the library file is untrusted.
pub fn on_device(root: &Path, device_path: &str) -> PathBuf {
    device_path
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".." && *p != "." && !p.contains(':'))
        .fold(root.to_path_buf(), |acc, p| acc.join(p))
}

/// Reads the library on a stick. The older Device Library is preferred because every
/// Rekordbox version still writes it; OneLibrary is used when it is missing or broken.
pub fn read_device(root: &Path) -> Result<RbLibrary> {
    let (pdb, one) = (pdb_path(root), onelib_path(root));
    if pdb.exists() {
        match pdb::read(root) {
            Err(e) if one.exists() => onelib::read(&one).map_err(|o| e.context(format!("OneLibrary also failed: {o}"))),
            r => r,
        }
    } else if one.exists() {
        onelib::read(&one)
    } else {
        bail!("no Rekordbox library in {}", root.display())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Device {
    /// Stays the same when the stick gets another drive letter.
    pub id: String,
    pub root: PathBuf,
    pub name: String,
    pub file_system: String,
    pub free: u64,
    pub total: u64,
    pub removable: bool,
    pub has_library: bool,
}

/// The folders that the user has opened in the browser.
#[cfg(target_os = "wasi")]
pub fn find_devices() -> Vec<Device> {
    let sticks = std::fs::read_dir("/sticks").into_iter().flatten().flatten();
    sticks
        .map(|e| {
            let root = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            Device {
                id: format!("web-{name}"),
                has_library: pdb_path(&root).exists() || onelib_path(&root).exists(),
                root,
                name,
                // Browsers tell neither the format nor the size.
                file_system: String::new(),
                free: 0,
                total: 0,
                removable: true,
            }
        })
        .collect()
}

/// Mounted volumes that are removable or hold a Rekordbox library.
#[cfg(not(target_os = "wasi"))]
pub fn find_devices() -> Vec<Device> {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else { return vec![] };
    disks
        .iter()
        .filter(|d| !is_cloud_drive(&d.name().to_string_lossy()))
        .map(|d| Device {
            id: match d.id() {
                Some(id) => format!("{id:x}"),
                None => format!("{}-{}", d.name().to_string_lossy(), d.total_space()),
            },
            root: d.mount_point().to_path_buf(),
            name: d.name().to_string_lossy().into_owned(),
            file_system: d.file_system().to_string_lossy().into_owned(),
            free: d.available_space(),
            total: d.total_space(),
            removable: d.is_removable(),
            has_library: pdb_path(d.mount_point()).exists() || onelib_path(d.mount_point()).exists(),
        })
        .filter(|d| d.removable || d.has_library)
        .collect()
}

#[cfg(not(target_os = "wasi"))]
/// Cloud drives pose as USB sticks. Playlists and recordings do not belong there, and
/// asking them for files every few seconds would keep them busy.
fn is_cloud_drive(volume: &str) -> bool {
    ["pcloud", "google drive", "onedrive", "dropbox", "icloud"].iter().any(|n| volume.to_lowercase().starts_with(n))
}

/// Browsers do not tell how much room a disk has.
#[cfg(target_os = "wasi")]
pub fn free_space(_: &Path) -> Option<u64> {
    None
}

/// Free bytes on the disk that holds `path`.
#[cfg(not(target_os = "wasi"))]
pub fn free_space(path: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    let best = disks.iter().filter(|d| path.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len());
    best.map(|d| d.available_space())
}
