//! Writes a USB stick that CDJs and XDJs read as if Rekordbox had made it.
//!
//! Both libraries are written: the Device Library (`export.pdb`) for older players
//! and OneLibrary (`exportLibrary.db`) for newer ones. An existing library on the
//! stick is added to, never replaced, and is backed up first. The databases are
//! written last, so an interrupted export leaves the old library working.

mod aiff;
mod anlz;
mod onelib;
mod places;
mod verify;

pub use verify::verify;

use anyhow::{Context, Result, bail};
use core_model::{Cue, Grid, TrackMeta, Waveform};
use rekordbox::{on_device, onelib_path, pdb_path};
use rekordcrate::device::layout::anlz_folder;
use places::{Node, places};
use rekordcrate::device::PlaylistNode;
use rekordcrate::pdb::PlaylistTreeNodeId;
use rekordcrate::util::FileType;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The user's local time.
pub fn now() -> chrono::DateTime<chrono::FixedOffset> {
    // WASI knows only UTC, so the page says how many minutes it is ahead or behind.
    #[cfg(target_os = "wasi")]
    {
        let minutes: i32 = std::env::var("UTC_OFFSET").ok().and_then(|m| m.parse().ok()).unwrap_or(0);
        let zone = chrono::FixedOffset::east_opt(minutes * 60).unwrap_or(chrono::FixedOffset::east_opt(0).expect("zero is valid"));
        chrono::Utc::now().with_timezone(&zone)
    }
    #[cfg(not(target_os = "wasi"))]
    chrono::Local::now().fixed_offset()
}

#[derive(Debug, Clone)]
pub struct ExportTrack {
    pub source: PathBuf,
    pub meta: TrackMeta,
    pub key: Option<core_model::Key>,
    pub grid: Grid,
    pub cues: Vec<Cue>,
    pub waveform: Waveform,
}

#[derive(Debug, Clone)]
pub struct ExportPlaylist {
    pub name: String,
    /// The folders it is in, outermost first.
    pub folders: Vec<String>,
    /// Indices into the exported tracks.
    pub tracks: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ExportOptions {
    /// Convert FLAC to 16-bit AIFF for players older than the CDJ-2000NXS2.
    pub flac_to_aiff: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub tracks: usize,
    pub copied: usize,
    pub already_there: usize,
    pub playlists: usize,
    /// Things the DJ should know, such as tracks that are not in 4/4.
    pub notes: Vec<String>,
    /// Anything the verification pass found missing or different.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

/// What this app wrote to the stick earlier, so it only ever rewrites its own files.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    /// Device path to size of the source file it came from.
    tracks: BTreeMap<String, u64>,
}

const OWN_DIR: &str = ".offline-dj";

/// One track as it ends up on the stick.
struct Placed<'a> {
    track: &'a ExportTrack,
    path: String,
    file_type: FileType,
    size: u64,
    bitrate: u32,
    bit_depth: u16,
    write_analysis: bool,
}

pub fn export(
    root: &Path,
    tracks: &[ExportTrack],
    playlists: &[ExportPlaylist],
    opts: ExportOptions,
    mut progress: impl FnMut(Progress) -> bool,
) -> Result<Report> {
    if !root.is_dir() {
        bail!("{} is not available", root.display());
    }
    let mut report = Report { tracks: tracks.len(), playlists: playlists.len(), ..Default::default() };
    let manifest_file = root.join(OWN_DIR).join("export.json");
    let mut manifest: Manifest =
        std::fs::read(&manifest_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (pdb, one) = (pdb_path(root), onelib_path(root));
    let had_pdb = pdb.exists();
    // Opened before anything is copied: a library that cannot be read must stop the export.
    let mut device = if had_pdb {
        rekordcrate::DeviceExport::open(root).context("the library already on this stick cannot be read")?
    } else {
        rekordcrate::DeviceExport::create(root)?
    };
    let known: HashSet<String> = device.tracks()?.into_iter().map(|t| t.1.file_path).collect();

    let total = tracks.len() + 1;
    let mut placed = Vec::with_capacity(tracks.len());
    let mut used: HashMap<String, usize> = HashMap::new();
    let tracks: Vec<Cow<ExportTrack>> = tracks.iter().map(on_rekordbox_time).collect();
    for (i, t) in tracks.iter().map(Cow::as_ref).enumerate() {
        if !progress(Progress { done: i, total, current: t.meta.title.clone() }) {
            bail!("export cancelled; the library on the stick was not changed");
        }
        let p = place(root, t, opts, &manifest, &known, &mut used, i, &mut report)
            .with_context(|| format!("could not export \"{}\"", t.meta.title))?;
        if p.write_analysis {
            anlz::write(root, &p.path, t).with_context(|| format!("could not write analysis for \"{}\"", t.meta.title))?;
        }
        manifest.tracks.insert(p.path.clone(), std::fs::metadata(&t.source)?.len());
        placed.push(p);
        note_meter(t, &mut report);
    }
    progress(Progress { done: tracks.len(), total, current: "Writing the library".into() });

    std::fs::create_dir_all(root.join(OWN_DIR))?;
    if had_pdb {
        backup(root)?;
    }
    write_pdb(&mut device, &placed, playlists)?;
    if had_pdb && !one.exists() {
        report.notes.push(
            "This stick has only the older Device Library, so OneLibrary was not added. Players that \
             need OneLibrary would otherwise see just the tracks from this export."
                .into(),
        );
    } else {
        onelib::write(&one, &placed, playlists)?;
    }
    std::fs::write(&manifest_file, serde_json::to_vec_pretty(&manifest)?)?;

    let expected: Vec<(String, u64, &ExportTrack, bool)> =
        placed.iter().map(|p| (p.path.clone(), p.size, p.track, p.write_analysis)).collect();
    report.problems = verify(root, &expected, playlists);
    progress(Progress { done: total, total, current: String::new() });
    Ok(report)
}

/// Players count time in MP3s the way Rekordbox does, which can differ from ours.
fn on_rekordbox_time(t: &ExportTrack) -> Cow<'_, ExportTrack> {
    let lag = decode::rekordbox_lag(&t.source);
    if lag == 0.0 {
        return Cow::Borrowed(t);
    }
    let mut t = t.clone();
    t.grid.shift(lag);
    t.waveform.shift(lag);
    for c in &mut t.cues {
        c.time += lag;
        c.loop_end = c.loop_end.map(|e| e + lag);
    }
    Cow::Owned(t)
}

fn note_meter(t: &ExportTrack, report: &mut Report) {
    let mut odd: Vec<String> =
        t.grid.sections.iter().filter(|s| s.meter.beats != 4).map(|s| s.meter.to_string()).collect();
    odd.dedup();
    if !odd.is_empty() {
        report.notes.push(format!(
            "\"{}\" is in {}. Players keep every beat in place but count its bars and loops in fours.",
            t.meta.title,
            odd.join(" and ")
        ));
    }
    if t.grid.is_empty() {
        report.notes.push(format!("\"{}\" has no beatgrid, so sync and quantise will not work with it.", t.meta.title));
    }
}

#[allow(clippy::too_many_arguments)]
fn place<'a>(
    root: &Path,
    t: &'a ExportTrack,
    opts: ExportOptions,
    manifest: &Manifest,
    known: &HashSet<String>,
    used: &mut HashMap<String, usize>,
    index: usize,
    report: &mut Report,
) -> Result<Placed<'a>> {
    let source_size = std::fs::metadata(&t.source).with_context(|| format!("{} is missing", t.source.display()))?.len();
    let ext = t.source.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let (file_type, convert) = match ext.as_str() {
        "mp3" => (FileType::Mp3, false),
        "m4a" | "aac" | "mp4" => (FileType::M4a, false),
        "flac" if !opts.flac_to_aiff => (FileType::Flac, false),
        "wav" | "wave" => (FileType::Wav, false),
        "aif" | "aiff" => (FileType::Aiff, false),
        // No player reads Ogg Vorbis, so it is always converted.
        _ => (FileType::Aiff, true),
    };
    let out_ext = if convert { "aiff" } else { ext.as_str() };
    let or = |s: &str, d: &str| if s.trim().is_empty() { d.to_string() } else { s.to_string() };
    let artist = safe_name(&or(&t.meta.artist, "UnknownArtist"), 60);
    let album = safe_name(&or(&t.meta.album, "UnknownAlbum"), 60);
    let stem = safe_name(&t.source.file_stem().unwrap_or_default().to_string_lossy(), 100);

    for attempt in 1..1000 {
        let name = if attempt == 1 { format!("{stem}.{out_ext}") } else { format!("{stem} ({attempt}).{out_ext}") };
        let path = format!("/Contents/{artist}/{album}/{name}");
        // FAT32 ignores case, so compare names the way the stick does.
        let folded = path.to_lowercase();
        if used.get(&folded).is_some_and(|&i| i != index) {
            continue;
        }
        let dest = on_device(root, &path);
        let ours = manifest.tracks.get(&path) == Some(&source_size);
        let exists = dest.metadata().ok();
        let same = match &exists {
            Some(m) if convert => ours && m.len() > 0,
            Some(m) => m.len() == source_size,
            None => false,
        };
        if exists.is_some() && !same {
            continue;
        }
        if same {
            report.already_there += 1;
        } else {
            std::fs::create_dir_all(dest.parent().expect("device paths have a folder"))?;
            // Written under another name first, so a pulled stick never keeps half a track.
            let part = dest.with_file_name(format!("{name}.part"));
            let r = if convert { aiff::convert(&t.source, &part) } else { std::fs::copy(&t.source, &part).map(|_| ()).map_err(Into::into) };
            if let Err(e) = r.and_then(|()| Ok(std::fs::rename(&part, &dest)?)) {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            report.copied += 1;
        }
        used.insert(folded, index);
        return Ok(Placed {
            track: t,
            size: dest.metadata()?.len(),
            bitrate: if convert { t.meta.sample_rate * 32 / 1000 } else { t.meta.bitrate },
            bit_depth: if convert { 16 } else { t.meta.bit_depth.max(16) },
            // A track Rekordbox put there keeps the analysis Rekordbox made.
            write_analysis: !known.contains(&path) || manifest.tracks.contains_key(&path),
            path,
            file_type,
        });
    }
    bail!("too many files with the same name")
}

/// Replaces characters FAT32 and exFAT refuse, and limits the length.
fn safe_name(s: &str, max: usize) -> String {
    let cleaned: String =
        s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).take(max).collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    if cleaned.is_empty() { "_".into() } else { cleaned.into() }
}

fn backup(root: &Path) -> Result<()> {
    let dir = root.join(OWN_DIR).join("backup").join(crate::now().format("%Y-%m-%d %H%M%S").to_string());
    std::fs::create_dir_all(&dir)?;
    let from = root.join("PIONEER").join("rekordbox");
    for f in ["export.pdb", "exportExt.pdb", "exportLibrary.db"] {
        if from.join(f).exists() {
            std::fs::copy(from.join(f), dir.join(f)).context("could not back up the existing library")?;
        }
    }
    Ok(())
}

fn write_pdb(d: &mut rekordcrate::DeviceExport, placed: &[Placed], playlists: &[ExportPlaylist]) -> Result<()> {
    let today = crate::now().format("%Y-%m-%d").to_string();
    let mut ids = Vec::with_capacity(placed.len());
    for p in placed {
        let m = &p.track.meta;
        let out = d.add_track(&rekordcrate::device::Track {
            title: m.title.clone(),
            artist: m.artist.clone(),
            album: m.album.clone(),
            genre: m.genre.clone(),
            key: p.track.key.map(|k| k.name().to_string()).unwrap_or_default(),
            comment: m.comment.chars().take(200).collect(),
            date_added: today.clone(),
            filename: p.path.rsplit('/').next().unwrap_or_default().to_string(),
            file_path: p.path.clone(),
            tempo: first_bpm(&p.track.grid) as f32,
            bitrate: p.bitrate,
            sample_rate: m.sample_rate,
            sample_depth: p.bit_depth,
            duration_secs: m.duration.round().min(65535.0) as u16,
            file_size: p.size.min(u32::MAX as u64) as u32,
            track_number: m.track_number,
            year: m.year,
            file_type: p.file_type.clone(),
            autoload_hotcues: true,
            ..Default::default()
        })?;
        ids.push(out.id);
    }
    let top = PlaylistTreeNodeId::root();
    let mut there = Vec::new();
    let mut open: Vec<_> = d.playlists()?.into_iter().map(|n| (top, n)).collect();
    while let Some((parent, n)) = open.pop() {
        there.push(match n {
            PlaylistNode::Folder(f) => {
                open.extend(f.children.into_iter().map(|c| (f.id, c)));
                Node { parent, name: f.name, folder: Some(f.id) }
            }
            PlaylistNode::Playlist(p) => Node { parent, name: p.name, folder: None },
        });
    }
    let places = places(top, there, playlists, |name, parent| Ok(d.create_playlist_folder(name, parent)?))?;
    for (p, (folder, name)) in playlists.iter().zip(places) {
        let id = d.create_playlist(&name, folder)?;
        for &t in &p.tracks {
            d.add_track_to_playlist(id, ids[t])?;
        }
    }
    d.save().context("could not write export.pdb")
}

pub(crate) fn first_bpm(g: &Grid) -> f64 {
    g.sections.first().map_or(0.0, |s| s.bpm)
}

pub(crate) fn analysis_path(audio: &str) -> String {
    format!("/PIONEER/USBANLZ/{}/ANLZ0000.DAT", anlz_folder(audio))
}
