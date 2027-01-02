use crate::{Session, lock};
use anyhow::{Context, Result, ensure};
use core_model::{Analysis, GridSource, Meter};
use engine::{Command, DECKS};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase", tag = "op")]
pub enum GridEdit {
    /// Whole track, or from the bar at the playhead when the meter changes mid-track.
    Meter {
        meter: Meter,
        #[serde(default)]
        from_here: bool,
    },
    /// The beat nearest to what is heard now is beat 1.
    Downbeat,
    Shift { seconds: f64 },
    Scale { factor: f64 },
    /// Of the section at the playhead.
    Bpm { bpm: f64 },
    /// Of the first section, and of the others in proportion.
    Tempo { bpm: f64 },
    Undo,
    /// Back to the analysed or Rekordbox grid.
    Reset,
}

fn check_bpm(bpm: f64) -> Result<()> {
    ensure!((20.0..=600.0).contains(&bpm), "the tempo must be between 20 and 600");
    Ok(())
}

impl Session {
    pub fn edit_grid(&self, d: usize, edit: GridEdit) -> Result<()> {
        ensure!(d < DECKS, "no such deck");
        let sh = self.shared();
        // The listener reacts to what left the speakers, not to what is being mixed.
        let heard = sh.position(d) - sh.latency_ms() as f64 / 1000.0 * sh.rate(d);
        let mut st = self.state();
        let t = st.decks[d].track.as_mut().context("load a track first")?;
        if matches!(edit, GridEdit::Reset) {
            let (hash, id, stick) = (t.hash.clone(), t.row.id, t.stick.clone());
            drop(st);
            self.0.library.forget_analysis(&hash)?;
            if let Some(root) = stick {
                crate::loading::stick_forget(&root, &hash);
            }
            let s = self.clone();
            std::thread::spawn(move || s.refresh_analysis(id, &hash));
            return Ok(());
        }
        let before = (t.analysis.grid.clone(), t.analysis.source);
        let g = &mut t.analysis.grid;
        // Where no beat was found, a tempo is enough to start with.
        let from_nothing = !t.analysing && matches!(edit, GridEdit::Bpm { .. } | GridEdit::Tempo { .. });
        ensure!(!g.is_empty() || from_nothing || matches!(edit, GridEdit::Undo), "this track has no beatgrid yet");
        match &edit {
            GridEdit::Meter { meter, from_here: false } => g.set_meter(meter.clone().sanitized()),
            GridEdit::Meter { meter, from_here: true } => g.set_meter_from(heard, meter.clone().sanitized()),
            GridEdit::Downbeat => g.set_downbeat(heard),
            GridEdit::Shift { seconds } => g.shift(seconds.clamp(-10.0, 10.0)),
            GridEdit::Scale { factor } => g.scale_tempo(*factor),
            GridEdit::Bpm { bpm } => {
                check_bpm(*bpm)?;
                let i = g.section_at(heard);
                match g.sections.get_mut(i) {
                    Some(s) => s.bpm = *bpm,
                    None => g.set_tempo(*bpm),
                }
            }
            GridEdit::Tempo { bpm } => {
                check_bpm(*bpm)?;
                g.set_tempo(*bpm);
            }
            GridEdit::Undo => {
                let (grid, source) = t.undo.pop().context("nothing to undo")?;
                t.analysis.grid = grid;
                t.analysis.source = source;
            }
            GridEdit::Reset => unreachable!("handled above"),
        }
        if !matches!(edit, GridEdit::Undo) {
            t.analysis.source = GridSource::User;
            t.undo.push(before);
            if t.undo.len() > 50 {
                t.undo.remove(0);
            }
        }
        t.analysis.grid = std::mem::take(&mut t.analysis.grid).sanitized();
        let (hash, id, a) = (t.hash.clone(), t.row.id, t.analysis.clone());
        let (wave, stick) = (t.waveform.clone(), t.stick.clone());
        drop(st);
        self.0.library.save_analysis(&hash, &a, &wave)?;
        if let Some(root) = stick {
            self.stick_save(&root, &hash, Some((&a, &wave)), None);
        }
        self.0.library.show_analysis(id, &hash, &a)?;
        self.apply_analysis(&hash, &a);
        self.emit(crate::Event::Library);
        Ok(())
    }

    /// Sets the meter from the track list, without loading the track.
    pub fn set_track_meter(&self, id: i64, meter: Meter) -> Result<()> {
        self.edit_track(id, GridEdit::Meter { meter, from_here: false })
    }

    /// Sets the tempo of the whole track, also without loading it.
    pub fn set_track_bpm(&self, id: i64, bpm: f64) -> Result<()> {
        self.edit_track(id, GridEdit::Tempo { bpm })
    }

    fn edit_track(&self, id: i64, edit: GridEdit) -> Result<()> {
        let hash = self.0.library.track(id)?.hash;
        let on_deck = {
            let st = self.state();
            (0..DECKS).find(|&d| st.decks[d].track.as_ref().is_some_and(|t| t.row.id == id))
        };
        if let Some(d) = on_deck {
            return self.edit_grid(d, edit);
        }
        let (hash, mut a, w) = match hash.and_then(|h| self.0.library.analysis(&h).map(|(a, w)| (h, a, w))) {
            Some(x) => x,
            None => {
                let r = self.resolve(id)?;
                (r.hash, r.analysis.context("this track has not been analysed yet")?, r.waveform)
            }
        };
        match edit {
            GridEdit::Tempo { bpm } => {
                check_bpm(bpm)?;
                a.grid.set_tempo(bpm);
            }
            GridEdit::Meter { meter, .. } => {
                ensure!(!a.grid.is_empty(), "this track has no beatgrid");
                a.grid.set_meter(meter.sanitized());
            }
            _ => anyhow::bail!("load the track first"),
        }
        a.source = GridSource::User;
        self.0.library.save_analysis(&hash, &a, &w)?;
        self.0.library.show_analysis(id, &hash, &a)?;
        self.emit(crate::Event::Library);
        Ok(())
    }

    /// Hands a changed grid to every deck that has this track.
    pub(crate) fn apply_analysis(&self, hash: &str, a: &Analysis) {
        let grid = Arc::new(a.grid.compile());
        let row = {
            let st = lock(&self.0.state);
            st.decks.iter().find_map(|d| d.track.as_ref().filter(|t| t.hash == hash).map(|t| t.row.id))
        }
        .and_then(|id| self.0.library.row(id).ok());
        for d in 0..DECKS {
            {
                let mut st = self.state();
                let Some(t) = st.decks[d].track.as_mut().filter(|t| t.hash == hash) else { continue };
                t.analysis = a.clone();
                if let Some(r) = row.as_ref().filter(|r| r.id == t.row.id) {
                    t.row = r.clone();
                }
            }
            self.send(Command::SetGrid(d, grid.clone()));
            self.emit_deck(d);
        }
    }
}
