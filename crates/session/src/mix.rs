//! The playlist of a finished recording, and saving it as a table.

use crate::Entry;
use anyhow::{Context, Result};
use engine::DECKS;
use library::Library;
use rust_xlsxwriter::{Format, Workbook};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What was played in a recording. The last one is kept in the library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mix {
    pub title: String,
    /// Where the recording is.
    pub dir: PathBuf,
    pub seconds: f64,
    pub tracks: Vec<MixTrack>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixTrack {
    pub id: i64,
    /// Seconds from the beginning of the recording.
    pub start: f64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: u16,
    pub duration: f64,
    pub bpm: Option<f64>,
    pub meter: Option<String>,
    pub key: Option<String>,
    pub camelot: Option<String>,
    pub path: String,
}

impl MixTrack {
    /// Reads the library now, because the analysis may have finished after the track began.
    pub(crate) fn of(e: &Entry, library: &Library) -> Self {
        let known = Self { id: e.id, start: e.start, title: e.title.clone(), artist: e.artist.clone(), ..Default::default() };
        let Ok(r) = library.row(e.id) else { return known };
        Self {
            album: r.album,
            genre: r.genre,
            year: r.year,
            duration: r.duration,
            bpm: r.bpm,
            meter: r.meter,
            key: r.key,
            camelot: r.camelot,
            path: r.path,
            ..known
        }
    }
}

impl Mix {
    /// Adds the part that was recorded after the sound device changed.
    pub(crate) fn join(mut self, next: Mix) -> Mix {
        let last: Vec<i64> = self.tracks.iter().rev().take(DECKS).map(|t| t.id).collect();
        for mut t in next.tracks {
            // Tracks that were playing during the change are already listed.
            if t.start < 1.0 && last.contains(&t.id) {
                continue;
            }
            t.start += self.seconds;
            self.tracks.push(t);
        }
        self.seconds += next.seconds;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableFormat {
    Xlsx,
    Csv,
    Txt,
}

impl TableFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Xlsx => "xlsx",
            Self::Csv => "csv",
            Self::Txt => "txt",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Xlsx => "Excel workbook",
            Self::Csv => "CSV table",
            Self::Txt => "Text",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Number(f64),
    Text(String),
}

impl std::fmt::Display for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Number(n) => n.fmt(f),
            Self::Text(t) => t.fmt(f),
        }
    }
}

/// The chosen columns of a playlist, as shown on screen.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<Option<Cell>>>,
}

impl Table {
    pub fn save(&self, path: &Path, format: TableFormat) -> Result<()> {
        let bytes = match format {
            TableFormat::Xlsx => self.xlsx()?,
            TableFormat::Csv => self.csv().into_bytes(),
            TableFormat::Txt => self.text().into_bytes(),
        };
        std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
    }

    fn xlsx(&self) -> Result<Vec<u8>> {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.set_name("Playlist")?;
        let bold = Format::new().set_bold();
        for (c, h) in self.header.iter().enumerate() {
            sheet.write_string_with_format(0, c as u16, h, &bold)?;
        }
        for (r, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let (r, c) = (r as u32 + 1, c as u16);
                match cell {
                    Some(Cell::Number(n)) => sheet.write_number(r, c, *n)?,
                    // Never as a formula, whatever the title begins with.
                    Some(Cell::Text(t)) => sheet.write_string(r, c, t)?,
                    None => continue,
                };
            }
        }
        sheet.set_freeze_panes(1, 0)?;
        sheet.autofit();
        Ok(book.save_to_buffer()?)
    }

    fn csv(&self) -> String {
        let quote = |s: String| {
            if s.contains([',', ';', '"', '\r', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
        };
        // The byte order mark makes Excel read names such as "Żółw" correctly.
        let mut s = String::from("\u{feff}");
        s += &self.header.iter().cloned().map(quote).collect::<Vec<_>>().join(",");
        s += "\r\n";
        for row in &self.rows {
            let cells: Vec<_> = row.iter().map(|c| c.as_ref().map(|c| quote(c.to_string())).unwrap_or_default()).collect();
            s += &cells.join(",");
            s += "\r\n";
        }
        s
    }

    /// One line per track, ready to paste into a post. Unknown values are left out.
    fn text(&self) -> String {
        let line = |row: &Vec<Option<Cell>>| {
            let cells: Vec<_> = row.iter().flatten().map(|c| c.to_string().replace(['\r', '\n'], " ")).collect();
            cells.join(" - ") + "\n"
        };
        self.rows.iter().map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables() {
        let t = |s: &str| Some(Cell::Text(s.into()));
        let table = Table {
            header: ["#", "Artist", "Title", "BPM"].map(String::from).to_vec(),
            rows: vec![
                vec![Some(Cell::Number(1.0)), t("Żółw, Ana"), t("One \"live\""), Some(Cell::Number(127.98))],
                vec![Some(Cell::Number(2.0)), None, t("=1+1"), None],
            ],
        };
        assert_eq!(table.csv(), "\u{feff}#,Artist,Title,BPM\r\n1,\"Żółw, Ana\",\"One \"\"live\"\"\",127.98\r\n2,,=1+1,\r\n");
        assert_eq!(table.text(), "1 - Żółw, Ana - One \"live\" - 127.98\n2 - =1+1\n");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.xlsx");
        table.save(&path, TableFormat::Xlsx).unwrap();
        assert!(std::fs::read(&path).unwrap().starts_with(b"PK"));
    }

    #[test]
    fn parts_join_without_repeating_running_tracks() {
        let m = |seconds, tracks: &[(i64, f64)]| Mix {
            seconds,
            tracks: tracks.iter().map(|&(id, start)| MixTrack { id, start, ..Default::default() }).collect(),
            ..Default::default()
        };
        let j = m(100.0, &[(1, 0.0), (2, 90.0)]).join(m(50.0, &[(1, 0.0), (2, 0.0), (3, 20.0), (1, 40.0)]));
        assert_eq!(j, m(150.0, &[(1, 0.0), (2, 90.0), (3, 120.0), (1, 140.0)]));
    }

    #[test]
    fn a_track_that_left_the_library_keeps_its_name() {
        let e = Entry { start: 5.0, id: 7, artist: "Ana".into(), title: "One".into() };
        let t = MixTrack::of(&e, &Library::in_memory().unwrap());
        assert_eq!((t.id, t.start, t.artist.as_str(), t.title.as_str()), (7, 5.0, "Ana", "One"));
    }
}
