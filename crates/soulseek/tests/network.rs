//! Two clients and a small server on this computer.

use soulseek::fake_server::{FakeServer, PASSWORD};
use soulseek::{Account, Client, Lost, Quality, Refused, Status};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn account(server: &FakeServer, name: &str, share: Vec<PathBuf>) -> Account {
    // Port 0: any free one, so that tests can run side by side.
    Account { username: name.into(), password: PASSWORD.into(), port: 0, share, server: server.address.clone() }
}

fn login(a: &Account) -> Client {
    let mut c = Client::new(a).unwrap();
    c.connect().unwrap();
    c
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn search_and_download() {
    let dir = tempfile::tempdir().unwrap();
    let (shared, to) = (dir.path().join("shared"), dir.path().join("to"));
    std::fs::create_dir_all(shared.join("Album")).unwrap();
    let sound: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(shared.join("Album").join("Some Song.flac"), &sound).unwrap();
    std::fs::write(shared.join("Album").join("Some Song.txt"), "words").unwrap();

    let server = FakeServer::start().unwrap();
    let owner = login(&account(&server, "owner", vec![shared]));
    assert_eq!(owner.shared().1, 2);
    let me = login(&account(&server, "me", vec![]));

    me.search("some song").unwrap();
    let hit = until("an answer", || me.hits("some song").pop());
    assert_eq!((hit.user.as_str(), hit.name.as_str(), hit.folder.as_str()), ("owner", "Some Song.flac", "Album"));
    assert_eq!((hit.quality, hit.size), (Quality::Lossless, 3_000_000));
    assert_eq!(me.hits("some song").len(), 1, "the text file is not music");

    me.ask_folder(&hit.user, &hit.path).unwrap();
    let files = until("the folder", || me.folder(&hit.user, &hit.path));
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!((&files[0].path, files[0].size), (&hit.path, hit.size), "it can be asked for like the hit");

    let status = me.download(&hit.user, &hit.path, hit.size, &to).unwrap();
    until("the download", || match status.try_recv().ok()? {
        Status::Completed => Some(()),
        s @ (Status::Failed(_) | Status::TimedOut | Status::Cancelled) => panic!("{s:?}"),
        _ => None,
    });
    assert_eq!(std::fs::read(to.join("Some Song.flac")).unwrap(), sound);
}

#[test]
fn losing_the_connection() {
    let server = FakeServer::start().unwrap();
    let mut wrong = account(&server, "me", vec![]);
    wrong.password = "wrong".into();
    let r = Client::new(&wrong).unwrap().connect();
    assert!(matches!(&r, Err(Refused::Login(t)) if t.starts_with("Wrong password")), "{r:?}");

    let first = login(&account(&server, "me", vec![]));
    assert_eq!(first.lost(), None);
    let second = login(&account(&server, "me", vec![]));
    assert_eq!(until("the first to go", || first.lost()), Lost::Replaced);
    assert_eq!(second.lost(), None);
    server.drop_everyone();
    assert_eq!(until("the second to go", || second.lost()), Lost::Disconnected);
}
