//! Beatgrid, cues and waveforms in the ANLZ files players read.

use crate::{ExportTrack, analysis_path};
use anyhow::Result;
use core_model::{Cue, CueKind, Grid};
use rbox_anlz::{
    Anlz, AnlzString, AnlzTag, Beat, BeatGrid, ColorIndex, Content, Cue as AnlzCue, CueList, CueListType, CueStatus,
    CueType, ExtendedCue, ExtendedCueList, Header, Section, TinyWaveformColumn, TinyWaveformPreview, VBR,
    Waveform3BandCalibration, Waveform3BandColumn, Waveform3BandDetail, Waveform3BandPreview, WaveformColorDetail,
    WaveformColorDetailColumn, WaveformColorPreview, WaveformColorPreviewColumn, WaveformColumn, WaveformDetail,
    WaveformPreview,
};
use rekordbox::on_device;
use std::path::Path;

pub fn write(root: &Path, audio: &str, t: &ExportTrack) -> Result<()> {
    let dat_path = on_device(root, &analysis_path(audio));
    std::fs::create_dir_all(dat_path.parent().expect("analysis paths have a folder"))?;
    let wave = &t.waveform;
    let loud = |c: &[u8; 3]| c[0].max(c[1]).max(c[2]);
    // Square root lifts quiet parts the way Rekordbox's own previews do.
    let height = |v: u8, max: f32| ((v as f32 / 255.0).sqrt() * max).round() as u8;
    let mono = |c: &[u8; 3]| {
        let bright = (c[2] as f32 / loud(c).max(1) as f32 * 7.0) as u8;
        WaveformColumn::new().with_height(height(loud(c), 31.0)).with_whiteness(bright)
    };

    let mut dat = Anlz::new_dat(&dat_path)?;
    dat.set_path(audio)?;
    dat.set_vbr(VBR { u1: 0, index: [0; 400], u2: 0 })?;
    dat.set_beat_grid(BeatGrid::new(beats(&t.grid, t.meta.duration)))?;
    dat.set_waveform_preview(WaveformPreview::new(wave.resample(400).iter().map(mono).collect()))?;
    dat.set_tiny_waveform_preview(TinyWaveformPreview::new(
        wave.resample(100).iter().map(|c| TinyWaveformColumn::new().with_height(height(loud(c), 15.0))).collect(),
    ))?;
    push_basic_cues(&mut dat, &t.cues)?;
    dat.dump()?;

    let mut ext = Anlz::new_ext(&dat_path)?;
    ext.set_path(audio)?;
    ext.set_waveform_detail(WaveformDetail::new(wave.columns.iter().map(mono).collect()))?;
    push_basic_cues(&mut ext, &t.cues)?;
    for list in [CueListType::HotCues, CueListType::MemoryCues] {
        let cues = select(&t.cues, &list).map(|(n, c)| extended_cue(n, c)).collect();
        ext.push_section(Section {
            tag: AnlzTag::ExtendedCueList,
            content: Content::ExtendedCueList(ExtendedCueList::new(list, cues)),
        })?;
    }
    ext.set_waveform_color_detail(WaveformColorDetail::new(wave.columns.iter().map(color_column).collect()))?;
    ext.set_waveform_color_preview(WaveformColorPreview::new(
        wave.resample(1200)
            .iter()
            .map(|c| {
                let peak = (loud(c) / 2) as i8;
                WaveformColorPreviewColumn {
                    mono_max: peak,
                    mono_min: -peak,
                    energy_low_wide: c[0] / 2,
                    energy_low: c[0] / 2,
                    energy_mid: c[1] / 2,
                    energy_high: c[2] / 2,
                }
            })
            .collect(),
    ))?;
    ext.dump()?;

    let band = |c: &[u8; 3]| Waveform3BandColumn::new().with_low(c[0] / 2).with_mid(c[1] / 2).with_high(c[2] / 2);
    let mut two = Anlz::new_2ex(&dat_path)?;
    two.set_path(audio)?;
    let mut detail = Waveform3BandDetail::new(wave.columns.iter().map(band).collect());
    detail.unknown = 0x0096_0000;
    two.set_waveform_3band_detail(detail)?;
    two.set_waveform_3band_preview(Waveform3BandPreview::new(wave.resample(1200).iter().map(band).collect()))?;
    two.set_waveform_3band_calibration(Waveform3BandCalibration { low_gain: 100, mid_gain: 130, high_gain: 250 })?;
    two.dump()?;
    Ok(())
}

/// Every pulse at its exact time. The format numbers beats 1 to 4, so other meters
/// are counted in fours from their first downbeat.
pub fn beats(grid: &Grid, duration: f64) -> Vec<Beat> {
    let g = grid.compile();
    if g.is_empty() {
        return vec![];
    }
    let common = grid.sections.iter().all(|s| s.meter.beats == 4);
    let first = g.pulse_at(0.0).ceil();
    let anchor = g.downbeat_after(first - 1.0);
    (0..)
        .map(|i| first + i as f64)
        .map(|p| (p, g.time_of(p)))
        .take_while(|&(_, t)| t < duration)
        .map(|(p, t)| Beat {
            beat_number: if common { g.bar_pos(p).beat as u16 + 1 } else { (p - anchor).rem_euclid(4.0) as u16 + 1 },
            tempo: (g.bpm_at(t + 1e-6) * 100.0).round().min(65535.0) as u16,
            time: (t * 1000.0).round() as u32,
        })
        .collect()
}

fn color_column(c: &[u8; 3]) -> WaveformColorDetailColumn {
    let max = c[0].max(c[1]).max(c[2]);
    let part = |v: u8| (v as f32 / max.max(1) as f32 * 7.0).round() as u8;
    WaveformColorDetailColumn::new()
        .with_height(((max as f32 / 255.0).sqrt() * 31.0).round() as u8)
        .with_red(part(c[0]))
        .with_green(part(c[1]))
        .with_blue(part(c[2]))
}

/// Cues of one list with their pad number (1-based, 0 for memory cues).
fn select<'a>(cues: &'a [Cue], list: &CueListType) -> impl Iterator<Item = (u32, &'a Cue)> {
    let hot = *list == CueListType::HotCues;
    cues.iter().filter_map(move |c| match c.kind {
        CueKind::Hot(n) if hot && n < 8 => Some((n as u32 + 1, c)),
        CueKind::Memory if !hot => Some((0, c)),
        _ => None,
    })
}

fn ms(t: f64) -> u32 {
    (t.max(0.0) * 1000.0).round() as u32
}

fn push_basic_cues(a: &mut Anlz, cues: &[Cue]) -> Result<()> {
    for list in [CueListType::HotCues, CueListType::MemoryCues] {
        // The basic list only knows hot cues A to C; the extended one has all eight.
        let chosen: Vec<_> = select(cues, &list).filter(|(n, _)| *n <= 3).collect();
        let last = chosen.len().saturating_sub(1);
        let entries = chosen
            .iter()
            .enumerate()
            .map(|(i, (number, c))| AnlzCue {
                header: Header { tag: AnlzTag::Cue, size: 28, total_size: 56 },
                hot_cue: *number,
                status: CueStatus::Disabled,
                order_first: if i == 0 { 0xffff } else { i as u16 - 1 },
                order_last: if i == last { 0xffff } else { i as u16 + 1 },
                cue_type: if c.loop_end.is_some() { CueType::Loop } else { CueType::Point },
                time: ms(c.time),
                loop_time: c.loop_end.map_or(u32::MAX, ms),
                u4: 0,
                u5: 0,
                u6: 0,
                u7: 0,
            })
            .collect();
        a.push_section(Section { tag: AnlzTag::CueList, content: Content::CueList(CueList::new(list, entries)) })?;
    }
    Ok(())
}

fn extended_cue(number: u32, c: &Cue) -> ExtendedCue {
    let label: String = c.label.chars().take(60).collect();
    let padding = u32::from(!label.is_empty());
    ExtendedCue {
        header: Header { tag: AnlzTag::ExtendedCue, size: 16, total_size: 0 },
        hot_cue: number,
        cue_type: if c.loop_end.is_some() { CueType::Loop } else { CueType::Point },
        time: ms(c.time),
        loop_time: c.loop_end.map_or(u32::MAX, ms),
        color: if number == 0 { ColorIndex::Red } else { ColorIndex::None },
        u3: 0,
        u4: 0,
        u5: 0,
        loop_numerator: 0,
        loop_denominator: 0,
        comment: AnlzString::with_padding(label, padding),
        hot_cue_color_index: 0,
        hot_cue_color_rgb: if number == 0 { (0, 0, 0) } else { c.color.into() },
        trailing_data: vec![0; 20],
    }
}
