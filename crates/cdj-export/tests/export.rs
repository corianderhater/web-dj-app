use analysis::synth::{Spec, write_wav};
use cdj_export::*;
use core_model::*;
use std::path::{Path, PathBuf};

fn track(dir: &Path, name: &str, bpm: f64, meter: Meter) -> ExportTrack {
    let mut s = Spec::new(bpm, meter.clone());
    s.seconds = 30.0;
    let source = dir.join(format!("{name}.wav"));
    write_wav(&source, &s).unwrap();
    let a = analysis::analyse_file(&source, Default::default()).unwrap();
    ExportTrack {
        meta: TrackMeta {
            title: name.into(),
            artist: "Testerzy: Żółw/ka?".into(),
            duration: a.duration,
            sample_rate: a.sample_rate,
            bit_depth: 16,
            bitrate: 1411,
            ..Default::default()
        },
        source,
        key: Key::parse("Am"),
        grid: Grid::constant(s.start, bpm, meter),
        cues: vec![
            Cue { kind: CueKind::Hot(0), time: 0.4, loop_end: None, label: "Start".into(), color: [10, 200, 30] },
            Cue { kind: CueKind::Hot(5), time: 4.4, loop_end: Some(8.4), label: String::new(), color: [1, 2, 3] },
            Cue { kind: CueKind::Memory, time: 12.0, loop_end: None, label: String::new(), color: [255, 0, 0] },
        ],
        waveform: a.waveform,
    }
}

fn list(folders: &[&str], name: &str, tracks: &[usize]) -> ExportPlaylist {
    ExportPlaylist { name: name.into(), folders: folders.iter().map(|f| f.to_string()).collect(), tracks: tracks.into() }
}

fn copy_tree(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            std::fs::create_dir_all(&dest).unwrap();
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

#[test]
fn fresh_stick_then_export_again() {
    let (music, stick) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut tracks = vec![
        track(music.path(), "Straight", 124.0, Meter::new(4, 4)),
        track(music.path(), "Siedem ósmych", 240.0, Meter::grouped(7, 8, &[2, 2, 3])),
    ];
    let lists = [list(&[], "Set", &[1, 0])];
    let r = export(stick.path(), &tracks, &lists, ExportOptions::default(), |_| true).unwrap();
    assert_eq!(r.problems, Vec::<String>::new());
    assert_eq!((r.copied, r.already_there), (2, 0));
    assert!(r.notes.iter().any(|n| n.contains("7/8")), "{:?}", r.notes);

    let lib = rekordbox::read_device(stick.path()).unwrap();
    assert_eq!(lib.playlists[0].path, ["Set"]);
    let odd = lib.tracks.iter().find(|t| t.title == "Siedem ósmych").unwrap();
    assert_eq!(odd.bpm, 240.0);
    let a = rekordbox::read_anlz(stick.path(), odd).unwrap();
    let g = a.grid.unwrap().compile();
    for i in 0..100 {
        assert!((g.time_of(i as f64 + g.pulse_at(0.4).round()) - (0.4 + i as f64 * 0.25)).abs() < 0.002);
    }
    let hot = a.cues.iter().find(|c| c.kind == CueKind::Hot(5)).unwrap();
    assert_eq!((hot.time, hot.loop_end, hot.color), (4.4, Some(8.4), [1, 2, 3]));
    assert_eq!(a.cues.iter().find(|c| c.kind == CueKind::Hot(0)).unwrap().label, "Start");

    // Second export: nothing is copied again, edited cues are updated, lists are kept.
    tracks[0].cues.pop();
    let r = export(stick.path(), &tracks, &lists, ExportOptions::default(), |_| true).unwrap();
    assert_eq!(r.problems, Vec::<String>::new());
    assert_eq!((r.copied, r.already_there), (0, 2));
    let lib = rekordbox::read_device(stick.path()).unwrap();
    assert_eq!(lib.tracks.len(), 2);
    let names: Vec<_> = lib.playlists.iter().map(|p| p.path.concat()).collect();
    assert_eq!(names, ["Set", "Set (2)"]);
    // For checking with real SQLCipher outside this test.
    if let Ok(keep) = std::env::var("KEEP_EXPORT") {
        let keep = PathBuf::from(keep);
        std::fs::create_dir_all(&keep).unwrap();
        copy_tree(stick.path(), &keep);
    }
}

#[test]
fn folders_are_kept_and_used_again() {
    let (music, stick) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let t = [track(music.path(), "A", 120.0, Meter::new(4, 4)), track(music.path(), "B", 130.0, Meter::new(4, 4))];
    let run = |lists: &[ExportPlaylist]| {
        let r = export(stick.path(), &t, lists, ExportOptions::default(), |_| true).unwrap();
        assert_eq!(r.problems, Vec::<String>::new());
    };
    // Both libraries on the stick, in the order players show them.
    let both = || {
        let paths = |l: rekordbox::RbLibrary| l.playlists.into_iter().map(|p| (p.path.join("/"), p.tracks.len())).collect::<Vec<_>>();
        let mut one = paths(rekordbox::onelib::read(&rekordbox::onelib_path(stick.path())).unwrap());
        let mut old = paths(rekordbox::read_device(stick.path()).unwrap());
        one.sort();
        old.sort();
        assert_eq!(one, old);
        old.into_iter().map(|(p, n)| format!("{p} {n}")).collect::<Vec<_>>()
    };
    // The same name in different folders, a folder named like a playlist, one name twice.
    run(&[
        list(&["żółty", "Maj"], "Club", &[0, 1]),
        list(&[], "Club", &[0]),
        list(&["Club"], "Club", &[1]),
        list(&["żółty"], "Late", &[1]),
        list(&["żółty"], "Late", &[0]),
    ]);
    assert_eq!(both(), ["Club 1", "Club/Club 1", "żółty/Late 1", "żółty/Late (2) 1", "żółty/Maj/Club 2"]);
    // Another export adds to the folders that are there.
    run(&[list(&["żółty", "Maj"], "Club", &[1]), list(&["żółty", "Maj", "Deep"], "Dub", &[0])]);
    assert_eq!(
        both(),
        ["Club 1", "Club/Club 1", "żółty/Late 1", "żółty/Late (2) 1", "żółty/Maj/Club 2", "żółty/Maj/Club (2) 1", "żółty/Maj/Deep/Dub 1"]
    );
    let mut d = rekordcrate::DeviceExport::open(stick.path()).unwrap();
    let top: Vec<_> = d.playlists().unwrap().into_iter().map(|n| match n {
        rekordcrate::device::PlaylistNode::Folder(f) => format!("{}/", f.name),
        rekordcrate::device::PlaylistNode::Playlist(p) => p.name,
    }).collect();
    assert_eq!(top, ["Club/", "żółty/", "Club"]);
}

#[test]
fn a_rekordbox_stick_keeps_its_own_tracks() {
    let (music, stick) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    copy_tree(Path::new("../rekordbox/tests/fixtures/demo_tracks"), stick.path());
    let anlz = "PIONEER/USBANLZ/P016/0000875E/ANLZ0000.DAT";
    let before = std::fs::read(stick.path().join(anlz)).unwrap();
    let t = [track(music.path(), "New", 130.0, Meter::new(4, 4))];
    let r = export(stick.path(), &t, &[list(&[], "Mine", &[0])], ExportOptions::default(), |_| true).unwrap();
    assert_eq!(r.problems, Vec::<String>::new());
    let titles: Vec<_> = rekordbox::read_device(stick.path()).unwrap().tracks.into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["Demo Track 1", "Demo Track 2", "New"]);
    assert_eq!(std::fs::read(stick.path().join(anlz)).unwrap(), before);
    assert!(!rekordbox::onelib_path(stick.path()).exists());
    assert_eq!(std::fs::read_dir(stick.path().join(".offline-dj/backup")).unwrap().count(), 1);
}

#[test]
fn cancelling_leaves_the_library_alone() {
    let (music, stick) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let t = [track(music.path(), "A", 120.0, Meter::new(4, 4))];
    assert!(export(stick.path(), &t, &[], ExportOptions::default(), |_| false).is_err());
    assert!(!rekordbox::pdb_path(stick.path()).exists());
}
