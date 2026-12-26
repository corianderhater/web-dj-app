use crate::{LibraryKind, RbLibrary, RbPlaylist, RbTrack, pdb_path};
use anyhow::{Context, Result};
use core_model::Key;
use fallible_iterator::FallibleIterator;
use rekordcrate::device::PlaylistNode;
use rekordcrate::pdb::io::Database;
use rekordcrate::pdb::{DatabaseType, Track as PdbTrack};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

pub fn read(root: &Path) -> Result<RbLibrary> {
    let file = pdb_path(root);
    let bytes = std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
    // The high-level API leaves out the analysis path, so read that from the rows.
    let mut db = Database::open_non_persistent(Cursor::new(bytes), DatabaseType::Plain)
        .context("export.pdb is damaged or not a Rekordbox library")?;
    let analysis: HashMap<u32, String> = db
        .iter_rows::<PdbTrack>()?
        .map(|t| Ok((t.id.0, t.offsets.inner.analyze_path.clone().into_string().unwrap_or_default())))
        .collect()?;

    let mut export = rekordcrate::DeviceExport::open(root).context("export.pdb could not be read")?;
    let tracks = export
        .tracks()?
        .into_iter()
        .map(|(id, t)| RbTrack {
            id: id.0,
            analysis_path: analysis.get(&id.0).cloned().unwrap_or_default(),
            path: t.file_path,
            title: t.title,
            artist: t.artist,
            album: t.album,
            genre: t.genre,
            comment: t.comment,
            key: Key::parse(&t.key),
            bpm: t.tempo as f64,
            duration: t.duration_secs as f64,
            year: t.year,
            track_number: t.track_number,
            sample_rate: t.sample_rate,
            bitrate: t.bitrate,
            bit_depth: t.sample_depth,
            file_size: t.file_size as u64,
        })
        .collect();

    let mut playlists = Vec::new();
    let mut stack: Vec<(Vec<String>, PlaylistNode)> =
        export.playlists()?.into_iter().rev().map(|n| (vec![], n)).collect();
    while let Some((mut path, node)) = stack.pop() {
        match node {
            PlaylistNode::Folder(f) => {
                path.push(f.name);
                stack.extend(f.children.into_iter().rev().map(|c| (path.clone(), c)));
            }
            PlaylistNode::Playlist(p) => {
                path.push(p.name);
                let tracks = export.playlist_tracks(p.id)?.into_iter().map(|t| t.0).collect();
                playlists.push(RbPlaylist { path, tracks });
            }
        }
    }
    Ok(RbLibrary { kind: LibraryKind::DeviceLibrary, tracks, playlists })
}
