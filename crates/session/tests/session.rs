//! Drives a whole session without a sound card: nothing here opens an audio device.

use analysis::synth::{Spec, write_wav};
use core_model::{CueKind, GridSource, Meter};
use midi::Input::{Absolute, Press};
use session::*;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Log = Arc<Mutex<Vec<String>>>;

fn open(dir: &Path) -> (Session, Log) {
    let log = Log::default();
    let l = log.clone();
    let paths = Paths { data: dir.join("data"), music: dir.join("music") };
    let s = Session::open(paths, move |e| {
        if let Event::Notice { text, error: true } = e {
            l.lock().unwrap().push(text);
        }
    });
    (s.unwrap(), log)
}

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn track(path: &Path, bpm: f64, meter: Meter, seconds: f64) {
    let mut s = Spec::new(bpm, meter);
    s.seconds = seconds;
    write_wav(path, &s).unwrap();
}

#[test]
fn folder_to_deck_with_edits_that_last() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("in");
    std::fs::create_dir_all(&music).unwrap();
    track(&music.join("Seven.wav"), 240.0, Meter::grouped(7, 8, &[2, 2, 3]), 40.0);
    let (s, log) = open(dir.path());
    s.add_folder(&music).unwrap();
    let all = || s.library().query(&Default::default()).unwrap().rows;
    until("analysis in the background", || all().first().is_some_and(|r| r.analysed));
    let row = all().remove(0);
    assert_eq!((row.meter.as_deref(), row.bpm), (Some("7/8"), Some(240.0)));

    s.set_selected(Some(row.id));
    s.act("deck1.load", Press);
    let deck = || s.snapshot().decks[0].clone();
    until("loading", || deck().track.is_some());
    assert!(s.waveform(0).len() > 40 * 140 * 3);
    s.act("deck1.hotcue.3", Press);
    let t = deck().track.unwrap();
    assert_eq!(t.cues[0].kind, CueKind::Hot(2));
    assert!(!t.analysing && t.source == GridSource::Analysed);

    s.edit_grid(0, GridEdit::Meter { meter: Meter::new(4, 4), from_here: false }).unwrap();
    s.edit_grid(0, GridEdit::Undo).unwrap();
    assert!(s.edit_grid(0, GridEdit::Undo).is_err());
    assert_eq!(deck().track.unwrap().source, GridSource::Analysed);
    s.edit_grid(0, GridEdit::Meter { meter: Meter::new(5, 4), from_here: false }).unwrap();
    s.act("deck1.eq.low", Absolute(0.2));
    s.act("deck1.nonsense", Press);
    assert_eq!(s.value("deck1.eq.low"), Some(0.2));

    // Renaming the file keeps cues and the edited grid.
    std::fs::rename(music.join("Seven.wav"), music.join("Moved.wav")).unwrap();
    until("the watcher finds the new name", || all().iter().any(|r| r.title == "Moved" && r.analysed));
    let moved = all().into_iter().find(|r| r.title == "Moved").unwrap();
    assert_eq!(moved.meter.as_deref(), Some("5/4"));
    s.load(1, moved.id);
    until("loading the renamed file", || s.snapshot().decks[1].track.is_some());
    assert_eq!(s.snapshot().decks[1].track.as_ref().unwrap().cues.len(), 1);
    s.set_track_meter(moved.id, Meter::new(3, 4)).unwrap();
    assert_eq!(deck().track.unwrap().grid.sections[0].meter, Meter::new(3, 4), "both decks show the same grid");

    // A tempo from the list reaches the decks and the list, and can be undone.
    s.set_track_bpm(moved.id, 121.5).unwrap();
    assert_eq!(deck().track.unwrap().grid.sections[0].bpm, 121.5);
    assert_eq!(s.library().row(moved.id).unwrap().bpm, Some(121.5));
    assert!(s.set_track_bpm(moved.id, 5.0).is_err());
    s.edit_grid(1, GridEdit::Undo).unwrap();
    assert_eq!(s.library().row(moved.id).unwrap().bpm, Some(240.0));
    // Without a deck.
    s.act("deck1.eject", Press);
    s.act("deck2.eject", Press);
    until("empty decks", || s.snapshot().decks.iter().all(|d| d.track.is_none()));
    s.set_track_bpm(moved.id, 99.25).unwrap();
    assert!(s.set_track_bpm(moved.id, 700.0).is_err());
    let row = s.library().row(moved.id).unwrap();
    assert_eq!((row.bpm, row.meter.as_deref()), (Some(99.25), Some("3/4")));
    s.load(0, moved.id);
    until("loading it again", || deck().track.is_some());
    assert_eq!(deck().track.unwrap().grid.sections[0].bpm, 99.25);
    assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
    s.close();
}

#[test]
fn stick_keeps_our_work_and_export_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let (stick, music) = (dir.path().join("stick"), dir.path().join("in"));
    std::fs::create_dir_all(&stick).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    track(&music.join("Five.wav"), 128.0, Meter::new(5, 4), 30.0);
    let (s, _) = open(dir.path());
    let id = s.library().add_file(&music.join("Five.wav")).unwrap();
    let p = s.library().create_playlist("Odd").unwrap();
    s.library().add_to_playlist(p, &[id]).unwrap();
    let year = s.library().create_playlist_folder("2026", None).unwrap();
    let may = s.library().create_playlist_folder("May", Some(year)).unwrap();
    s.library().move_playlist(p, Some(may)).unwrap();
    s.export(stick.clone(), vec![p], Default::default()).unwrap();
    until("export", || rekordbox::pdb_path(&stick).exists() && s.export(stick.clone(), vec![], Default::default()).is_err());
    until("export finished", || s.library().import_device("test", "Test", &stick).is_ok());
    let q = || s.library().query(&library::Query { view: library::View::Device { key: "test".into() }, ..Default::default() }).unwrap().rows;
    until("tracks on the stick", || !q().is_empty());
    assert!(s.library().playlists().unwrap().iter().any(|l| l.device.is_some() && l.name == "2026 / May / Odd"));
    let on_stick = q()[0].id;
    s.load(0, on_stick);
    until("loading from the stick", || s.snapshot().decks[0].track.as_ref().is_some_and(|t| !t.analysing));
    let t = s.snapshot().decks[0].track.clone().unwrap();
    assert_eq!(t.source, GridSource::Rekordbox);
    s.edit_grid(0, GridEdit::Meter { meter: Meter::new(5, 4), from_here: false }).unwrap();
    assert!(stick.join(".offline-dj/analysis").read_dir().unwrap().count() >= 2);
    s.close();

    // Another laptop with an empty library sees the corrected meter.
    let other = tempfile::tempdir().unwrap();
    let (s2, _) = open(other.path());
    s2.library().import_device("test", "Test", &stick).unwrap();
    let id = s2.library().query(&library::Query { view: library::View::Device { key: "test".into() }, ..Default::default() }).unwrap().rows[0].id;
    s2.load(0, id);
    until("loading on another laptop", || s2.snapshot().decks[0].track.is_some());
    let t = s2.snapshot().decks[0].track.clone().unwrap();
    assert_eq!((t.source, t.grid.sections[0].meter.clone()), (GridSource::User, Meter::new(5, 4)));
    s2.close();
}

#[test]
fn recording_needs_an_output_and_missing_files_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (s, log) = open(dir.path());
    assert!(s.start_recording(None).is_err());
    s.load(0, 12345);
    until("an error message", || !log.lock().unwrap().is_empty());
    assert!(!s.snapshot().decks[0].loading);
    s.close();
}

#[test]
fn previews_load_deck_one_and_show_an_outline() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("in");
    std::fs::create_dir_all(&music).unwrap();
    track(&music.join("Four.wav"), 120.0, Meter::new(4, 4), 20.0);
    let (s, log) = open(dir.path());
    s.add_folder(&music).unwrap();
    let all = || s.library().query(&Default::default()).unwrap().rows;
    until("analysis in the background", || all().first().is_some_and(|r| r.analysed));
    let id = all()[0].id;
    let line = s.outline(id, 64);
    assert_eq!((line.len(), line.iter().max()), (64, Some(&255)));
    assert_eq!(s.outline(-1, 8), [0; 8]);
    s.preview(id, Some(0.5), false);
    until("loading", || s.snapshot().decks[0].track.as_ref().is_some_and(|t| t.row.id == id));
    assert!(s.snapshot().decks[1].track.is_none());
    s.preview(id, None, true);
    assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
    s.close();
}

#[test]
fn four_decks_with_two_effects_each() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = open(dir.path());
    let fx = |d: usize, u: usize| s.snapshot().decks[d].controls.fx[u].clone();
    s.act("deck4.fx2.kind.phaser", Press);
    s.act("deck4.fx2.tone", Absolute(0.85));
    s.act("deck4.fx2.wet", Absolute(0.3));
    s.act("deck4.fx2.on", Press);
    s.act("deck4.fx2.bars.2", Press);
    let f = fx(3, 1);
    assert_eq!((f.kind.name(), f.on, f.wet, f.params[1], f.length), ("phaser", true, 0.3, 0.85, Length::Bars(2)));
    assert_eq!(s.value("deck4.fx2.tone"), Some(0.85));
    // The other unit and the other decks are left alone.
    assert!(!fx(3, 0).on && fx(2, 1).kind.name() == "reverb");
    // Knobs belong to the kind and come back with it.
    s.act("deck4.fx2.kind.crush", Press);
    assert_ne!(fx(3, 1).params[1], 0.85);
    s.act("deck4.fx2.kind.phaser", Press);
    assert_eq!((fx(3, 1).params[1], fx(3, 1).wet), (0.85, 0.3));
    // Names from before there were two units.
    s.act("deck1.fx.param", Absolute(0.1));
    assert_eq!(fx(0, 0).params[0], 0.1);
    s.act("deck1.fx.kind.none", Press);
    assert_eq!(fx(0, 0).kind.name(), "echo");

    let sides = |s: &Session| serde_json::to_string(&s.snapshot().mixer.sides[..4]).unwrap();
    assert_eq!(sides(&s), r#"["a","b","a","b"]"#);
    s.act("deck3.side.thru", Press);
    s.act("deck4.side", Press);
    s.close();
    drop(s);
    assert_eq!(sides(&open(dir.path()).0), r#"["a","b","thru","a"]"#);
    // A mixer that was saved by the two-deck version.
    let old: MixerView = serde_json::from_str(r#"{"crossfader":0.2,"master":0.7,"cue_mix":0.0,"cue_level":0.8}"#).unwrap();
    assert_eq!((old.crossfader, old.sides), (0.2, MixerView::default().sides));
    // One that was saved when there were four decks.
    let old: MixerView = serde_json::from_str(r#"{"crossfader":0.2,"sides":["b","thru","a","b"]}"#).unwrap();
    assert_eq!(serde_json::to_string(&old.sides[..6]).unwrap(), r#"["b","thru","a","b","a","b"]"#);
}

#[test]
fn a_closed_deck_comes_back_as_new() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = open(dir.path());
    let fresh = s.snapshot();
    s.act("deck16.eq.low", Absolute(0.0));
    s.act("deck16.fader", Absolute(0.1));
    s.act("deck16.sync", Press);
    s.act("deck16.side.thru", Press);
    s.act("deck16.fx2.on", Press);
    assert_ne!(s.snapshot().decks[15].controls, fresh.decks[15].controls);
    s.act("deck16.close", Press);
    let now = s.snapshot();
    assert_eq!(now.decks[15].controls, fresh.decks[15].controls);
    assert_eq!(now.mixer, fresh.mixer);
    // There is no deck 17.
    s.act("deck17.fader", Absolute(0.1));
    assert_eq!(s.value("deck17.fader"), None);
}

#[test]
fn sync_starts_the_bars_together_unless_told_otherwise() {
    use engine::SyncMode;
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = open(dir.path());
    let mode = || s.snapshot().decks[0].controls.sync;
    s.act("deck1.sync", Press);
    assert_eq!(mode(), SyncMode::Bar);
    s.act("deck1.sync", Press);
    assert_eq!(mode(), SyncMode::Off);
    s.act("deck1.sync.beat", Press);
    assert_eq!(mode(), SyncMode::Beat);
}

#[test]
fn nonsense_for_the_clock_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let (s, log) = open(dir.path());
    for a in ["clock.bpm.", "clock.bpm.x", "clock.bpm.5", "clock.bpm.128.5", "clock.leader"] {
        s.act(a, Press);
    }
    assert!(log.lock().unwrap().is_empty());
}
