use core_model::Key;
use rekordbox::{LibraryKind, onelib::OneLib, on_device, read_anlz, read_device};
use std::path::Path;

#[test]
fn reads_an_export_written_by_rekordbox() {
    let root = Path::new("tests/fixtures/demo_tracks");
    let lib = read_device(root).unwrap();
    assert_eq!(lib.kind, LibraryKind::DeviceLibrary);
    assert_eq!(lib.tracks.len(), 2);
    let t = &lib.tracks[0];
    assert_eq!((t.title.as_str(), t.artist.as_str(), t.bpm), ("Demo Track 1", "Loopmasters", 128.0));
    assert_eq!(t.key, Key::parse("Fm"));
    for t in &lib.tracks {
        let a = read_anlz(root, t).unwrap();
        let grid = a.grid.unwrap();
        assert_eq!(grid.sections.len(), 1, "a constant track should be one section");
        assert!((grid.sections[0].bpm - t.bpm).abs() < 0.01);
        let columns = a.waveform.unwrap().columns.len() as f64;
        assert!((columns / 150.0 - t.duration).abs() < 1.5);
    }
}

#[test]
fn onelibrary_survives_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("exportLibrary.db");
    let lib = OneLib::create().unwrap();
    lib.conn
        .execute_batch(
            "INSERT INTO artist VALUES (1,'Zażółć',NULL);
             INSERT INTO content (content_id,title,artist_id_artist,bpmx100,dateCreated,dateAdded,path) VALUES (1,'Siedem','1',24000,'2026-12-25','2026-12-25','/Contents/x.mp3');
             INSERT INTO playlist VALUES (1,1,'Folder',NULL,1,0),(2,1,'Odd',NULL,0,1);
             INSERT INTO playlist_content VALUES (2,1,1);",
        )
        .unwrap();
    lib.save(&file).unwrap();
    assert_ne!(&std::fs::read(&file).unwrap()[..15], b"SQLite format 3");
    let back = rekordbox::onelib::read(&file).unwrap();
    assert_eq!((back.tracks[0].artist.as_str(), back.tracks[0].bpm), ("Zażółć", 240.0));
    assert_eq!(back.playlists[0].path, ["Folder", "Odd"]);
    assert_eq!(back.playlists[0].tracks, [1]);
    // One flipped bit anywhere must be noticed.
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[5000] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    assert!(rekordbox::onelib::read(&file).is_err());
}

#[test]
fn device_paths_cannot_leave_the_stick() {
    let root = Path::new("stick");
    assert_eq!(on_device(root, "/Contents/A/b.mp3"), root.join("Contents").join("A").join("b.mp3"));
    assert_eq!(on_device(root, "/../../C:/Windows/x"), root.join("Windows").join("x"));
}
