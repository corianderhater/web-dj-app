use crate::{RbTrack, on_device};
use anyhow::{Context, Result};
use core_model::{Cue, CueKind, Grid, HOT_CUE_COLORS, Waveform};
use rbox_anlz::{Anlz, AnlzTag, Content, CueListType, CueType};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct AnlzData {
    pub grid: Option<Grid>,
    pub cues: Vec<Cue>,
    pub waveform: Option<Waveform>,
}

impl AnlzData {
    /// Moves everything later by `seconds`, or earlier if negative.
    pub fn shift(&mut self, seconds: f64) {
        for c in &mut self.cues {
            c.time = (c.time + seconds).max(0.0);
            c.loop_end = c.loop_end.map(|e| e + seconds);
        }
        if let Some(g) = &mut self.grid {
            g.shift(seconds);
        }
        if let Some(w) = &mut self.waveform {
            w.shift(seconds);
        }
    }
}

/// Reads grid, cues and waveform. The `.EXT` and `.2EX` files are optional.
pub fn read_anlz(root: &Path, track: &RbTrack) -> Result<AnlzData> {
    let stored = if track.analysis_path.is_empty() {
        format!("/PIONEER/USBANLZ/{}/ANLZ0000.DAT", rekordcrate::device::layout::anlz_folder(&track.path))
    } else {
        track.analysis_path.clone()
    };
    let dat = on_device(root, &stored);
    let mut out = AnlzData::default();
    let mut a = Anlz::load(&dat).with_context(|| format!("cannot read {}", dat.display()))?;
    if let Some(g) = a.get_beat_grid()? {
        let shift = g.grid_offset() as f64;
        let mut beats: Vec<(f64, u8)> =
            g.beats.iter().map(|b| ((b.time as f64 + shift) / 1000.0, b.beat_number as u8)).collect();
        // Rekordbox sometimes leaves beats of an older grid behind the real ones.
        if let Some(end) = beats.windows(2).position(|w| w[1].0 <= w[0].0) {
            beats.truncate(end + 1);
        }
        if beats.len() > 1 {
            // Times are whole milliseconds, so allow just over half of one each way.
            out.grid = Some(Grid::from_beats(&beats, 0.0011));
        }
    }
    let mut basic = Vec::new();
    read_cues(&mut a, &mut basic);
    if let Ok(mut ext) = Anlz::load(dat.with_extension("EXT")) {
        // The extended list repeats the basic one with colours and names added.
        read_cues(&mut ext, &mut out.cues);
    }
    for c in basic {
        if !out.cues.iter().any(|o| o.kind == c.kind && (o.time - c.time).abs() < 0.002) {
            out.cues.push(c);
        }
    }
    out.cues.sort_by(|a, b| a.time.total_cmp(&b.time));
    if let Ok(mut two) = Anlz::load(dat.with_extension("2EX"))
        && let Ok(Some(w)) = two.get_waveform_3band_detail()
    {
        let up = |v: u8| v.saturating_mul(2);
        out.waveform = Some(Waveform { columns: w.data.iter().map(|c| [up(c.low()), up(c.mid()), up(c.high())]).collect() });
    }
    Ok(out)
}

fn read_cues(a: &mut Anlz, out: &mut Vec<Cue>) {
    let kind = |list: &CueListType, number: u32| match list {
        CueListType::HotCues if number > 0 => CueKind::Hot((number - 1).min(255) as u8),
        _ => CueKind::Memory,
    };
    let color = |k: CueKind| match k {
        CueKind::Hot(n) => HOT_CUE_COLORS[n as usize % 8],
        CueKind::Memory => [0xff, 0x5a, 0x6e],
    };
    let end = |t: &CueType, ms: u32| (*t == CueType::Loop && ms != u32::MAX).then_some(ms as f64 / 1000.0);
    if let Ok(sections) = a.get_sections_by_tag(AnlzTag::ExtendedCueList) {
        for s in sections {
            let Content::ExtendedCueList(l) = &s.content else { continue };
            for c in &l.cues {
                let k = kind(&l.list_type, c.hot_cue);
                let (r, g, b) = c.hot_cue_color_rgb;
                out.push(Cue {
                    kind: k,
                    time: c.time as f64 / 1000.0,
                    loop_end: end(&c.cue_type, c.loop_time),
                    label: c.comment.as_str().to_string(),
                    color: if (r, g, b) == (0, 0, 0) { color(k) } else { [r, g, b] },
                });
            }
        }
    }
    if out.is_empty() && let Ok(sections) = a.get_sections_by_tag(AnlzTag::CueList) {
        for s in sections {
            let Content::CueList(l) = &s.content else { continue };
            for c in &l.cues {
                let k = kind(&l.list_type, c.hot_cue);
                out.push(Cue {
                    kind: k,
                    time: c.time as f64 / 1000.0,
                    loop_end: end(&c.cue_type, c.loop_time),
                    label: String::new(),
                    color: color(k),
                });
            }
        }
    }
}
