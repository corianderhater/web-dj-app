use crate::{ExportPlaylist, ExportTrack, analysis_path, anlz};
use core_model::CueKind;
use rekordbox::{RbLibrary, on_device, onelib, onelib_path, pdb_path, read_anlz};
use std::collections::HashMap;
use std::path::Path;

/// Reads the stick back with our own importer and lists everything that is missing or
/// different. `expected` holds device path, file size, the track, and whether this
/// export wrote its analysis.
pub fn verify(root: &Path, expected: &[(String, u64, &ExportTrack, bool)], playlists: &[ExportPlaylist]) -> Vec<String> {
    let mut problems = Vec::new();
    if pdb_path(root).exists() {
        match rekordbox::read_device(root) {
            Ok(l) => check_library("Device Library", &l, expected, playlists, &mut problems),
            Err(e) => problems.push(format!("The Device Library cannot be read back: {e:#}")),
        }
    } else {
        problems.push("export.pdb was not written.".into());
    }
    if onelib_path(root).exists() {
        match onelib::read(&onelib_path(root)) {
            Ok(l) => check_library("OneLibrary", &l, expected, playlists, &mut problems),
            Err(e) => problems.push(format!("OneLibrary cannot be read back: {e:#}")),
        }
    }
    for (path, size, t, wrote) in expected {
        let title = &t.meta.title;
        match on_device(root, path).metadata() {
            Ok(m) if m.len() == *size && *size > 0 => {}
            Ok(m) => problems.push(format!("\"{title}\": the audio file has {} bytes instead of {size}.", m.len())),
            Err(_) => problems.push(format!("\"{title}\": the audio file is missing.")),
        }
        if !wrote {
            continue;
        }
        let entry = rekordbox::RbTrack { path: path.clone(), analysis_path: analysis_path(path), ..Default::default() };
        let a = match read_anlz(root, &entry) {
            Ok(a) => a,
            Err(e) => {
                problems.push(format!("\"{title}\": the analysis cannot be read back: {e:#}"));
                continue;
            }
        };
        let want = anlz::beats(&t.grid, t.meta.duration);
        let moved = match &a.grid {
            Some(g) => {
                let g = g.compile();
                let first = g.pulse_at(want.first().map_or(0.0, |b| b.time as f64 / 1000.0)).round();
                want.iter().enumerate().filter(|(i, b)| (g.time_of(first + *i as f64) - b.time as f64 / 1000.0).abs() > 0.003).count()
            }
            None => want.len(),
        };
        if moved > 0 {
            problems.push(format!("\"{title}\": {moved} of {} beats are not where they should be.", want.len()));
        }
        let exported = t.cues.iter().filter(|c| !matches!(c.kind, CueKind::Hot(n) if n >= 8)).count();
        if a.cues.len() != exported {
            problems.push(format!("\"{title}\": {} of {exported} cues were written.", a.cues.len()));
        }
        if a.waveform.is_none_or(|w| w.columns.len() != t.waveform.columns.len()) {
            problems.push(format!("\"{title}\": the waveform is incomplete."));
        }
    }
    problems
}

fn check_library(
    name: &str,
    lib: &RbLibrary,
    expected: &[(String, u64, &ExportTrack, bool)],
    playlists: &[ExportPlaylist],
    problems: &mut Vec<String>,
) {
    let by_path: HashMap<&str, u32> = lib.tracks.iter().map(|t| (t.path.as_str(), t.id)).collect();
    for (path, _, t, _) in expected {
        if !by_path.contains_key(path.as_str()) {
            problems.push(format!("{name}: \"{}\" is missing.", t.meta.title));
        }
    }
    for p in playlists {
        let mut want: Vec<Option<u32>> =
            p.tracks.iter().map(|&i| by_path.get(expected[i].0.as_str()).copied()).collect();
        let same = |have: &[u32]| have.len() == want.len() && have.iter().zip(&want).all(|(a, b)| Some(*a) == *b);
        // The newest list with this name in its folder, possibly numbered, is at the end.
        let named = |path: &[String]| {
            path.split_last().is_some_and(|(n, folders)| folders == p.folders && (n.starts_with(p.name.as_str()) || p.name.trim().is_empty()))
        };
        let candidates = || lib.playlists.iter().rev().filter(|l| named(&l.path));
        if candidates().any(|l| same(&l.tracks)) {
            continue;
        }
        // OneLibrary keeps only the first of repeated tracks.
        let mut seen = std::collections::HashSet::new();
        want.retain(|t| seen.insert(*t));
        let ok = candidates().any(|l| l.tracks.len() == want.len() && l.tracks.iter().zip(&want).all(|(a, b)| Some(*a) == *b));
        if !ok {
            problems.push(format!("{name}: playlist \"{}\" is missing, incomplete or in the wrong folder.", p.name));
        }
    }
}
