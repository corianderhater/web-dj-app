use anyhow::Result;
use core_model::{Key, TrackMeta};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::{Accessor, ItemKey, TagExt, TagType};
use std::path::Path;

/// Reads tags and stream properties. Never fails: a file without readable tags gets
/// its title from the file name. Also returns the key tag if there is one.
pub fn read_meta(path: &Path) -> (TrackMeta, Option<Key>) {
    let mut m = TrackMeta {
        file_size: std::fs::metadata(path).map(|x| x.len()).unwrap_or(0),
        ..Default::default()
    };
    let mut key = None;
    if let Ok(file) = lofty::read_from_path(path) {
        let p = file.properties();
        m.duration = p.duration().as_secs_f64();
        m.sample_rate = p.sample_rate().unwrap_or(0);
        m.bitrate = p.audio_bitrate().or(p.overall_bitrate()).unwrap_or(0);
        m.bit_depth = p.bit_depth().unwrap_or(16) as u16;
        if let Some(t) = file.primary_tag().or_else(|| file.first_tag()) {
            let text = |v: Option<std::borrow::Cow<'_, str>>| v.map(|s| s.trim().to_string()).unwrap_or_default();
            m.title = text(t.title());
            m.artist = text(t.artist());
            m.album = text(t.album());
            m.genre = text(t.genre());
            m.comment = text(t.comment());
            m.track_number = t.track().unwrap_or(0);
            m.year = t
                .get_string(ItemKey::RecordingDate)
                .or_else(|| t.get_string(ItemKey::Year))
                .and_then(|s| s.get(..4)?.parse().ok())
                .unwrap_or(0);
            key = t.get_string(ItemKey::InitialKey).and_then(Key::parse);
        }
    }
    if m.title.is_empty() {
        m.title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    (m, key)
}

/// Gives an MP3 or AIFF file the tags and pictures of another file.
pub fn copy_tags(from: &Path, to: &Path) -> Result<()> {
    let file = lofty::read_from_path(from)?;
    let Some(mut t) = file.primary_tag().or_else(|| file.first_tag()).cloned() else { return Ok(()) };
    // ID3 has only whole numbers for this.
    let bpm = t.get_string(ItemKey::Bpm).and_then(|b| b.trim().parse::<f64>().ok()).filter(|b| *b > 0.0);
    t.re_map(TagType::Id3v2);
    if let Some(b) = bpm {
        t.insert_text(ItemKey::IntegerBpm, format!("{b:.0}"));
    }
    // More players read version 2.3 than 2.4.
    t.save_to_path(to, WriteOptions::new().use_id3v23(true))?;
    Ok(())
}

/// The cover as an image file: from the tags, or else a picture beside the track.
pub fn artwork(path: &Path) -> Option<Vec<u8>> {
    let tagged = lofty::read_from_path(path).ok().and_then(|f| {
        let all = || f.tags().iter().flat_map(|t| t.pictures());
        let best = all().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| all().next())?;
        Some(best.data().to_vec())
    });
    tagged.filter(|d| !d.is_empty()).or_else(|| {
        let names = ["cover.jpg", "folder.jpg", "front.jpg", "cover.png", "folder.png", "front.png"];
        names.iter().find_map(|n| std::fs::read(path.with_file_name(n)).ok())
    })
}
