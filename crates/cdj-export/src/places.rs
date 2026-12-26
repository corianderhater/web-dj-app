//! Decides where playlists go on a stick that may already have some.

use crate::ExportPlaylist;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// A folder or playlist that is already on the stick.
pub struct Node<I> {
    pub parent: I,
    pub name: String,
    /// Set for folders.
    pub folder: Option<I>,
}

/// Makes the folders that are missing, and returns the folder and a free name for each
/// playlist. Folders that are there are used again; playlists are never replaced.
pub fn places<I: Copy + Eq + Hash>(
    root: I,
    there: Vec<Node<I>>,
    playlists: &[ExportPlaylist],
    mut make: impl FnMut(&str, I) -> Result<I>,
) -> Result<Vec<(I, String)>> {
    let mut folders: HashMap<(I, String), I> = HashMap::new();
    let mut taken: HashMap<I, HashSet<String>> = HashMap::new();
    for n in there {
        match n.folder {
            Some(id) => drop(folders.entry((n.parent, n.name)).or_insert(id)),
            None => drop(taken.entry(n.parent).or_default().insert(n.name)),
        }
    }
    // By name, as the app shows them. A folder sorts in front of what is inside it.
    let mut paths: Vec<&[String]> = playlists.iter().map(|p| &p.folders[..]).collect();
    paths.sort_by_cached_key(|p| p.iter().map(|n| n.to_lowercase()).collect::<Vec<_>>());
    let mut ids = HashMap::new();
    for path in paths {
        let mut at = root;
        for name in path {
            let key = (at, name.clone());
            at = match folders.get(&key) {
                Some(id) => *id,
                None => {
                    let id = make(name, at)?;
                    folders.insert(key, id);
                    id
                }
            };
        }
        ids.insert(path, at);
    }
    Ok(playlists
        .iter()
        .map(|p| {
            let at = ids[&p.folders[..]];
            let taken = taken.entry(at).or_default();
            let name = free_name(&p.name, taken);
            taken.insert(name.clone());
            (at, name)
        })
        .collect())
}

fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let name = if name.trim().is_empty() { "Playlist" } else { name };
    (1..)
        .map(|n| if n == 1 { name.to_string() } else { format!("{name} ({n})") })
        .find(|n| !taken.contains(n))
        .expect("an unused number always exists")
}
