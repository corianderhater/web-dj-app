//! Changes to tags, playlists and their folders, as the UI sends them.

use crate::Session;
use anyhow::Result;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum TagEdit {
    Create { name: String, tracks: Vec<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Set { id: i64, tracks: Vec<i64>, on: bool },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum PlaylistEdit {
    Create { name: String, tracks: Vec<i64>, folder: Option<i64> },
    Place { id: i64, folder: Option<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Add { id: i64, tracks: Vec<i64> },
    Remove { id: i64, entries: Vec<i64> },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum FolderEdit {
    Create { name: String, folder: Option<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Place { id: i64, folder: Option<i64> },
}

impl Session {
    pub fn edit_tag(&self, edit: TagEdit) -> Result<()> {
        let l = self.library();
        match edit {
            TagEdit::Create { name, tracks } => l.create_tag(&name).and_then(|id| l.set_tag(id, &tracks, true)),
            TagEdit::Rename { id, name } => l.rename_tag(id, &name),
            TagEdit::Delete { id } => l.delete_tag(id),
            TagEdit::Set { id, tracks, on } => l.set_tag(id, &tracks, on),
        }
    }

    /// Returns the playlist that was made, if any.
    pub fn edit_playlist(&self, edit: PlaylistEdit) -> Result<Option<i64>> {
        let l = self.library();
        let mut made = None;
        match edit {
            PlaylistEdit::Create { name, tracks, folder } => l.create_playlist_with(&name, &tracks).and_then(|id| {
                made = Some(id);
                l.move_playlist(id, folder)
            }),
            PlaylistEdit::Place { id, folder } => l.move_playlist(id, folder),
            PlaylistEdit::Rename { id, name } => l.rename_playlist(id, &name),
            PlaylistEdit::Delete { id } => l.delete_playlist(id),
            PlaylistEdit::Add { id, tracks } => l.add_to_playlist(id, &tracks),
            PlaylistEdit::Remove { id, entries } => l.remove_from_playlist(id, &entries),
        }?;
        Ok(made)
    }

    pub fn edit_playlist_folder(&self, edit: FolderEdit) -> Result<()> {
        let l = self.library();
        match edit {
            FolderEdit::Create { name, folder } => l.create_playlist_folder(&name, folder).map(drop),
            FolderEdit::Rename { id, name } => l.rename_playlist_folder(id, &name),
            FolderEdit::Delete { id } => l.delete_playlist_folder(id),
            FolderEdit::Place { id, folder } => l.move_playlist_folder(id, folder),
        }
    }
}
