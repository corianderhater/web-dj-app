use crate::places::{Node, places};
use crate::{ExportPlaylist, Placed, analysis_path, first_bpm};
use anyhow::{Context, Result};
use core_model::CueKind;
use rekordbox::onelib::OneLib;
use rekordcrate::util::FileType;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub fn write(path: &Path, placed: &[Placed], playlists: &[ExportPlaylist]) -> Result<()> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let lib = if path.exists() {
        OneLib::open(path).context("the OneLibrary already on this stick cannot be read")?
    } else {
        let l = OneLib::create()?;
        let id = (chrono::Utc::now().timestamp_millis() & 0x7fff_ffff).max(1);
        l.conn.execute("INSERT INTO property VALUES ('', 1000, 0, ?, 0, ?)", params![today, id])?;
        l
    };
    let c = &lib.conn;
    c.execute_batch("BEGIN")?;
    let master: i64 = c.query_row("SELECT myTagMasterDBID FROM property LIMIT 1", [], |r| r.get(0)).optional()?.unwrap_or(1);
    let mut ids = Vec::with_capacity(placed.len());
    for p in placed {
        let known: Option<i64> =
            c.query_row("SELECT content_id FROM content WHERE path = ?", [&p.path], |r| r.get(0)).optional()?;
        let id = match known {
            Some(id) => id,
            None => insert_track(c, p, master, &today)?,
        };
        if p.write_analysis {
            write_cues(c, id, p)?;
        }
        ids.push(id);
    }
    let there = c
        .prepare("SELECT playlist_id_parent, name, playlist_id, attribute FROM playlist ORDER BY playlist_id")?
        .query_map([], |r| {
            let folder = r.get::<_, i64>(3)? == FOLDER;
            Ok(Node { parent: r.get(0)?, name: r.get(1)?, folder: if folder { Some(r.get(2)?) } else { None } })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let places = places(0, there, playlists, |name, parent| add_node(c, name, parent, FOLDER))?;
    for (p, (folder, name)) in playlists.iter().zip(places) {
        let list = add_node(c, &name, folder, 0)?;
        for (i, &t) in p.tracks.iter().enumerate() {
            // The format allows each track once per playlist.
            c.execute("INSERT OR IGNORE INTO playlist_content VALUES (?, ?, ?)", params![list, ids[t], i as i64 + 1])?;
        }
    }
    c.execute("UPDATE property SET numberOfContents = (SELECT COUNT(*) FROM content)", [])?;
    c.execute_batch("COMMIT")?;
    lib.save(path).context("could not write exportLibrary.db")
}

/// The `attribute` of a playlist that is a folder.
const FOLDER: i64 = 1;

/// Adds a playlist or folder behind the others in `parent`.
fn add_node(c: &Connection, name: &str, parent: i64, attribute: i64) -> Result<i64> {
    c.execute(
        "INSERT INTO playlist (sequenceNo, name, image_id, attribute, playlist_id_parent)
         SELECT COALESCE(MAX(sequenceNo), 0) + 1, ?1, NULL, ?2, ?3 FROM playlist WHERE playlist_id_parent = ?3",
        params![name, attribute, parent],
    )?;
    Ok(c.last_insert_rowid())
}

fn lookup(c: &Connection, table: &str, id_column: &str, name: &str) -> Result<Option<i64>> {
    if name.trim().is_empty() {
        return Ok(None);
    }
    let found = c
        .query_row(&format!("SELECT {id_column} FROM \"{table}\" WHERE name = ?"), [name], |r| r.get(0))
        .optional()?;
    if found.is_some() {
        return Ok(found);
    }
    let sql = match table {
        "album" => "INSERT INTO album (name, isComplation) VALUES (?, 0)".to_string(),
        _ => format!("INSERT INTO \"{table}\" (name) VALUES (?)"),
    };
    c.execute(&sql, [name])?;
    Ok(Some(c.last_insert_rowid()))
}

fn insert_track(c: &Connection, p: &Placed, master: i64, today: &str) -> Result<i64> {
    let m = &p.track.meta;
    let artist = lookup(c, "artist", "artist_id", &m.artist)?;
    let album = lookup(c, "album", "album_id", &m.album)?;
    let genre = lookup(c, "genre", "genre_id", &m.genre)?;
    let key = lookup(c, "key", "key_id", p.track.key.map_or("", |k| k.name()))?;
    let file_type = match p.file_type {
        FileType::Mp3 => 1,
        FileType::M4a => 4,
        FileType::Flac => 5,
        FileType::Wav => 11,
        FileType::Aiff => 12,
        _ => 0,
    };
    c.execute(
        "INSERT INTO content (title, bpmx100, length, trackNo, discNo, artist_id_artist, album_id, genre_id, key_id,
            djComment, rating, releaseYear, dateCreated, dateAdded, path, fileName, fileSize, fileType, bitrate, bitDepth,
            samplingRate, isHotCueAutoLoadOn, isKuvoDeliverStatusOn, masterDbId, analysisDataFilePath, analysedBits,
            contentLink, hasModified, cueUpdateCount, analysisDataUpdateCount, informationUpdateCount)
         VALUES (?1,?2,?3,?4,0,?5,?6,?7,?8,?9,0,?10,?11,?11,?12,?13,?14,?15,?16,?17,?18,1,0,?19,?20,105,788224,0,0,0,0)",
        params![
            m.title,
            (first_bpm(&p.track.grid) * 100.0).round() as i64,
            m.duration.round() as i64,
            m.track_number,
            artist,
            album,
            genre,
            key,
            m.comment,
            m.year,
            today,
            p.path,
            p.path.rsplit('/').next(),
            p.size as i64,
            file_type,
            p.bitrate,
            p.bit_depth,
            m.sample_rate,
            master,
            analysis_path(&p.path),
        ],
    )?;
    let id = c.last_insert_rowid();
    c.execute("UPDATE content SET masterContentId = content_id WHERE content_id = ?", [id])?;
    Ok(id)
}

fn write_cues(c: &Connection, content: i64, p: &Placed) -> Result<()> {
    c.execute("DELETE FROM cue WHERE content_id = ?", [content])?;
    for cue in &p.track.cues {
        let kind = match cue.kind {
            CueKind::Hot(n) if n < 8 => n as i64 + 1,
            CueKind::Hot(_) => continue,
            CueKind::Memory => 0,
        };
        let frames = |t: f64| (t * 150.0).round() as i64;
        let usec = |t: f64| (t * 1e6).round() as i64;
        c.execute(
            "INSERT INTO cue (content_id, kind, colorTableIndex, cueComment, isActiveLoop, beatLoopNumerator,
                beatLoopDenominator, inUsec, outUsec, in150FramePerSec, out150FramePerSec, inMpegFrameNumber,
                outMpegFrameNumber, inMpegAbs, outMpegAbs, inDecodingStartFramePosition, outDecodingStartFramePosition,
                inFileOffsetInBlock, outFileOffsetInBlock, inNumberOfSampleInBlock, outNumberOfSampleInBlock)
             VALUES (?, ?, 0, ?, 0, 0, 0, ?, ?, ?, ?, 0,0,0,0,0,0,0,0,0,0)",
            params![
                content,
                kind,
                cue.label,
                usec(cue.time),
                cue.loop_end.map_or(-1, usec),
                frames(cue.time),
                cue.loop_end.map_or(-1, frames),
            ],
        )?;
    }
    Ok(())
}
