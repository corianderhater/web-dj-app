use analysis::synth::{Spec, write_wav};
use core_model::*;
use library::*;
use std::path::Path;

fn short(path: &Path) {
    let mut s = Spec::new(120.0, Meter::new(4, 4));
    s.seconds = 1.0;
    write_wav(path, &s).unwrap();
}

#[test]
fn scan_search_move_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("ab"));
    std::fs::create_dir_all(a.join("sub")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    short(&a.join("Żółw 100%.wav"));
    short(&a.join("sub/Other_one.wav"));
    short(&b.join("Neighbour.wav"));
    std::fs::write(a.join("notes.txt"), "x").unwrap();
    std::fs::write(a.join("._Resource.mp3"), "x").unwrap();
    let l = Library::open(&dir.path().join("lib.db")).unwrap();
    l.add_folder(&a).unwrap();
    assert_eq!(l.scan(&a).unwrap(), ScanResult { added: 2, changed: 0, missing: 0, online_only: 0 });
    assert_eq!(l.scan(&a).unwrap(), ScanResult::default());
    l.add_folder(&b).unwrap();
    l.scan(&b).unwrap();
    let find = |t: &str| l.query(&Query { text: t.into(), ..Default::default() }).unwrap().rows.into_iter().map(|r| r.title).collect::<Vec<_>>();
    assert_eq!(find("zolw"), ["Żółw 100%"]);
    assert_eq!(find("100%"), ["Żółw 100%"]);
    assert_eq!(find("r_o"), ["Other_one"]);
    assert_eq!(find("").len(), 3);
    // Folder "a" must not swallow its neighbour "ab".
    let in_a = l.query(&Query { view: View::Folder { path: a.to_string_lossy().into() }, ..Default::default() }).unwrap();
    assert_eq!(in_a.total, 2);

    std::fs::remove_file(a.join("sub/Other_one.wav")).unwrap();
    assert_eq!(l.scan(&a).unwrap().missing, 1);
    l.remove_folder(&a).unwrap();
    assert_eq!(find(""), ["Neighbour"]);
}

#[test]
fn playlists_and_analysis() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("x.wav");
    short(&f);
    let l = Library::in_memory().unwrap();
    let t = l.add_file(&f).unwrap();
    assert_eq!(l.unanalysed(10).unwrap(), [t]);
    let a = Analysis {
        grid: Grid::constant(0.1, 240.0, Meter::grouped(7, 8, &[2, 2, 3])),
        source: GridSource::Analysed, meter_confidence: 0.9, drifting: false, key: Key::parse("8A"), loudness: Some(-9.0), peak: 1.0,
    };
    let w = Waveform { columns: vec![[1, 2, 3], [4, 5, 6]] };
    l.save_analysis("h", &a, &w).unwrap();
    l.show_analysis(t, "h", &a).unwrap();
    assert_eq!(l.analysis("h").unwrap(), (a, w));
    let r = l.row(t).unwrap();
    assert_eq!((r.meter.as_deref(), r.camelot.as_deref(), r.bpm, r.analysed), (Some("7/8"), Some("8A"), Some(240.0), true));
    let p = l.create_playlist(" Odd ").unwrap();
    l.add_to_playlist(p, &[t, t]).unwrap();
    let first = l.items(&Query { view: View::Playlist { id: p }, ..Default::default() }).unwrap()[0].1.unwrap();
    l.remove_from_playlist(p, &[first]).unwrap();
    assert_eq!(l.playlist_tracks(p).unwrap(), [t]);
    assert_eq!(l.playlists().unwrap()[0].name, "Odd");
    // The remembered order must notice changes, also those a deletion causes elsewhere.
    let q = Query { view: View::Playlist { id: p }, ..Default::default() };
    assert_eq!(l.query(&q).unwrap().total, 1);
    l.add_to_playlist(p, &[t]).unwrap();
    let page = l.query(&q).unwrap();
    assert_eq!((page.total, page.rows.len()), (2, 2));
    l.query(&Query { offset: 1, ..q.clone() }).unwrap().rows.iter().for_each(|r| assert_eq!(r.id, t));
    l.delete_playlist(p).unwrap();
    assert_eq!(l.query(&q).unwrap().total, 0);
    assert!(l.playlists().unwrap().is_empty());
}

#[test]
fn playlist_order() {
    let dir = tempfile::tempdir().unwrap();
    let l = Library::in_memory().unwrap();
    let t: Vec<i64> = ["a", "b", "c", "d"]
        .iter()
        .map(|n| {
            let f = dir.path().join(format!("{n}.wav"));
            short(&f);
            l.add_file(&f).unwrap()
        })
        .collect();
    let (a, b, c, d) = (t[0], t[1], t[2], t[3]);
    // The same track twice: each entry is moved and removed on its own.
    let p = l.create_playlist_with("Set", &[a, b, c, d, a]).unwrap();
    let other = l.create_playlist_with("Other", &[a]).unwrap();
    let q = Query { view: View::Playlist { id: p }, ..Default::default() };
    let e: Vec<i64> = l.items(&q).unwrap().into_iter().map(|i| i.1.unwrap()).collect();
    let order = || l.playlist_tracks(p).unwrap();
    l.move_in_list(&q.view, &[], &[e[4], e[2]], Place::Before(e[0])).unwrap();
    assert_eq!(order(), [c, a, a, b, d]);
    // In front of an entry that is moved itself: nothing changes place.
    l.move_in_list(&q.view, &[], &[e[4], e[0]], Place::Before(e[0])).unwrap();
    assert_eq!(order(), [c, a, a, b, d]);
    l.move_in_list(&q.view, &[], &[e[2]], Place::Number(99)).unwrap();
    assert_eq!(order(), [a, a, b, d, c]);
    l.add_to_playlist(p, &[b]).unwrap();
    assert_eq!(order(), [a, a, b, d, c, b]);
    // Entries stay the same when the list is sorted, and those of another list are safe.
    let by_title = l.items(&Query { sort: "title".into(), descending: true, ..q.clone() }).unwrap();
    assert_eq!(by_title[0], (d, Some(e[3])));
    l.remove_from_playlist(other, &[e[3]]).unwrap();
    assert_eq!(order().len(), 6);
    l.remove_from_playlist(p, &[e[3], e[0]]).unwrap();
    assert_eq!(order(), [a, b, c, b]);
    assert_eq!(l.items(&Query { offset: 1, limit: 2, ..q }).unwrap().iter().map(|i| i.0).collect::<Vec<_>>(), [b, c]);
}

#[test]
fn folders_for_playlists() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("lib.db");
    let l = Library::open(&db).unwrap();
    let year = l.create_playlist_folder(" 2026 ", None).unwrap();
    let may = l.create_playlist_folder("May", Some(year)).unwrap();
    let club = l.create_playlist_folder("Club", Some(may)).unwrap();
    let (a, b) = (l.create_playlist("a").unwrap(), l.create_playlist("b").unwrap());
    l.move_playlist(a, Some(club)).unwrap();
    l.move_playlist(b, Some(year)).unwrap();
    l.move_playlist(b, Some(may)).unwrap();
    let places = || l.playlists().unwrap().iter().map(|p| p.folder).collect::<Vec<_>>();
    let parent = |id| l.playlist_folders().unwrap().into_iter().find(|f| f.id == id).unwrap().parent;
    assert_eq!(places(), [Some(club), Some(may)]);
    assert!(l.move_playlist_folder(year, Some(club)).is_err());
    assert!(l.move_playlist_folder(year, Some(year)).is_err());
    assert_eq!(parent(year), None);
    // Deleting a folder never deletes what is in it.
    l.delete_playlist_folder(may).unwrap();
    assert_eq!((places(), parent(club)), (vec![Some(club), Some(year)], Some(year)));
    l.move_playlist_folder(club, None).unwrap();
    l.delete_playlist_folder(club).unwrap();
    assert_eq!(places(), [None, Some(year)]);
    l.move_playlist(b, None).unwrap();
    l.rename_playlist_folder(year, "Old").unwrap();
    l.move_playlist(a, Some(year)).unwrap();
    l.delete_playlist(a).unwrap();
    drop(l);
    let l = Library::open(&db).unwrap();
    assert_eq!(l.playlist_folders().unwrap(), [PlaylistFolder { id: year, name: "Old".into(), parent: None }]);
    assert_eq!(l.playlists().unwrap().iter().map(|p| (p.id, p.folder)).collect::<Vec<_>>(), [(b, None)]);
}

#[test]
fn folders_on_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let m = dir.path().join("music");
    let s = std::path::MAIN_SEPARATOR_STR;
    // Names around the separator in sort order, and one that starts like its neighbour.
    for f in ["loose.wav", "a/1.wav", "a/2.wav", "a/deep/er/3.wav", "a b/1.wav", "a]/1.wav", "a.x/1.wav", "Żółw/1.wav", "zz.wav"] {
        let p = m.join(f.replace('/', s));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        short(&p);
    }
    std::fs::create_dir_all(m.join("empty")).unwrap();
    let l = Library::in_memory().unwrap();
    l.scan(&m).unwrap();
    let sub = |p: &Path| {
        let mut v: Vec<_> = l.subfolders(p).unwrap().iter().map(|f| Path::new(f).strip_prefix(p).unwrap().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    assert_eq!(sub(&m), ["a", "a b", "a.x", "a]", "Żółw"]);
    assert_eq!((sub(&m.join("a")), sub(&m.join("a").join("deep"))), (vec!["deep".to_string()], vec!["er".to_string()]));
    assert!(sub(&m.join("a b")).is_empty());
    std::fs::remove_dir_all(m.join("a]")).unwrap();
    l.scan(&m).unwrap();
    assert_eq!(sub(&m), ["a", "a b", "a.x", "Żółw"]);
}

#[test]
fn tags_filter_and_follow_moved_files() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    short(&music.join("a.wav"));
    short(&music.join("b.wav"));
    let db = dir.path().join("lib.db");
    let l = Library::open(&db).unwrap();
    l.scan(&music).unwrap();
    let ids: Vec<i64> = l.items(&Query::default()).unwrap().iter().map(|i| i.0).collect();
    let (a, b) = (ids[0], ids[1]);
    let warm = l.create_tag(" Warm-up ").unwrap();
    let dark = l.create_tag("Dark").unwrap();
    assert_eq!(l.create_tag("warm-UP").unwrap(), warm);
    assert!(l.rename_tag(dark, "WARM-up").is_err());
    l.set_tag(warm, &[a, b], true).unwrap();
    l.set_tag(dark, &[b, b], true).unwrap();
    let with = |tags: &[i64]| l.items(&Query { tags: tags.into(), ..Default::default() }).unwrap().iter().map(|i| i.0).collect::<Vec<_>>();
    assert_eq!((with(&[warm]), with(&[warm, dark]), with(&[])), (vec![a, b], vec![b], vec![a, b]));
    assert_eq!(l.tags().unwrap().iter().map(|t| (t.name.as_str(), t.tracks)).collect::<Vec<_>>(), [("Dark", 1), ("Warm-up", 2)]);
    assert_eq!((l.common_tags(&[a, b, a]).unwrap(), l.common_tags(&[b]).unwrap().len()), (vec![warm], 2));
    l.set_hash(b, "content of b").unwrap();
    std::fs::rename(music.join("b.wav"), music.join("moved.wav")).unwrap();
    l.scan(&music).unwrap();
    let moved = *with(&[]).iter().find(|i| !ids.contains(i)).unwrap();
    l.set_hash(moved, "content of b").unwrap();
    let mut tags = l.row(moved).unwrap().tags;
    tags.sort();
    assert_eq!(tags, [warm, dark]);
    // Once it has the content's hash, a tag taken off stays off.
    l.set_tag(warm, &[moved], false).unwrap();
    l.set_tag(dark, &[moved], false).unwrap();
    l.set_hash(moved, "content of b").unwrap();
    assert!(l.row(moved).unwrap().tags.is_empty());
    l.delete_tag(dark).unwrap();
    assert_eq!(l.row(b).unwrap().tags, [warm]);
    drop(l);
    assert_eq!(Library::open(&db).unwrap().tags().unwrap().len(), 1);
}

#[test]
fn rekordbox_stick_is_imported_once() {
    let root = Path::new("../rekordbox/tests/fixtures/demo_tracks");
    let l = Library::in_memory().unwrap();
    assert!(l.import_device("stick", "Stick", root).unwrap());
    assert!(!l.import_device("stick", "Stick", root).unwrap());
    let page = l.query(&Query { view: View::Device { key: "stick".into() }, sort: "bpm".into(), ..Default::default() }).unwrap();
    assert_eq!(page.rows.iter().map(|r| r.bpm.unwrap()).collect::<Vec<_>>(), [120.0, 128.0]);
    let (r, t) = l.rekordbox_track(page.rows[0].id).unwrap();
    assert!(rekordbox::read_anlz(&r, &t).unwrap().grid.is_some());
    l.set_connected(&[]).unwrap();
    assert!(l.row(page.rows[0].id).unwrap().missing);
}

#[test]
fn sticks_share_a_drive_letter_and_change_it() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let t = to.join(e.file_name());
            if e.path().is_dir() { copy(&e.path(), &t) } else { std::fs::copy(e.path(), t).map(drop).unwrap() }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let (d, e) = (dir.path().join("D"), dir.path().join("E2"));
    copy(Path::new("../rekordbox/tests/fixtures/demo_tracks"), &d);
    let l = Library::in_memory().unwrap();
    l.import_device("one", "One", &d).unwrap();
    l.import_device("two", "Two", &d).unwrap();
    let rows = |k: &str| l.query(&Query { view: View::Device { key: k.into() }, ..Default::default() }).unwrap().rows;
    let one = rows("one");
    assert_eq!((one.len(), rows("two").len()), (2, 2));
    let mine = l.create_playlist("Mine").unwrap();
    l.add_to_playlist(mine, &[one[0].id]).unwrap();

    // Plugged in elsewhere, then changed by Rekordbox: rows and playlists survive.
    std::fs::rename(&d, &e).unwrap();
    assert!(!l.import_device("one", "One", &e).unwrap());
    assert!(rows("one").iter().all(|r| Path::new(&r.path).starts_with(&e)));
    let pdb = rekordbox::pdb_path(&e);
    std::fs::File::options().write(true).open(&pdb).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    assert!(l.import_device("one", "One", &e).unwrap());
    assert_eq!(rows("one").iter().map(|r| r.id).collect::<Vec<_>>(), one.iter().map(|r| r.id).collect::<Vec<_>>());
    assert_eq!(l.playlist_tracks(mine).unwrap(), [one[0].id]);
}

#[test]
fn covers_come_from_the_tags_or_the_folder() {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Tag, TagExt, TagType};
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("x.wav");
    short(&f);
    let l = Library::in_memory().unwrap();
    let t = l.add_file(&f).unwrap();
    assert_eq!(l.artwork(t), None);
    std::fs::write(dir.path().join("cover.jpg"), b"beside").unwrap();
    assert_eq!(l.artwork(t).as_deref(), Some(&b"beside"[..]));
    let mut tag = Tag::new(TagType::Id3v2);
    for (kind, data) in [(PictureType::Artist, &b"band"[..]), (PictureType::CoverFront, b"front")] {
        tag.push_picture(Picture::unchecked(data.to_vec()).pic_type(kind).mime_type(MimeType::Jpeg).build());
    }
    tag.save_to_path(&f, WriteOptions::default()).unwrap();
    assert_eq!(l.artwork(t).as_deref(), Some(&b"front"[..]));
    assert_eq!(l.artwork(999), None);
}

#[test]
fn moved_folder_keeps_playlists() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("ż1/Documents"), dir.path().join("second/Documents"));
    std::fs::create_dir_all(old.join("sub")).unwrap();
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    short(&old.join("sub/One.wav"));
    let l = Library::in_memory().unwrap();
    l.add_folder(&old).unwrap();
    l.scan(&old).unwrap();
    let id = l.query(&Query::default()).unwrap().rows[0].id;
    l.create_playlist_with("Set", &[id]).unwrap();

    std::fs::rename(&old, &new).unwrap();
    l.move_folder(&old, &new).unwrap();
    assert_eq!(l.folders().unwrap(), std::slice::from_ref(&new));
    assert_eq!(l.scan(&new).unwrap(), ScanResult::default());
    let rows = l.query(&Query::default()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id, Path::new(&rows[0].path)), (id, new.join("sub/One.wav").as_path()));
    assert_eq!(l.playlists().unwrap()[0].tracks, 1);
}

#[test]
fn every_list_has_an_order() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("music");
    std::fs::create_dir_all(home.join("sub")).unwrap();
    let l = Library::open(&dir.path().join("library.db")).unwrap();
    l.add_folder(&home).unwrap();
    let add = |n: &str| {
        let f = home.join("sub").join(format!("{n}.wav"));
        short(&f);
        l.add_file(&f).unwrap()
    };
    let (a, b, c, d) = (add("a"), add("b"), add("c"), add("d"));
    let folder = |p: &Path| View::Folder { path: p.to_string_lossy().into() };
    let rows = |q: &Query| l.query(q).unwrap().rows.iter().map(|r| (r.id, r.number)).collect::<Vec<_>>();
    let ids = |view: &View| rows(&Query { view: view.clone(), ..Default::default() }).iter().map(|r| r.0).collect::<Vec<_>>();
    let all = View::All;
    let sub = folder(&home.join("sub"));
    assert_eq!(rows(&Query::default()), [(a, 1), (b, 2), (c, 3), (d, 4)]);

    l.move_in_list(&all, &[], &[d], Place::Number(2)).unwrap();
    assert_eq!(ids(&all), [a, d, b, c]);
    l.move_in_list(&all, &[], &[a, b], Place::After(c)).unwrap();
    assert_eq!(ids(&all), [d, c, a, b]);
    l.move_in_list(&all, &[], &[c], Place::Before(c)).unwrap();
    assert_eq!(ids(&all), [d, c, a, b]);
    assert!(l.move_in_list(&all, &[], &[c], Place::Before(999)).is_err());
    assert_eq!(ids(&sub), [a, b, c, d], "each list has its own order");
    l.move_in_list(&sub, &[], &[c], Place::Number(0)).unwrap();
    assert_eq!(ids(&sub), [c, a, b, d]);
    assert_eq!(ids(&folder(&home)), [a, b, c, d]);

    // The number says where a track is in the whole list.
    assert_eq!(rows(&Query { sort: "title".into(), ..Default::default() }), [(a, 3), (b, 4), (c, 2), (d, 1)]);
    assert_eq!(rows(&Query { sort: "number".into(), descending: true, ..Default::default() }), [(b, 4), (a, 3), (c, 2), (d, 1)]);
    assert_eq!(rows(&Query { text: "a".into(), view: sub.clone(), ..Default::default() }), [(a, 2)]);

    // Tags have an order as a list, and only hide tracks in another list.
    let t = l.create_tag("Good").unwrap();
    l.set_tag(t, &[a, b, d], true).unwrap();
    l.move_in_list(&all, &[t], &[d], Place::Number(1)).unwrap();
    assert_eq!(rows(&Query { tags: vec![t], ..Default::default() }), [(d, 1), (a, 2), (b, 3)]);
    assert_eq!(rows(&Query { tags: vec![t], view: sub.clone(), ..Default::default() }), [(a, 2), (b, 3), (d, 4)]);
    l.move_in_list(&sub, &[t], &[d], Place::Before(b)).unwrap();
    assert_eq!(ids(&sub), [c, a, d, b]);

    // New tracks come last, and the order follows a folder that is moved.
    let e = add("0");
    assert_eq!(ids(&sub), [c, a, d, b, e]);
    let there = dir.path().join("elsewhere");
    l.move_folder(&home, &there).unwrap();
    assert_eq!(ids(&folder(&there.join("sub"))), [c, a, d, b, e]);
}
