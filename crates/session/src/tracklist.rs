use engine::DECKS;
use engine::record::RecordedFile;
use std::fmt::Write;

/// Ignore anything heard for less than this, such as a fader bumped by accident.
const MIN_AUDIBLE: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Seconds of recording.
    pub start: f64,
    pub id: i64,
    pub artist: String,
    pub title: String,
}

/// Notes when tracks become audible during a recording.
#[derive(Debug, Default)]
pub struct Tracklist {
    pub entries: Vec<Entry>,
    since: [Option<(i64, f64)>; DECKS],
    listed: [Option<i64>; DECKS],
}

impl Tracklist {
    /// Call often. `audible` is the track heard from this deck, if any.
    pub fn update(&mut self, deck: usize, now: f64, audible: Option<(i64, &str, &str)>) {
        let Some((id, artist, title)) = audible else {
            self.since[deck] = None;
            return;
        };
        let start = match self.since[deck] {
            Some((i, t)) if i == id => t,
            _ => now,
        };
        self.since[deck] = Some((id, start));
        // A track that is faded out and back in is still one entry.
        if now - start >= MIN_AUDIBLE && self.listed[deck] != Some(id) {
            self.listed[deck] = Some(id);
            let e = Entry { start, id, artist: artist.into(), title: title.into() };
            let at = self.entries.partition_point(|x| x.start <= start);
            self.entries.insert(at, e);
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        for e in &self.entries {
            let t = e.start as u64;
            let _ = match t / 3600 {
                0 => write!(s, "{:02}:{:02}", t / 60, t % 60),
                h => write!(s, "{h}:{:02}:{:02}", t / 60 % 60, t % 60),
            };
            let _ = writeln!(s, "  {}", name(e));
        }
        s
    }

    /// A cue sheet covering all files of the recording. Times restart with each file.
    pub fn cue_sheet(&self, title: &str, files: &[RecordedFile], sample_rate: u32) -> String {
        let clean = |s: &str| s.replace('"', "'").replace(['\r', '\n'], " ");
        // The byte order mark makes players read names such as "Żółw" correctly.
        let mut s = format!("\u{feff}TITLE \"{}\"\r\n", clean(title));
        let mut n = 0;
        let mut playing: Option<&Entry> = None;
        for f in files {
            let from = f.start as f64 / sample_rate as f64;
            let to = from + f.frames as f64 / sample_rate as f64;
            let file = f.path.file_name().unwrap_or_default().to_string_lossy();
            let _ = write!(s, "FILE \"{}\" WAVE\r\n", clean(&file));
            let mut inside: Vec<(&Entry, f64)> =
                self.entries.iter().filter(|e| e.start >= from && e.start < to).map(|e| (e, e.start - from)).collect();
            // Every file has to begin with a track, so the running one is listed again.
            if let Some(p) = playing
                && inside.first().is_none_or(|x| x.1 > 0.0)
            {
                inside.insert(0, (p, 0.0));
            }
            for (i, (e, at)) in inside.iter().enumerate() {
                n += 1;
                let _ = write!(s, "  TRACK {n:02} AUDIO\r\n    TITLE \"{}\"\r\n", clean(&e.title));
                if !e.artist.is_empty() {
                    let _ = write!(s, "    PERFORMER \"{}\"\r\n", clean(&e.artist));
                }
                if i == 0 && *at > 0.0 {
                    s.push_str("    INDEX 00 00:00:00\r\n");
                }
                let fr = (at * 75.0) as u64;
                let _ = write!(s, "    INDEX 01 {:02}:{:02}:{:02}\r\n", fr / 4500, fr / 75 % 60, fr % 75);
                playing = Some(e);
            }
        }
        s
    }
}

fn name(e: &Entry) -> String {
    if e.artist.is_empty() { e.title.clone() } else { format!("{} - {}", e.artist, e.title) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_audible_tracks_once() {
        let mut t = Tracklist::default();
        for i in 0..=6000 {
            let now = i as f64 * 0.1;
            t.update(0, now, (now < 300.0).then_some((1, "Ana", "One \"live\"")));
            // A one second bump at 100 s, then the real start at 290.5 s with a short dip.
            let b = (100.0..101.0).contains(&now) || (now >= 290.5 && !(400.0..402.0).contains(&now));
            t.update(1, now, b.then_some((2, "", "Two")));
        }
        assert_eq!(t.text(), "00:00  Ana - One \"live\"\n04:50  Two\n");
        let f = |p: &str, start: u64, frames: u64| RecordedFile { path: p.into(), start, frames };
        let c = t.cue_sheet("Set", &[f("a.wav", 0, 200 * 48000), f("b.wav", 200 * 48000, 400 * 48000)], 48000);
        assert_eq!(c.matches("TRACK").count(), 3);
        assert!(c.contains("TITLE \"One 'live'\""));
        let b = &c[c.find("b.wav").unwrap()..];
        assert!(b.contains("INDEX 01 00:00:00") && b.contains("TRACK 03") && b.contains("INDEX 01 01:30:37"), "{b}");
    }
}
