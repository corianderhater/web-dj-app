//! Downloads from another client over a small server on this computer. The password
//! is not remembered, so the system's password store is left alone.

use analysis::synth::{Spec, write_wav};
use core_model::Meter;
use session::*;
use soulseek::fake_server::{FakeServer, PASSWORD};
use soulseek::{Account, Client, Hit};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Found = Arc<Mutex<Vec<Hit>>>;

fn until(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(30), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn open(dir: &Path, server: &str) -> (Session, Found) {
    let found = Found::default();
    let f = found.clone();
    // One folder for both, as with OFFLINE_DJ_DATA.
    let paths = Paths { data: dir.join("data"), music: dir.join("data") };
    let s = Session::open(paths, move |e| {
        if let Event::SoulseekHits { hits, .. } = e {
            *f.lock().unwrap() = hits;
        }
    })
    .unwrap();
    let mut settings = s.snapshot().settings;
    settings.soulseek.server = server.into();
    settings.soulseek.port = 0;
    s.set_settings(settings).unwrap();
    (s, found)
}

fn link(s: &Session) -> (LinkState, Option<String>) {
    let v = s.snapshot().soulseek;
    (v.state, v.error)
}

fn owner(server: &FakeServer, share: &Path) -> Client {
    let a = Account { username: "owner".into(), password: PASSWORD.into(), port: 0, share: vec![share.into()], server: server.address.clone() };
    let mut c = Client::new(&a).unwrap();
    c.connect().unwrap();
    c
}

#[test]
fn from_search_to_library() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    let mut spec = Spec::new(240.0, Meter::grouped(7, 8, &[2, 2, 3]));
    spec.seconds = 40.0;
    write_wav(&shared.join("Seven Up.wav"), &spec).unwrap();
    std::fs::write(shared.join("Seven Broken.mp3"), vec![7; 50_000]).unwrap();

    let server = FakeServer::start().unwrap();
    let _owner = owner(&server, &shared);
    let (s, found) = open(dir.path(), &server.address);
    assert_eq!(link(&s), (LinkState::Off, None));
    assert!(s.soulseek_search("seven").is_err(), "not connected yet");

    s.soulseek_connect("me", Some("wrong".into()), false).unwrap();
    until("the refusal", || link(&s).0 == LinkState::Off);
    assert!(link(&s).1.unwrap().starts_with("Wrong password"));
    s.soulseek_connect("me", Some(PASSWORD.into()), false).unwrap();
    until("the login", || link(&s).0 == LinkState::On);
    until("the settings", || s.snapshot().settings.soulseek.username == "me");
    assert!(!s.snapshot().settings.soulseek.saved);

    s.soulseek_search("seven").unwrap();
    until("both files", || found.lock().unwrap().len() == 2);
    let hits = found.lock().unwrap().clone();
    let get = |name: &str| {
        let h = hits.iter().find(|h| h.name == name).unwrap();
        s.soulseek_download(&h.user, &h.path, h.size).unwrap();
    };
    let mut files = s.soulseek_folder(&hits[0].user, &hits[0].path).unwrap();
    files.retain(|f| hits.iter().any(|h| h.path == f.path && h.size == f.size));
    assert_eq!(files.len(), 2, "the folder has the files that were found");
    let downloads = || s.snapshot().soulseek.downloads;
    let settled = |n: usize| downloads().len() == n && downloads().iter().all(|d| matches!(d.state, JobState::Done | JobState::Failed));

    get("Seven Up.wav");
    get("Seven Broken.mp3");
    until("two downloads", || settled(2));
    let d = downloads();
    assert_eq!((d[0].state, d[0].error.as_deref()), (JobState::Done, None));
    assert_eq!(d[1].state, JobState::Failed, "{:?}", d[1]);
    let base = dir.path().join("data").join("Soulseek");
    let folder = std::fs::read_dir(&base).unwrap().next().unwrap().unwrap().path();
    let day = folder.file_name().unwrap().to_str().unwrap().strip_prefix("dig session ").unwrap();
    assert!(day.len() == 10 && day.split(' ').all(|n| n.parse::<u32>().is_ok()), "{day}");
    let names = || {
        let mut v: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    assert_eq!(names(), ["Seven Up.wav"]);

    let row = || s.library().row(d[0].track.unwrap()).unwrap();
    until("the analysis", || row().analysed);
    assert_eq!((row().title.as_str(), row().meter.as_deref()), ("Seven Up", Some("7/8")));
    assert_eq!(s.library().folders().unwrap(), std::slice::from_ref(&base));

    // The same file again must not replace the first.
    get("Seven Up.wav");
    until("the second copy", || settled(2));
    assert_eq!(names(), ["Seven Up (2).wav", "Seven Up.wav"]);
    let left = std::fs::read_dir(dir.path().join("data").join("unfinished-downloads")).unwrap().count();
    assert_eq!(left, 0, "nothing stays behind");
    // The folder was scanned as well; no file may be listed twice.
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(s.library().query(&Default::default()).unwrap().total, 2);

    // With another name for the folder of the day.
    let mut settings = s.snapshot().settings;
    settings.soulseek.day_prefix = "crate".into();
    s.set_settings(settings).unwrap();
    get("Seven Up.wav");
    until("the copy in the renamed folder", || settled(2));
    assert!(base.join(format!("crate {day}")).join("Seven Up.wav").is_file());

    // Without a folder for the day.
    let mut settings = s.snapshot().settings;
    settings.soulseek.by_day = false;
    s.set_settings(settings).unwrap();
    get("Seven Up.wav");
    until("the copy without a folder", || settled(2));
    assert!(base.join("Seven Up.wav").is_file());

    for d in downloads() {
        s.soulseek_remove(d.id);
    }
    assert!(downloads().is_empty());
    assert_eq!(names().len(), 2, "taking a download off the list keeps the file");
    s.soulseek_disconnect();
    assert_eq!(link(&s), (LinkState::Off, None));
    s.close();
    drop(s);
    let (s, _) = open(dir.path(), &server.address);
    assert_eq!(names().len(), 2, "starting again keeps the downloads");
    s.close();
}

/// Downloads the first file that was found, to be converted.
fn converted(s: &Session, found: &Found, format: AudioFormat) -> DownloadView {
    let mut settings = s.snapshot().settings;
    settings.soulseek.convert = Some(format);
    s.set_settings(settings).unwrap();
    let h = found.lock().unwrap()[0].clone();
    s.soulseek_download(&h.user, &h.path, h.size).unwrap();
    let last = || s.snapshot().soulseek.downloads.pop().unwrap();
    until("the converted download", || matches!(last().state, JobState::Done | JobState::Failed));
    assert_eq!((last().state, last().error), (JobState::Done, None));
    last()
}

fn share_one(dir: &Path, strange: bool) -> (FakeServer, Client, Session, Found) {
    let shared = dir.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    let mut spec = Spec::new(120.0, Meter::new(4, 4));
    spec.seconds = 20.0;
    let file = shared.join("Some Song.wav");
    write_wav(&file, &spec).unwrap();
    if strange {
        let mut b = std::fs::read(&file).unwrap();
        let frames = (b.len() as u32 - 44) / 4;
        b[20..22].copy_from_slice(&0x7777u16.to_le_bytes());
        b.splice(36..36, [&b"fact\x04\0\0\0"[..], &frames.to_le_bytes()].concat());
        let size = b.len() as u32 - 8;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        std::fs::write(&file, b).unwrap();
    }
    let server = FakeServer::start().unwrap();
    let owner = owner(&server, &shared);
    let (s, found) = open(dir, &server.address);
    login(&s);
    s.soulseek_search("song").unwrap();
    until("the file", || found.lock().unwrap().len() == 1);
    (server, owner, s, found)
}

#[test]
fn keeps_the_original_when_it_cannot_be_converted() {
    let dir = tempfile::tempdir().unwrap();
    // Nobody knows this codec, so this fails with and without FFmpeg.
    let (_server, _owner, s, found) = share_one(dir.path(), true);
    let d = converted(&s, &found, AudioFormat::Mp3);
    assert_eq!(d.name, "Some Song.wav");
    assert!(d.note.unwrap().starts_with("Not converted: "));
    assert!(s.library().row(d.track.unwrap()).unwrap().path.ends_with("Some Song.wav"));
    s.close();
}

/// Run with `--ignored`. Downloads FFmpeg from the internet if this computer has none.
#[test]
#[ignore]
fn converts_with_the_real_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, _owner, s, found) = share_one(dir.path(), false);
    until("looking for FFmpeg", || s.snapshot().soulseek.ffmpeg != Ffmpeg::Unknown);
    s.get_ffmpeg().unwrap();
    assert_eq!(s.snapshot().soulseek.ffmpeg, Ffmpeg::Ready);
    for (format, name) in [(AudioFormat::Mp3, "Some Song.mp3"), (AudioFormat::Aiff, "Some Song.aiff")] {
        let d = converted(&s, &found, format);
        assert_eq!((d.name.as_str(), d.note), (name, None));
        let row = s.library().row(d.track.unwrap()).unwrap();
        assert!(row.path.ends_with(name) && (row.duration - 20.0).abs() < 0.1, "{row:?}");
        let folder = Path::new(&row.path).parent().unwrap().to_owned();
        assert!(!folder.join("Some Song.wav").exists(), "only the converted file is kept");
    }
    s.close();
}

fn login(s: &Session) {
    s.soulseek_connect("me", Some(PASSWORD.into()), false).unwrap();
    until("the login", || link(s).0 == LinkState::On);
}

#[test]
fn downloads_wait_for_a_connection() {
    let dir = tempfile::tempdir().unwrap();
    // Port 9 answers nobody, and nothing here should even try.
    let (s, _) = open(dir.path(), "127.0.0.1:9");
    s.soulseek_download("owner", r"@@x\a.mp3", 10).unwrap();
    assert!(s.soulseek_download("owner", r"@@x\a.mp3", 10).is_err(), "twice at once");
    assert!(s.soulseek_download("owner", r"@@x\..", 10).is_err());
    let d = s.snapshot().soulseek.downloads;
    assert_eq!((d.len(), d[0].state), (1, JobState::Waiting));
    s.soulseek_remove(d[0].id);
    assert!(s.snapshot().soulseek.downloads.is_empty());
    s.close();
}

#[test]
fn a_user_who_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let server = FakeServer::start().unwrap();
    let (s, _) = open(dir.path(), &server.address);
    login(&s);
    s.soulseek_download("nobody", r"@@x\a.mp3", 10).unwrap();
    until("the failure", || s.snapshot().soulseek.downloads[0].state == JobState::Failed);
    s.close();
}

#[test]
fn comes_back_after_a_loss_but_gives_way_to_another_login() {
    let dir = tempfile::tempdir().unwrap();
    let server = FakeServer::start().unwrap();
    let (s, _) = open(dir.path(), &server.address);
    login(&s);
    server.drop_everyone();
    until("the loss", || link(&s).0 == LinkState::Waiting);
    until("coming back by itself", || link(&s).0 == LinkState::On);

    let a = Account { username: "me".into(), password: PASSWORD.into(), port: 0, share: vec![], server: server.address.clone() };
    let mut other = Client::new(&a).unwrap();
    other.connect().unwrap();
    until("giving way", || link(&s).0 == LinkState::Off);
    assert!(link(&s).1.unwrap().contains("another program"));
    s.close();
}

#[test]
fn connecting_twice_leaves_one_connection() {
    let dir = tempfile::tempdir().unwrap();
    let server = FakeServer::start().unwrap();
    let (s, _) = open(dir.path(), &server.address);
    s.soulseek_connect("me", Some(PASSWORD.into()), false).unwrap();
    login(&s);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(link(&s), (LinkState::On, None));
    s.close();
}
