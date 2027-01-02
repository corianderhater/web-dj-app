//! OneLibrary (`exportLibrary.db`), the newer library Rekordbox puts on a stick.
//!
//! Schema and passphrase come from rbox (GPL-3.0), https://github.com/dylanljones/rbox.

use crate::{LibraryKind, RbLibrary, RbPlaylist, RbTrack, sqlcipher};
use anyhow::{Context, Result, ensure};
use core_model::Key;
use rusqlite::{Connection, ffi};
use std::collections::HashMap;
use std::path::Path;

const SCHEMA: &str = include_str!("onelib_schema.sql");
const OBFUSCATED_KEY: &[u8] = b"s9heeos5l958941bs7dr{cll1fm7rzunc4usccy916kn85wf{75j6p9gosrszrmt";

/// Rekordbox's schema references columns that do not exist (`image`.`id`), so SQLite
/// rejects every insert while it enforces foreign keys.
const NO_FOREIGN_KEYS: &str = "PRAGMA foreign_keys=OFF;";

fn passphrase() -> Vec<u8> {
    OBFUSCATED_KEY.iter().map(|b| b - 1).collect()
}

/// WASI has no folder for temporary files of its own; the browser version provides /tmp.
fn temp_dir() -> std::io::Result<tempfile::TempDir> {
    if cfg!(target_os = "wasi") { tempfile::tempdir_in("/tmp") } else { tempfile::tempdir() }
}

/// Opens an SQLite file. Browsers have no file locks; there the app makes sure that a file
/// is open only once.
pub fn open_database(path: &Path) -> rusqlite::Result<Connection> {
    #[cfg(target_os = "wasi")]
    return Connection::open_with_flags_and_vfs(path, Default::default(), "unix-none");
    #[cfg(not(target_os = "wasi"))]
    Connection::open(path)
}

/// A decrypted working copy. Changes reach the stick only through [`OneLib::save`].
pub struct OneLib {
    pub conn: Connection,
    dir: tempfile::TempDir,
}

impl OneLib {
    pub fn create() -> Result<Self> {
        let dir = temp_dir()?;
        let conn = open_database(&dir.path().join("plain.db"))?;
        let mut reserve = sqlcipher::RESERVE as std::ffi::c_int;
        // SAFETY: the handle is open, and this file control reads and writes one int.
        let rc = unsafe {
            ffi::sqlite3_file_control(
                conn.handle(),
                c"main".as_ptr(),
                ffi::SQLITE_FCNTL_RESERVE_BYTES,
                (&raw mut reserve).cast(),
            )
        };
        ensure!(rc == ffi::SQLITE_OK, "could not prepare the library file");
        conn.execute_batch(&format!("PRAGMA page_size={}; PRAGMA journal_mode=DELETE;", sqlcipher::PAGE))?;
        conn.execute_batch(NO_FOREIGN_KEYS)?;
        conn.execute_batch("BEGIN;")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch("COMMIT;")?;
        Ok(Self { conn, dir })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        let plain = sqlcipher::decrypt(&file, &passphrase())?;
        let dir = temp_dir()?;
        let copy = dir.path().join("plain.db");
        std::fs::write(&copy, plain)?;
        let conn = open_database(&copy)?;
        conn.execute_batch(NO_FOREIGN_KEYS)?;
        Ok(Self { conn, dir })
    }

    /// Encrypts and replaces the file on the stick in one step.
    pub fn save(self, path: &Path) -> Result<()> {
        self.conn.execute_batch("VACUUM;")?;
        self.conn.close().map_err(|(_, e)| e)?;
        let plain = std::fs::read(self.dir.path().join("plain.db"))?;
        let part = path.with_extension("db.part");
        std::fs::write(&part, sqlcipher::encrypt(&plain, &passphrase())?)?;
        std::fs::rename(&part, path)?;
        Ok(())
    }
}

pub fn read(path: &Path) -> Result<RbLibrary> {
    let lib = OneLib::open(path)?;
    let c = &lib.conn;
    let tracks = c
        .prepare(
            "SELECT c.content_id, c.path, c.analysisDataFilePath, c.title, a.name, al.name, g.name, c.djComment,
                    k.name, c.bpmx100, c.length, c.releaseYear, c.trackNo, c.samplingRate, c.bitrate, c.bitDepth, c.fileSize
             FROM content c
             LEFT JOIN artist a ON a.artist_id = c.artist_id_artist
             LEFT JOIN album al ON al.album_id = c.album_id
             LEFT JOIN genre g ON g.genre_id = c.genre_id
             LEFT JOIN \"key\" k ON k.key_id = c.key_id
             ORDER BY c.content_id",
        )?
        .query_map([], |r| {
            let text = |i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            let int = |i| r.get::<_, Option<i64>>(i).map(Option::unwrap_or_default);
            Ok(RbTrack {
                id: r.get(0)?,
                path: text(1)?,
                analysis_path: text(2)?,
                title: text(3)?,
                artist: text(4)?,
                album: text(5)?,
                genre: text(6)?,
                comment: text(7)?,
                key: Key::parse(&text(8)?),
                bpm: int(9)? as f64 / 100.0,
                duration: int(10)? as f64,
                year: int(11)? as u16,
                track_number: int(12)? as u32,
                sample_rate: int(13)? as u32,
                bitrate: int(14)? as u32,
                bit_depth: int(15)? as u16,
                file_size: int(16)? as u64,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    struct Node {
        name: String,
        parent: i64,
        folder: bool,
    }
    let mut order = Vec::new();
    let mut nodes: HashMap<i64, Node> = HashMap::new();
    let mut q = c.prepare("SELECT playlist_id, name, playlist_id_parent, attribute FROM playlist ORDER BY playlist_id_parent, sequenceNo")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        order.push(id);
        nodes.insert(id, Node { name: r.get(1)?, parent: r.get(2)?, folder: r.get::<_, i64>(3)? == 1 });
    }
    let mut content = c.prepare("SELECT content_id FROM playlist_content WHERE playlist_id = ? ORDER BY sequenceNo")?;
    let mut playlists = Vec::new();
    for id in order.iter().filter(|id| !nodes[id].folder) {
        let mut path = Vec::new();
        let mut at = *id;
        // The depth limit guards against a parent loop in a damaged file.
        while let Some(n) = nodes.get(&at).filter(|_| path.len() < 32) {
            path.insert(0, n.name.clone());
            at = n.parent;
        }
        let tracks = content.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        playlists.push(RbPlaylist { path, tracks });
    }
    Ok(RbLibrary { kind: LibraryKind::OneLibrary, tracks, playlists })
}
