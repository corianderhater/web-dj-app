use anyhow::{Result, ensure};
use rusqlite::Connection;

const VERSION: i64 = 1;

pub fn migrate(db: &Connection) -> Result<()> {
    let v: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(v <= VERSION, "this library was written by a newer version of the app");
    if v == 0 {
        db.execute_batch(
            "BEGIN;
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE folders (path TEXT PRIMARY KEY);
             CREATE TABLE devices (key TEXT PRIMARY KEY, name TEXT NOT NULL, root TEXT NOT NULL, stamp INTEGER NOT NULL);
             CREATE TABLE tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL, hash TEXT,
                title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, genre TEXT NOT NULL, comment TEXT NOT NULL,
                year INTEGER NOT NULL, track_number INTEGER NOT NULL, duration REAL NOT NULL, sample_rate INTEGER NOT NULL,
                bitrate INTEGER NOT NULL, bit_depth INTEGER NOT NULL, file_size INTEGER NOT NULL, mtime INTEGER NOT NULL,
                key TEXT, bpm REAL, meter TEXT, check_meter INTEGER NOT NULL DEFAULT 0,
                analysed INTEGER NOT NULL DEFAULT 0, missing INTEGER NOT NULL DEFAULT 0,
                device TEXT, analysis_path TEXT, search TEXT NOT NULL);
             CREATE UNIQUE INDEX tracks_path ON tracks(path, COALESCE(device, ''));
             CREATE INDEX tracks_device ON tracks(device);
             CREATE INDEX tracks_todo ON tracks(analysed, missing);
             CREATE TABLE analysis (hash TEXT PRIMARY KEY, data TEXT NOT NULL, waveform BLOB NOT NULL);
             CREATE TABLE cues (hash TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE playlists (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, device TEXT);
             CREATE TABLE playlist_items (
                playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                position INTEGER NOT NULL,
                track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE);
             CREATE INDEX items_playlist ON playlist_items(playlist_id, position);
             CREATE INDEX items_track ON playlist_items(track_id);
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
    }
    // Added without a new version number, so that an older copy of the app can still
    // open the same library. It ignores these tables.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS tags (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL COLLATE NOCASE UNIQUE);
         CREATE TABLE IF NOT EXISTS track_tags (
            track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (track_id, tag_id)) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS playlist_folders (
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, parent INTEGER REFERENCES playlist_folders(id));
         -- Playlists without a row here are at the top level.
         CREATE TABLE IF NOT EXISTS playlist_places (
            playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
            folder_id INTEGER NOT NULL REFERENCES playlist_folders(id) ON DELETE CASCADE);
         -- The user's order of lists that are not playlists.
         CREATE TABLE IF NOT EXISTS list_order (
            list TEXT NOT NULL,
            track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            PRIMARY KEY (list, track_id)) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS list_order_track ON list_order(track_id);
         CREATE INDEX IF NOT EXISTS track_tags_tag ON track_tags(tag_id);
         CREATE INDEX IF NOT EXISTS tracks_hash ON tracks(hash);",
    )?;
    Ok(())
}
