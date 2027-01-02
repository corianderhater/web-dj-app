use serde::Serialize;
use soulseek_rs::{SearchResult, SharedDirectory};
use std::cmp::Reverse;
use std::path::Path;

/// What the other user's program says about the file. Nobody has checked it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Lossless,
    /// 320 kbps or more.
    High,
    Low,
    Unknown,
}

/// A file somebody offers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub user: String,
    /// The file's full name on the other side, which is also how to ask for it.
    pub path: String,
    pub name: String,
    pub folder: String,
    pub size: u64,
    pub format: String,
    pub quality: Quality,
    /// In kbps.
    pub bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub seconds: Option<u32>,
    pub free_slot: bool,
    /// The user's usual upload speed in bytes per second.
    pub speed: u32,
    /// This system cannot store a file of this name.
    pub blocked: bool,
}

impl Hit {
    /// The files in one user's answer that this app can play.
    pub(crate) fn from_answer(r: &SearchResult) -> impl Iterator<Item = Self> {
        r.files.iter().filter_map(|f| {
            let hit = Self::of(&r.username, &f.name, f.size, |n| f.attribs.get(&n).copied())?;
            Some(Self { free_slot: r.slots > 0, speed: r.speed, ..hit })
        })
    }

    /// The files in a user's folder, and in the folders in it if they sent those too,
    /// that this app can play. In the order of their names, each one once. A listing
    /// does not say how soon or how fast the user can send.
    pub(crate) fn from_folder(user: &str, asked: &str, dirs: &[SharedDirectory]) -> Vec<Self> {
        let between = if asked.contains('/') && !asked.contains('\\') { '/' } else { '\\' };
        let files = dirs.iter().flat_map(|d| d.files.iter().map(move |f| (d, f)));
        let mut hits: Vec<_> = files
            .filter_map(|(d, f)| {
                let folder = d.name.trim_end_matches(['\\', '/']);
                Self::of(user, &format!("{folder}{between}{}", f.name), f.size, |n| f.attribute(n))
            })
            .collect();
        hits.sort_by(|a, b| split(&a.path).cmp(&split(&b.path)));
        hits.dedup_by(|a, b| a.path == b.path);
        hits
    }

    fn of(user: &str, path: &str, size: u64, attribute: impl Fn(u32) -> Option<u32>) -> Option<Self> {
        let (folder, name) = split(path);
        if size == 0 || !decode::is_audio_file(Path::new(name)) {
            return None;
        }
        let attribute = |n: u32| attribute(n).filter(|v| *v > 0);
        let format = name.rsplit_once('.')?.1.to_ascii_uppercase();
        let seconds = attribute(1);
        // A little high, because tags and artwork count as sound here.
        let guess = || seconds.map(|s| (size.saturating_mul(8) / 1000 / u64::from(s)).min(u64::from(u32::MAX)) as u32);
        let bitrate = attribute(0).or_else(guess);
        let quality = match (format.as_str(), bitrate) {
            ("FLAC" | "WAV" | "WAVE" | "AIF" | "AIFF" | "AIFC", _) => Quality::Lossless,
            // ALAC. No AAC file comes near this.
            ("M4A" | "MP4", Some(600..)) => Quality::Lossless,
            (_, Some(320..)) => Quality::High,
            (_, Some(_)) => Quality::Low,
            (_, None) => Quality::Unknown,
        };
        Some(Self {
            user: user.into(),
            path: path.into(),
            name: name.into(),
            folder: split(folder).1.into(),
            size,
            format,
            quality,
            bitrate,
            sample_rate: attribute(4),
            bit_depth: attribute(5),
            seconds,
            free_slot: false,
            speed: 0,
            blocked: safe_name(path).is_none(),
        })
    }

    pub fn good(&self) -> bool {
        self.quality <= Quality::High
    }
}

/// Best first: quality, then who is likely to send soonest. Keeps up to `limit` good
/// files and as many others, so that good ones are not all there is to show.
pub fn best(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| {
        let key = |h: &Hit| (h.blocked, h.quality, Reverse(h.free_slot), Reverse(h.speed));
        key(a).cmp(&key(b)).then_with(|| (&a.user, &a.path).cmp(&(&b.user, &b.path)))
    });
    let (mut good, mut other) = (0, 0);
    hits.retain(|h| {
        let n = if h.good() { &mut good } else { &mut other };
        *n += 1;
        *n <= limit
    });
    hits
}

/// The part before and after the last separator, which is `\` for nearly everybody.
pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once(['\\', '/']).unwrap_or(("", path))
}

/// The name a file from another user gets on this disk, or `None` if it cannot have
/// it. Strangers choose these names, and on Windows `C:x.flac` is not even in the
/// folder it is put in.
pub fn safe_name(path: &str) -> Option<&str> {
    let name = split(path).1;
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| n.chars().count() == 1 && !n.starts_with(|c: char| c.is_ascii_alphabetic())));
    let bad = name.is_empty()
        || name.len() > 230
        || name.starts_with("..")
        || name == "."
        || name.chars().any(char::is_control)
        || (cfg!(windows) && (device || name.contains(['<', '>', ':', '"', '|', '?', '*']) || name.ends_with(['.', ' '])));
    (!bad).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soulseek_rs::{File, SharedFileEntry};

    type Files<'a> = &'a [(&'a str, u64, &'a [(u32, u32)])];

    fn answer(user: &str, slots: u8, speed: u32, files: Files) -> SearchResult {
        let file = |f: &(&str, u64, &[(u32, u32)])| File {
            username: user.into(),
            name: f.0.into(),
            size: f.1,
            attribs: f.2.iter().copied().collect(),
        };
        SearchResult {
            token: 1,
            files: files.iter().map(file).collect(),
            slots,
            speed,
            username: user.into(),
        }
    }

    fn hits(a: &[SearchResult]) -> Vec<Hit> {
        a.iter().flat_map(Hit::from_answer).collect()
    }

    #[test]
    fn reads_an_answer() {
        let a = answer("ann", 1, 9, &[
            (r"@@x\Music\Some Album\01 Song.flac", 30_000_000, &[(1, 200), (4, 44100), (5, 16)]),
            (r"@@x\Music\Some Album\cover.jpg", 1000, &[]),
            (r"@@x\Music\empty.mp3", 0, &[(0, 320)]),
        ]);
        let h = hits(&[a]);
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].name.as_str(), h[0].folder.as_str(), h[0].format.as_str()), ("01 Song.flac", "Some Album", "FLAC"));
        assert_eq!((h[0].quality, h[0].sample_rate, h[0].bit_depth), (Quality::Lossless, Some(44100), Some(16)));
        assert_eq!(h[0].bitrate, Some(1200));
    }

    #[test]
    fn reads_a_folder() {
        let file = |name: &str, size| SharedFileEntry { name: name.into(), size, attributes: vec![(0, 320), (1, 60)] };
        let dirs = [
            SharedDirectory { name: r"x\Album\CD2".into(), files: vec![file("01 c.mp3", 9)] },
            SharedDirectory { name: r"x\Album".into(), files: vec![file("02 b.mp3", 9), file("cover.jpg", 9), file("01 a.mp3", 9), file("02 b.mp3", 9)] },
        ];
        let h = Hit::from_folder("ann", r"x\Album", &dirs);
        let paths: Vec<_> = h.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(paths, [r"x\Album\01 a.mp3", r"x\Album\02 b.mp3", r"x\Album\CD2\01 c.mp3"]);
        assert_eq!((h[0].user.as_str(), h[0].folder.as_str(), h[0].quality, h[0].seconds), ("ann", "Album", Quality::High, Some(60)));
        let dirs = [SharedDirectory { name: "x/Album".into(), files: vec![file("a.mp3", 9)] }];
        assert_eq!(Hit::from_folder("ann", "x/Album", &dirs)[0].path, "x/Album/a.mp3");
    }

    #[test]
    fn quality_from_what_is_known() {
        let q = |name: &str, size: u64, at: &[(u32, u32)]| hits(&[answer("a", 1, 0, &[(name, size, at)])])[0].quality;
        assert_eq!(q("a.mp3", 1, &[(0, 320)]), Quality::High);
        assert_eq!(q("a.mp3", 1, &[(0, 192)]), Quality::Low);
        // 100 seconds of 320 kbps with a little artwork, and no bitrate given.
        assert_eq!(q("a.mp3", 4_050_000, &[(1, 100)]), Quality::High);
        assert_eq!(q("a.mp3", 2_400_000, &[(1, 100)]), Quality::Low);
        assert_eq!(q("a.mp3", 4_000_000, &[]), Quality::Unknown);
        assert_eq!(q("a.m4a", 1, &[(0, 900)]), Quality::Lossless);
        assert_eq!(q("a.m4a", 1, &[(0, 256)]), Quality::Low);
    }

    #[test]
    fn best_first() {
        let mp3: Files = &[("a.mp3", 5, &[(0, 320)])];
        let flac: Files = &[("a.flac", 5, &[])];
        let poor: Files = &[("a.mp3", 5, &[(0, 128)])];
        let all = hits(&[
            answer("poor", 1, 99, poor),
            answer("busy", 0, 99, flac),
            answer("slow", 1, 1, flac),
            answer("fast", 1, 50, flac),
            answer("mp3", 1, 99, mp3),
        ]);
        let users = |h: Vec<Hit>| h.into_iter().map(|h| h.user).collect::<Vec<_>>();
        assert_eq!(users(best(all.clone(), 10)), ["fast", "slow", "busy", "mp3", "poor"]);
        assert_eq!(users(best(all, 2)), ["fast", "slow", "poor"]);
    }

    #[test]
    fn names_from_strangers() {
        assert_eq!(safe_name(r"@@a\b\Artist - Title.flac"), Some("Artist - Title.flac"));
        assert_eq!(safe_name("a/b/Żółw.mp3"), Some("Żółw.mp3"));
        assert_eq!(safe_name("Compact.mp3"), Some("Compact.mp3"));
        assert_eq!(safe_name("COMBO.mp3"), Some("COMBO.mp3"));
        for bad in ["", r"a\", r"a\..", "..", ".", "a\nb.mp3"] {
            assert_eq!(safe_name(bad), None, "{bad:?}");
        }
        for bad in ["C:x.flac", "why?.mp3", "con.mp3", "COM1.flac", "a.mp3 ", "a|b.mp3"] {
            assert_eq!(safe_name(bad).is_none(), cfg!(windows), "{bad:?}");
        }
    }
}
