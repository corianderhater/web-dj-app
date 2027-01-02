//! The music library: one SQLite file with tracks, analysis, cues and playlists.
//!
//! Analysis and cues are stored under a hash of the audio file's content, so moving
//! or renaming a file, or plugging a stick into another port, never loses them.

mod store;
mod watch;

pub use watch::FolderWatcher;

use anyhow::{Context, Result};
use core_model::{Analysis, Cue, Key, TrackMeta, Waveform};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Library {
    db: Mutex<Connection>,
    /// The order of the list last asked for, so that scrolling does not sort it again.
    listed: Mutex<Option<Listed>>,
}

struct Listed {
    view: View,
    text: String,
    tags: Vec<i64>,
    sort: String,
    descending: bool,
    /// Rows changed on the connection so far; any later change makes this list stale.
    changes: u64,
    ids: Vec<Line>,
}

/// A line of a list: the track, and its entry if the list is a playlist. A playlist can
/// hold the same track twice, so the track alone does not say which line is meant.
pub type Item = (i64, Option<i64>);

#[derive(Debug, Clone, Serialize)]
pub struct TrackRow {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: u16,
    pub duration: f64,
    pub bpm: Option<f64>,
    pub meter: Option<String>,
    /// Musical name, for example "F#m".
    pub key: Option<String>,
    pub camelot: Option<String>,
    pub analysed: bool,
    /// The analyser was unsure about the meter and assumed 4/4.
    pub check_meter: bool,
    pub missing: bool,
    pub source: Option<String>,
    pub tags: Vec<i64>,
    /// The playlist entry this row stands for.
    pub entry: Option<i64>,
    /// Its place in the list, counted from 1, whatever the list is sorted by.
    pub number: u32,
}

/// Which list the browser shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub enum View {
    #[default]
    All,
    Folder { path: String },
    Device { key: String },
    Playlist { id: i64 },
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub view: View,
    pub text: String,
    /// Only tracks that have all of these tags.
    pub tags: Vec<i64>,
    pub sort: String,
    pub descending: bool,
    pub offset: u32,
    pub limit: u32,
}

/// Where to put lines of a list. A line is a playlist entry, or a track in other lists.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Before(i64),
    After(i64),
    /// The first of them gets this number.
    Number(u32),
}

struct Line {
    track: i64,
    entry: Option<i64>,
    number: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Page {
    pub total: u32,
    pub rows: Vec<TrackRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaylistInfo {
    pub id: i64,
    pub name: String,
    /// Set for playlists read from a stick, which cannot be edited here.
    pub device: Option<String>,
    pub tracks: u32,
    /// `None` at the top level.
    pub folder: Option<i64>,
}

/// A folder the user made for playlists; it has nothing to do with folders on the disk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlaylistFolder {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TagInfo {
    pub id: i64,
    pub name: String,
    pub tracks: u32,
}

#[derive(Debug, Clone)]
pub struct TrackDetail {
    pub id: i64,
    pub path: PathBuf,
    pub hash: Option<String>,
    pub meta: TrackMeta,
    pub key: Option<Key>,
    pub device: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct ScanResult {
    pub added: u32,
    pub changed: u32,
    pub missing: u32,
    /// Files a cloud drive has not downloaded. They are left alone, because opening
    /// them would fetch the whole collection.
    pub online_only: u32,
}

const TRACK_COLUMNS: &str = "t.id, t.path, t.title, t.artist, t.album, t.genre, t.year, t.duration, t.bpm, t.meter,
    t.key, t.analysed, t.check_meter, t.missing, t.device,
    (SELECT group_concat(g.tag_id) FROM track_tags g WHERE g.track_id = t.id)";

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Self::init(rekordbox::open_database(path).with_context(|| format!("cannot open the library {}", path.display()))?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self> {
        // WAL needs memory that is shared through a file, which browsers do not have.
        db.execute_batch(if cfg!(target_os = "wasi") { "PRAGMA journal_mode=DELETE;" } else { "PRAGMA journal_mode=WAL;" })?;
        db.execute_batch(" PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
        store::migrate(&db)?;
        Ok(Self { db: Mutex::new(db), listed: Mutex::default() })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    // Settings ---------------------------------------------------------------

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let s: String = self.db().query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.db().execute("INSERT OR REPLACE INTO settings VALUES (?, ?)", params![key, serde_json::to_string(value)?])?;
        Ok(())
    }

    // Folders ----------------------------------------------------------------

    pub fn folders(&self) -> Result<Vec<PathBuf>> {
        let db = self.db();
        let mut q = db.prepare("SELECT path FROM folders ORDER BY path")?;
        let v = q.query_map([], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The folders right below this one that have music somewhere inside.
    pub fn subfolders(&self, folder: &Path) -> Result<Vec<String>> {
        let (start, end) = prefix_range(folder);
        let db = self.db();
        // The plus keeps SQLite on the index by path, which has the rows in order.
        let mut q = db.prepare_cached(
            "SELECT path FROM tracks WHERE +device IS NULL AND missing = 0 AND path >= ? AND path < ? ORDER BY path",
        )?;
        let mut out = vec![];
        let mut from = start.clone();
        loop {
            let mut rows = q.query(params![from, end])?;
            let mut found = None;
            while let Some(r) = rows.next()? {
                let path: String = r.get(0)?;
                if let Some((name, _)) = path[start.len()..].split_once(std::path::MAIN_SEPARATOR) {
                    found = Some(format!("{start}{name}"));
                    break;
                }
            }
            let Some(f) = found else { return Ok(out) };
            // Continue behind everything in it, however many tracks that is.
            from = prefix_range(Path::new(&f)).1;
            out.push(f);
        }
    }

    pub fn add_folder(&self, path: &Path) -> Result<()> {
        anyhow::ensure!(path.is_dir(), "{} is not a folder", path.display());
        self.db().execute("INSERT OR IGNORE INTO folders VALUES (?)", [path.to_string_lossy()])?;
        Ok(())
    }

    /// Forgets the folder and its tracks. The files and their analysis stay.
    pub fn remove_folder(&self, path: &Path) -> Result<()> {
        let db = self.db();
        db.execute("DELETE FROM folders WHERE path = ?", [path.to_string_lossy()])?;
        let (low, high) = prefix_range(path);
        db.execute("DELETE FROM tracks WHERE device IS NULL AND path >= ? AND path < ?", params![low, high])?;
        Ok(())
    }

    /// Follows a folder that is now somewhere else, keeping its tracks and playlists.
    pub fn move_folder(&self, from: &Path, to: &Path) -> Result<()> {
        let (low, high) = prefix_range(from);
        let new = prefix_range(to).0;
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("INSERT OR IGNORE INTO folders VALUES (?)", [to.to_string_lossy()])?;
        tx.execute("DELETE FROM folders WHERE path = ?", [from.to_string_lossy()])?;
        tx.execute(
            "UPDATE OR IGNORE tracks SET path = ? || substr(path, ?) WHERE device IS NULL AND path >= ? AND path < ?",
            params![new, low.chars().count() as i64 + 1, low, high],
        )?;
        // The order of the lists of this folder and those in it.
        tx.execute(
            "UPDATE OR IGNORE list_order SET list = 'folder:' || ? || substr(list, ?) WHERE list >= 'folder:' || ? AND list < 'folder:' || ?",
            params![new, low.chars().count() as i64 + 8, low, high],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Brings one folder up to date. Only new and changed files are opened.
    pub fn scan(&self, folder: &Path) -> Result<ScanResult> {
        let mut out = ScanResult::default();
        let (low, high) = prefix_range(folder);
        let mut known: HashMap<String, (i64, i64, bool)> = {
            let db = self.db();
            let mut q = db.prepare("SELECT path, file_size, mtime, missing FROM tracks WHERE device IS NULL AND path >= ? AND path < ?")?;
            q.query_map(params![low, high], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
                .collect::<rusqlite::Result<_>>()?
        };
        for e in walkdir::WalkDir::new(folder).follow_links(!cfg!(target_os = "wasi")).into_iter().filter_map(Result::ok) {
            let p = e.path();
            if !decode::is_audio_file(p) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if !m.is_file() || m.len() == 0 {
                continue;
            }
            let key = p.to_string_lossy().into_owned();
            if online_only(p) {
                known.remove(&key);
                out.online_only += 1;
                continue;
            }
            let now = (m.len() as i64, mtime(m.modified()), false);
            match known.remove(&key) {
                Some(old) if old == now => continue,
                Some(old) if (old.0, old.1) == (now.0, now.1) => {
                    self.db().execute("UPDATE tracks SET missing = 0 WHERE path = ? AND device IS NULL", [&key])?;
                    out.changed += 1;
                    continue;
                }
                Some(_) => out.changed += 1,
                None => out.added += 1,
            }
            let (meta, tag_key) = decode::read_meta(p);
            Self::upsert(&self.db(), &key, &meta, tag_key, now.1, None, None)?;
        }
        let db = self.db();
        for (path, (.., was_missing)) in known {
            if !was_missing {
                db.execute("UPDATE tracks SET missing = 1 WHERE path = ? AND device IS NULL", [path])?;
                out.missing += 1;
            }
        }
        Ok(out)
    }

    fn upsert(db: &Connection, path: &str, m: &TrackMeta, key: Option<Key>, mtime: i64, device: Option<&str>, bpm: Option<f64>) -> Result<i64> {
        let id = db.query_row(
            "INSERT INTO tracks (path, title, artist, album, genre, comment, year, track_number, duration, sample_rate,
                bitrate, bit_depth, file_size, mtime, key, device, bpm, missing, hash, analysed, search)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,0,NULL,?18,?19)
             ON CONFLICT(path, COALESCE(device, '')) DO UPDATE SET title=?2, artist=?3, album=?4, genre=?5, comment=?6, year=?7, track_number=?8,
                duration=?9, sample_rate=?10, bitrate=?11, bit_depth=?12,
                hash=CASE WHEN file_size=?13 AND mtime=?14 THEN hash END,
                analysed=CASE WHEN file_size=?13 AND mtime=?14 THEN analysed ELSE ?18 END,
                file_size=?13, mtime=?14, key=COALESCE(?15, key), bpm=COALESCE(bpm, ?17), missing=0, search=?19
             RETURNING id",
            params![
                path, m.title, m.artist, m.album, m.genre, m.comment, m.year, m.track_number, m.duration, m.sample_rate,
                m.bitrate, m.bit_depth, m.file_size as i64, mtime, key.map(|k| k.name()), device, bpm,
                // Rekordbox tracks come with their own analysis.
                device.is_some(),
                fold(&[&m.title, &m.artist, &m.album, &m.genre, &m.comment].map(String::as_str).join(" ")),
            ],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    // Rekordbox sticks -------------------------------------------------------

    /// Loads a stick's library, unless the copy we have is still current.
    pub fn import_device(&self, key: &str, name: &str, root: &Path) -> Result<bool> {
        let lib_file = [rekordbox::pdb_path(root), rekordbox::onelib_path(root)].into_iter().find(|p| p.exists());
        let stamp = lib_file.and_then(|p| p.metadata().ok()).map_or(0, |m| mtime(m.modified()));
        let root_text = root.to_string_lossy();
        let current: Option<(String, i64)> = self
            .db()
            .query_row("SELECT root, stamp FROM devices WHERE key = ?", [key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((old_root, old_stamp)) = &current {
            let db = self.db();
            if *old_root != root_text {
                // Same stick, other drive letter.
                db.execute(
                    "UPDATE tracks SET path = ? || substr(path, ?) WHERE device = ?",
                    params![root_text, old_root.chars().count() as i64 + 1, key],
                )?;
                db.execute("UPDATE devices SET root = ? WHERE key = ?", params![root_text, key])?;
            }
            if *old_stamp == stamp {
                db.execute("UPDATE tracks SET missing = 0 WHERE device = ?", [key])?;
                return Ok(false);
            }
        }
        let lib = rekordbox::read_device(root)?;
        // The lock is held throughout: other threads must neither see half an import nor
        // have their writes undone with it.
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM playlists WHERE device = ?", [key])?;
        // Tracks keep their row, so the user's own playlists keep them too.
        tx.execute("UPDATE tracks SET missing = 1 WHERE device = ?", [key])?;
        tx.execute("INSERT OR REPLACE INTO devices VALUES (?, ?, ?, ?)", params![key, name, root_text, stamp])?;
        {
            let mut ids = HashMap::new();
            for t in &lib.tracks {
                let meta = TrackMeta {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    genre: t.genre.clone(),
                    comment: t.comment.clone(),
                    year: t.year,
                    track_number: t.track_number,
                    duration: t.duration,
                    sample_rate: t.sample_rate,
                    bitrate: t.bitrate,
                    bit_depth: t.bit_depth,
                    file_size: t.file_size,
                };
                let path = t.audio_path(root);
                let id = Self::upsert(&tx, &path.to_string_lossy(), &meta, t.key, 0, Some(key), Some(t.bpm).filter(|b| *b > 0.0))?;
                tx.execute("UPDATE tracks SET analysis_path = ? WHERE id = ?", params![t.analysis_path, id])?;
                ids.insert(t.id, id);
            }
            for p in &lib.playlists {
                let id = Self::new_playlist(&tx, &p.path.join(" / "), Some(key))?;
                let tracks: Vec<i64> = p.tracks.iter().filter_map(|t| ids.get(t).copied()).collect();
                Self::append(&tx, id, &tracks)?;
            }
            tx.execute("DELETE FROM tracks WHERE device = ? AND missing = 1", [key])?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Marks tracks of sticks that are not plugged in.
    pub fn set_connected(&self, keys: &[String]) -> Result<()> {
        let db = self.db();
        db.execute(
            &format!("UPDATE tracks SET missing = (device NOT IN ({})) WHERE device IS NOT NULL", marks(keys.len())),
            params_from_iter(keys),
        )?;
        Ok(())
    }

    pub fn device_root(&self, key: &str) -> Option<PathBuf> {
        self.db().query_row("SELECT root FROM devices WHERE key = ?", [key], |r| r.get::<_, String>(0)).ok().map(Into::into)
    }

    // Tracks -----------------------------------------------------------------

    pub fn query(&self, q: &Query) -> Result<Page> {
        self.listed(q, |db, ids| {
            let limit = if q.limit == 0 { 200 } else { q.limit.min(5000) };
            let mut st = db.prepare_cached(&format!("SELECT {TRACK_COLUMNS} FROM tracks t WHERE t.id = ?"))?;
            let rows = ids
                .iter()
                .skip(q.offset as usize)
                .take(limit as usize)
                .map(|l| st.query_row([l.track], row).map(|r| TrackRow { entry: l.entry, number: l.number, ..r }))
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page { total: ids.len() as u32, rows })
        })
    }

    /// Every line of a list from `offset` on, for selecting more than is on screen.
    /// Unlike in `query`, a `limit` of 0 means no limit.
    pub fn items(&self, q: &Query) -> Result<Vec<Item>> {
        let limit = if q.limit == 0 { usize::MAX } else { q.limit as usize };
        self.listed(q, |_, ids| Ok(ids.iter().skip(q.offset as usize).take(limit).map(|l| (l.track, l.entry)).collect()))
    }

    fn listed<T>(&self, q: &Query, f: impl FnOnce(&Connection, &[Line]) -> Result<T>) -> Result<T> {
        let mut listed = self.listed.lock().unwrap_or_else(|e| e.into_inner());
        let db = self.db();
        let changes = db.total_changes();
        let fresh = |l: &Listed| {
            l.changes == changes
                && l.view == q.view
                && l.text == q.text
                && l.tags == q.tags
                && l.sort == q.sort
                && l.descending == q.descending
        };
        if !listed.as_ref().is_some_and(fresh) {
            *listed = Some(Listed {
                view: q.view.clone(),
                text: q.text.clone(),
                tags: q.tags.clone(),
                sort: q.sort.clone(),
                descending: q.descending,
                changes,
                ids: list(&db, q)?,
            });
        }
        f(&db, listed.as_ref().map_or(&[][..], |l| &l.ids))
    }

    pub fn row(&self, id: i64) -> Result<TrackRow> {
        Ok(self.db().query_row(&format!("SELECT {TRACK_COLUMNS} FROM tracks t WHERE t.id = ?"), [id], row)?)
    }

    pub fn track(&self, id: i64) -> Result<TrackDetail> {
        self.db()
            .query_row(
                "SELECT path, hash, title, artist, album, genre, comment, year, track_number, duration, sample_rate, bitrate,
                    bit_depth, file_size, key, device FROM tracks WHERE id = ?",
                [id],
                |r| {
                    Ok(TrackDetail {
                        id,
                        path: r.get::<_, String>(0)?.into(),
                        hash: r.get(1)?,
                        meta: TrackMeta {
                            title: r.get(2)?,
                            artist: r.get(3)?,
                            album: r.get(4)?,
                            genre: r.get(5)?,
                            comment: r.get(6)?,
                            year: r.get(7)?,
                            track_number: r.get(8)?,
                            duration: r.get(9)?,
                            sample_rate: r.get(10)?,
                            bitrate: r.get(11)?,
                            bit_depth: r.get(12)?,
                            file_size: r.get::<_, i64>(13)? as u64,
                        },
                        key: r.get::<_, Option<String>>(14)?.and_then(|k| Key::parse(&k)),
                        device: r.get(15)?,
                    })
                },
            )
            .context("this track is no longer in the library")
    }

    /// The cover of a track as an image file.
    pub fn artwork(&self, id: i64) -> Option<Vec<u8>> {
        let path = self.track(id).ok()?.path;
        // Opening a file that is only in the cloud would download it.
        if online_only(&path) { None } else { decode::artwork(&path) }
    }

    /// Adds a single file that is not in a watched folder.
    pub fn add_file(&self, path: &Path) -> Result<i64> {
        anyhow::ensure!(decode::is_audio_file(path), "{} is not a supported audio file", path.display());
        let m = path.metadata()?;
        let (meta, key) = decode::read_meta(path);
        Self::upsert(&self.db(), &path.to_string_lossy(), &meta, key, mtime(m.modified()), None, None)
    }

    /// Tracks from folders that still need analysis, newest first.
    pub fn unanalysed(&self, limit: u32) -> Result<Vec<i64>> {
        let db = self.db();
        let mut q = db.prepare("SELECT id FROM tracks WHERE analysed = 0 AND missing = 0 ORDER BY id DESC LIMIT ?")?;
        let v = q.query_map([limit], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn count_unanalysed(&self) -> u32 {
        self.db().query_row("SELECT COUNT(*) FROM tracks WHERE analysed = 0 AND missing = 0", [], |r| r.get(0)).unwrap_or(0)
    }

    /// Keeps a broken file from being tried again on every start.
    pub fn mark_failed(&self, id: i64) -> Result<()> {
        self.db().execute("UPDATE tracks SET analysed = 2 WHERE id = ?", [id])?;
        Ok(())
    }

    // Analysis and cues ------------------------------------------------------

    pub fn set_hash(&self, id: i64, hash: &str) -> Result<()> {
        let db = self.db();
        let new = db.execute("UPDATE tracks SET hash = ?1 WHERE id = ?2 AND hash IS NOT ?1", params![hash, id])? > 0;
        if new {
            // A moved file is a new row with known content; its tags come along.
            db.execute(
                "INSERT INTO track_tags SELECT DISTINCT ?1, g.tag_id FROM tracks t JOIN track_tags g ON g.track_id = t.id
                 WHERE t.hash = ?2 AND t.id <> ?1 AND NOT EXISTS (SELECT 1 FROM track_tags WHERE track_id = ?1)",
                params![id, hash],
            )?;
        }
        Ok(())
    }

    pub fn analysis(&self, hash: &str) -> Option<(Analysis, Waveform)> {
        let (json, wave): (String, Vec<u8>) = self
            .db()
            .query_row("SELECT data, waveform FROM analysis WHERE hash = ?", [hash], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        Some((serde_json::from_str(&json).ok()?, Waveform::from_bytes(&wave)))
    }

    pub fn save_analysis(&self, hash: &str, a: &Analysis, w: &Waveform) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO analysis VALUES (?, ?, ?)",
            params![hash, serde_json::to_string(a)?, w.to_bytes()],
        )?;
        Ok(())
    }

    /// Copies the headline numbers into the track list.
    pub fn show_analysis(&self, id: i64, hash: &str, a: &Analysis) -> Result<()> {
        let first = a.grid.sections.first();
        let mut meters: Vec<String> = a.grid.sections.iter().map(|s| s.meter.to_string()).collect();
        meters.dedup();
        meters.truncate(3);
        self.db().execute(
            "UPDATE tracks SET hash = ?, bpm = ?, meter = ?, key = COALESCE(?, key), analysed = 1, check_meter = ? WHERE id = ?",
            params![
                hash,
                first.map(|s| (s.bpm * 100.0).round() / 100.0),
                first.map(|_| meters.join(" ")),
                a.key.map(|k| k.name()),
                unsure_meter(a),
                id
            ],
        )?;
        Ok(())
    }

    pub fn forget_analysis(&self, hash: &str) -> Result<()> {
        self.db().execute("DELETE FROM analysis WHERE hash = ?", [hash])?;
        Ok(())
    }

    pub fn cues(&self, hash: &str) -> Option<Vec<Cue>> {
        let s: String = self.db().query_row("SELECT data FROM cues WHERE hash = ?", [hash], |r| r.get(0)).ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn save_cues(&self, hash: &str, cues: &[Cue]) -> Result<()> {
        self.db().execute("INSERT OR REPLACE INTO cues VALUES (?, ?)", params![hash, serde_json::to_string(cues)?])?;
        Ok(())
    }

    /// Location of the Rekordbox analysis for a track from a stick.
    pub fn rekordbox_track(&self, id: i64) -> Option<(PathBuf, rekordbox::RbTrack)> {
        let (path, analysis_path, root): (String, String, String) = self
            .db()
            .query_row(
                "SELECT t.path, t.analysis_path, d.root FROM tracks t JOIN devices d ON d.key = t.device WHERE t.id = ?",
                [id],
                |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?)),
            )
            .ok()?;
        let root = PathBuf::from(root);
        let rel = Path::new(&path).strip_prefix(&root).ok()?;
        let on_stick = rel.components().fold(String::new(), |a, c| format!("{a}/{}", c.as_os_str().to_string_lossy()));
        Some((root, rekordbox::RbTrack { path: on_stick, analysis_path, ..Default::default() }))
    }

    // Playlists --------------------------------------------------------------

    pub fn playlists(&self) -> Result<Vec<PlaylistInfo>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT p.id, p.name, p.device, (SELECT COUNT(*) FROM playlist_items i WHERE i.playlist_id = p.id),
                (SELECT folder_id FROM playlist_places f WHERE f.playlist_id = p.id)
             FROM playlists p ORDER BY p.device IS NOT NULL, p.device, p.id",
        )?;
        let v = q
            .query_map([], |r| Ok(PlaylistInfo { id: r.get(0)?, name: r.get(1)?, device: r.get(2)?, tracks: r.get(3)?, folder: r.get(4)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn create_playlist(&self, name: &str) -> Result<i64> {
        self.create_playlist_with(name, &[])
    }

    pub fn create_playlist_with(&self, name: &str, tracks: &[i64]) -> Result<i64> {
        anyhow::ensure!(!name.trim().is_empty(), "a playlist needs a name");
        let mut db = self.db();
        let tx = db.transaction()?;
        let id = Self::new_playlist(&tx, name.trim(), None)?;
        Self::append(&tx, id, tracks)?;
        tx.commit()?;
        Ok(id)
    }

    fn new_playlist(db: &Connection, name: &str, device: Option<&str>) -> Result<i64> {
        db.execute("INSERT INTO playlists (name, device) VALUES (?, ?)", params![name, device])?;
        Ok(db.last_insert_rowid())
    }

    fn append(db: &Connection, id: i64, tracks: &[i64]) -> Result<()> {
        let start: i64 =
            db.query_row("SELECT COALESCE(MAX(position), 0) FROM playlist_items WHERE playlist_id = ?", [id], |r| r.get(0))?;
        let mut st = db.prepare("INSERT INTO playlist_items VALUES (?, ?, ?)")?;
        for (i, t) in tracks.iter().enumerate() {
            st.execute(params![id, start + i as i64 + 1, t])?;
        }
        Ok(())
    }

    fn own(&self, id: i64) -> Result<()> {
        let n: i64 =
            self.db().query_row("SELECT COUNT(*) FROM playlists WHERE id = ? AND device IS NULL", [id], |r| r.get(0))?;
        anyhow::ensure!(n == 1, "playlists on a stick cannot be changed here");
        Ok(())
    }

    pub fn add_to_playlist(&self, id: i64, tracks: &[i64]) -> Result<()> {
        self.own(id)?;
        let mut db = self.db();
        let tx = db.transaction()?;
        Self::append(&tx, id, tracks)?;
        Ok(tx.commit()?)
    }

    pub fn remove_from_playlist(&self, id: i64, entries: &[i64]) -> Result<()> {
        self.own(id)?;
        let mut db = self.db();
        let tx = db.transaction()?;
        for e in entries {
            tx.execute("DELETE FROM playlist_items WHERE rowid = ? AND playlist_id = ?", [e, &id])?;
        }
        Ok(tx.commit()?)
    }

    /// Moves lines within a list, which keep their order among themselves. `lines` are
    /// entries of a playlist, or tracks of any other list. On a stick nothing changes.
    pub fn move_in_list(&self, view: &View, tags: &[i64], lines: &[i64], to: Place) -> Result<()> {
        // Only a list of tags is a list of its own. In others they hide some of the lines.
        let tags = if *view == View::All { tags.to_vec() } else { vec![] };
        let mut db = self.db();
        let tx = db.transaction()?;
        let all: Vec<i64> = list(&tx, &Query { view: view.clone(), tags: tags.clone(), ..Default::default() })?
            .into_iter()
            .map(|l| l.entry.unwrap_or(l.track))
            .collect();
        let moving: HashSet<i64> = lines.iter().copied().collect();
        let (moved, mut order): (Vec<i64>, Vec<i64>) = all.iter().partition(|l| moving.contains(l));
        // The line it is put beside may be one of the moved ones, so those before it count.
        let beside = |line: i64, more: usize| {
            let at = all.iter().position(|l| *l == line).context("the list has changed, try again")? + more;
            anyhow::Ok(all[..at].iter().filter(|l| !moving.contains(l)).count())
        };
        let at = match to {
            Place::Before(l) => beside(l, 0)?,
            Place::After(l) => beside(l, 1)?,
            Place::Number(n) => (n.max(1) as usize - 1).min(order.len()),
        };
        order.splice(at..at, moved);
        if order == all {
            return Ok(());
        }
        let places = order.iter().enumerate().map(|(i, l)| (i as i64 + 1, *l));
        if let View::Playlist { .. } = view {
            let mut st = tx.prepare("UPDATE playlist_items SET position = ?1 WHERE rowid = ?2 AND position <> ?1")?;
            for (n, l) in places {
                st.execute([n, l])?;
            }
        } else {
            let name = order_name(view, &tags);
            let mut st = tx.prepare(
                "INSERT INTO list_order VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET position = ?3 WHERE position <> ?3",
            )?;
            for (n, l) in places {
                st.execute(params![name, l, n])?;
            }
        }
        Ok(tx.commit()?)
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.own(id)?;
        anyhow::ensure!(!name.trim().is_empty(), "a playlist needs a name");
        self.db().execute("UPDATE playlists SET name = ? WHERE id = ?", params![name.trim(), id])?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.own(id)?;
        self.db().execute("DELETE FROM playlists WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn playlist_tracks(&self, id: i64) -> Result<Vec<i64>> {
        let db = self.db();
        let mut q = db.prepare("SELECT track_id FROM playlist_items WHERE playlist_id = ? ORDER BY position")?;
        let v = q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    // Folders for playlists --------------------------------------------------

    pub fn playlist_folders(&self) -> Result<Vec<PlaylistFolder>> {
        let db = self.db();
        let mut q = db.prepare("SELECT id, name, parent FROM playlist_folders ORDER BY name COLLATE NOCASE, id")?;
        let v = q
            .query_map([], |r| Ok(PlaylistFolder { id: r.get(0)?, name: r.get(1)?, parent: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn create_playlist_folder(&self, name: &str, parent: Option<i64>) -> Result<i64> {
        anyhow::ensure!(!name.trim().is_empty(), "a folder needs a name");
        let db = self.db();
        db.execute("INSERT INTO playlist_folders (name, parent) VALUES (?, ?)", params![name.trim(), parent])?;
        Ok(db.last_insert_rowid())
    }

    pub fn rename_playlist_folder(&self, id: i64, name: &str) -> Result<()> {
        anyhow::ensure!(!name.trim().is_empty(), "a folder needs a name");
        self.db().execute("UPDATE playlist_folders SET name = ? WHERE id = ?", params![name.trim(), id])?;
        Ok(())
    }

    /// Only the folder goes. What is in it moves to where the folder was.
    pub fn delete_playlist_folder(&self, id: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let parent: Option<i64> = tx.query_row("SELECT parent FROM playlist_folders WHERE id = ?", [id], |r| r.get(0))?;
        tx.execute("UPDATE playlist_folders SET parent = ? WHERE parent = ?", params![parent, id])?;
        if let Some(p) = parent {
            tx.execute("UPDATE playlist_places SET folder_id = ? WHERE folder_id = ?", [p, id])?;
        }
        // Places that are left go with the folder, which puts them at the top level.
        tx.execute("DELETE FROM playlist_folders WHERE id = ?", [id])?;
        Ok(tx.commit()?)
    }

    pub fn move_playlist_folder(&self, id: i64, parent: Option<i64>) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut up = parent;
        while let Some(f) = up {
            anyhow::ensure!(f != id, "a folder cannot be moved into itself");
            up = tx.query_row("SELECT parent FROM playlist_folders WHERE id = ?", [f], |r| r.get(0))?;
        }
        tx.execute("UPDATE playlist_folders SET parent = ? WHERE id = ?", params![parent, id])?;
        Ok(tx.commit()?)
    }

    pub fn move_playlist(&self, id: i64, folder: Option<i64>) -> Result<()> {
        self.own(id)?;
        let db = self.db();
        match folder {
            Some(f) => db.execute("INSERT OR REPLACE INTO playlist_places VALUES (?, ?)", [id, f])?,
            None => db.execute("DELETE FROM playlist_places WHERE playlist_id = ?", [id])?,
        };
        Ok(())
    }

    // Tags -------------------------------------------------------------------

    pub fn tags(&self) -> Result<Vec<TagInfo>> {
        let db = self.db();
        let mut q = db.prepare(
            "SELECT id, name, (SELECT COUNT(*) FROM track_tags g WHERE g.tag_id = tags.id) FROM tags ORDER BY name COLLATE NOCASE",
        )?;
        let v = q
            .query_map([], |r| Ok(TagInfo { id: r.get(0)?, name: r.get(1)?, tracks: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Returns the existing tag if there is one with this name.
    pub fn create_tag(&self, name: &str) -> Result<i64> {
        anyhow::ensure!(!name.trim().is_empty(), "a tag needs a name");
        let id = self.db().query_row(
            "INSERT INTO tags (name) VALUES (?) ON CONFLICT(name) DO UPDATE SET name = name RETURNING id",
            [name.trim()],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn rename_tag(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "a tag needs a name");
        let n = self.db().execute("UPDATE OR IGNORE tags SET name = ? WHERE id = ?", params![name, id])?;
        anyhow::ensure!(n == 1, "there is already a tag called {name}");
        Ok(())
    }

    /// The tags that every one of these tracks has.
    pub fn common_tags(&self, tracks: &[i64]) -> Result<Vec<i64>> {
        let tracks: HashSet<&i64> = tracks.iter().collect();
        let db = self.db();
        let mut q = db.prepare(
            "SELECT tag_id FROM track_tags WHERE track_id IN (SELECT value FROM json_each(?)) GROUP BY tag_id HAVING COUNT(*) = ?",
        )?;
        let v = q
            .query_map(params![serde_json::to_string(&tracks)?, tracks.len() as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Takes the tag off all tracks.
    pub fn delete_tag(&self, id: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM tags WHERE id = ?", [id])?;
        // The order of the lists that asked for it.
        tx.execute("DELETE FROM list_order WHERE list LIKE 'tags:%' AND ',' || substr(list, 6) || ',' LIKE '%,' || ? || ',%'", [id])?;
        Ok(tx.commit()?)
    }

    pub fn set_tag(&self, id: i64, tracks: &[i64], on: bool) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut st = tx.prepare(if on {
                "INSERT OR IGNORE INTO track_tags (tag_id, track_id) VALUES (?, ?)"
            } else {
                "DELETE FROM track_tags WHERE tag_id = ? AND track_id = ?"
            })?;
            for t in tracks {
                st.execute([id, *t])?;
            }
        }
        Ok(tx.commit()?)
    }
}

/// The analyser fell back to 4/4 or only just preferred another meter.
pub fn unsure_meter(a: &Analysis) -> bool {
    a.source == core_model::GridSource::Analysed && !a.grid.is_empty() && a.meter_confidence < 0.15
}

fn row(r: &Row) -> rusqlite::Result<TrackRow> {
    let key: Option<String> = r.get(10)?;
    Ok(TrackRow {
        id: r.get(0)?,
        path: r.get(1)?,
        title: r.get(2)?,
        artist: r.get(3)?,
        album: r.get(4)?,
        genre: r.get(5)?,
        year: r.get(6)?,
        duration: r.get(7)?,
        bpm: r.get(8)?,
        meter: r.get(9)?,
        camelot: key.as_deref().and_then(Key::parse).map(Key::camelot),
        key,
        analysed: r.get::<_, i64>(11)? == 1,
        check_meter: r.get(12)?,
        missing: r.get(13)?,
        source: r.get(14)?,
        tags: r.get::<_, Option<String>>(15)?.unwrap_or_default().split(',').filter_map(|t| t.parse().ok()).collect(),
        entry: None,
        number: 0,
    })
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

fn mtime(modified: std::io::Result<SystemTime>) -> i64 {
    modified.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// True for placeholders of Dropbox, OneDrive or iCloud files that are not on this disk.
fn online_only(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        p.metadata().is_ok_and(|m| m.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0)
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        p.metadata().is_ok_and(|m| m.st_flags() & SF_DATALESS != 0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = p;
        false
    }
}

/// Bounds for "every path below this folder", which SQLite can answer from the index.
fn prefix_range(folder: &Path) -> (String, String) {
    let mut low = folder.to_string_lossy().into_owned();
    let sep = std::path::MAIN_SEPARATOR;
    if !low.ends_with(sep) {
        low.push(sep);
    }
    let mut high = low.clone();
    high.pop();
    high.push((sep as u8 + 1) as char);
    (low, high)
}

/// Lower case without accents, so "zolw" finds "Żółw".
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' | 'ă' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'é' | 'è' | 'ê' | 'ë' | 'ę' | 'ě' | 'ē' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'ı' => 'i',
            'ł' | 'ľ' | 'ĺ' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő' | 'ō' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' | 'ș' => 's',
            'ť' | 'ţ' | 'ț' => 't',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ű' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}

const TAGGED: &str = "EXISTS (SELECT 1 FROM track_tags g WHERE g.track_id = t.id AND g.tag_id = ?)";

/// What the order of a list that is not a playlist is saved under.
fn order_name(view: &View, tags: &[i64]) -> String {
    match view {
        View::All if tags.is_empty() => "all".into(),
        View::All => {
            let mut t = tags.to_vec();
            t.sort_unstable();
            t.dedup();
            format!("tags:{}", t.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
        }
        View::Folder { path } => format!("folder:{}", prefix_range(Path::new(path)).0),
        View::Device { key } => format!("device:{key}"),
        View::Playlist { id } => format!("playlist:{id}"),
    }
}

/// All lines of the asked-for list, in order. They are numbered before the search and the
/// tags hide some of them, so that a track has the same number however it is looked for.
fn list(db: &Connection, q: &Query) -> Result<Vec<Line>> {
    let mut from = "FROM tracks t".to_string();
    let mut cond = vec!["1".to_string()];
    let mut args: Vec<rusqlite::types::Value> = vec![];
    let mut entry = "NULL";
    let mut order = "o.position IS NULL, o.position, t.artist COLLATE NOCASE, t.album COLLATE NOCASE, t.track_number, t.title COLLATE NOCASE";
    match &q.view {
        // A tag is asked for across everything, tracks on sticks included.
        View::All if !q.tags.is_empty() => {
            for tag in &q.tags {
                cond.push(TAGGED.into());
                args.push((*tag).into());
            }
        }
        View::All => cond.push("t.device IS NULL".into()),
        View::Folder { path } => {
            let (low, high) = prefix_range(Path::new(path));
            cond.push("t.device IS NULL AND t.path >= ? AND t.path < ?".into());
            args.extend([low.into(), high.into()]);
        }
        View::Device { key } => {
            cond.push("t.device = ?".into());
            args.push(key.clone().into());
        }
        View::Playlist { id } => {
            from.push_str(" JOIN playlist_items i ON i.track_id = t.id");
            cond.push("i.playlist_id = ?".into());
            args.push((*id).into());
            entry = "i.rowid";
            order = "i.position, i.rowid";
        }
    }
    if !matches!(q.view, View::Playlist { .. }) {
        // Tracks without a place are new. They go to the end.
        from.push_str(" LEFT JOIN list_order o ON o.list = ? AND o.track_id = t.id");
        args.insert(0, order_name(&q.view, &q.tags).into());
    }
    let list = cond.join(" AND ");
    let mut cond = vec!["1".to_string()];
    for tag in q.tags.iter().filter(|_| q.view != View::All) {
        cond.push(TAGGED.into());
        args.push((*tag).into());
    }
    for word in fold(&q.text).split_whitespace() {
        cond.push("t.search LIKE ? ESCAPE '\\'".into());
        let safe = word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        args.push(format!("%{safe}%").into());
    }
    // Column names come from this list, never from the caller.
    let column = match q.sort.as_str() {
        "title" => "t.title COLLATE NOCASE",
        "artist" => "t.artist COLLATE NOCASE",
        "album" => "t.album COLLATE NOCASE",
        "genre" => "t.genre COLLATE NOCASE",
        "bpm" => "t.bpm",
        "meter" => "t.meter",
        "key" => "t.key",
        "duration" => "t.duration",
        "added" => "t.id",
        _ => "l.n",
    };
    let dir = if q.descending { "DESC" } else { "ASC" };
    let cond = cond.join(" AND ");
    let mut st = db.prepare(&format!(
        "WITH l AS (SELECT t.id AS id, {entry} AS entry, ROW_NUMBER() OVER (ORDER BY {order}) AS n {from} WHERE {list})
         SELECT l.id, l.entry, l.n FROM l JOIN tracks t ON t.id = l.id WHERE {cond} ORDER BY {column} IS NULL, {column} {dir}, l.n"
    ))?;
    let line = |r: &Row| Ok(Line { track: r.get(0)?, entry: r.get(1)?, number: r.get(2)? });
    Ok(st.query_map(params_from_iter(&args), line)?.collect::<rusqlite::Result<_>>()?)
}
