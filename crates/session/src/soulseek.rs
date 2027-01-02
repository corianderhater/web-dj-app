//! Searching and downloading on Soulseek. Nothing here touches the network before the
//! user connects. One thread per connection does all the work; commands only leave
//! notes for it.

use crate::work::alive;
use crate::{AudioFormat, Event, Ffmpeg, Inner, Session, lock};
pub use ::soulseek::Hit;
use ::soulseek::{Account, Client, Lost, Refused, Status, Stop};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(100);
const SEARCH: Duration = Duration::from_secs(15);
const SHOWN: usize = 300;
/// How long another user has to say what is in a folder.
const FOLDER: Duration = Duration::from_secs(30);
#[cfg(not(target_os = "wasi"))]
/// Name of the app in the system's password store.
const SERVICE: &str = "org.offlinedj.desktop.soulseek";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoulseekSettings {
    pub username: String,
    /// The password is in the system's password store. It is never kept here.
    pub saved: bool,
    /// Where downloads go. `None` = a Soulseek folder in the user's music folder.
    pub folder: Option<PathBuf>,
    /// Put each day's downloads in a folder of their own in there.
    pub by_day: bool,
    /// What the names of those folders start with, before the date.
    pub day_prefix: String,
    /// Convert lossless downloads to this. Only the converted file is kept.
    pub convert: Option<AudioFormat>,
    /// Folders that other users can download from.
    pub share: Vec<PathBuf>,
    pub port: u16,
    pub at_start: bool,
    pub server: String,
}

impl Default for SoulseekSettings {
    fn default() -> Self {
        Self {
            username: String::new(),
            saved: false,
            folder: None,
            by_day: true,
            day_prefix: "dig session".into(),
            convert: None,
            share: vec![],
            port: 2234,
            at_start: false,
            server: ::soulseek::SERVER.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    #[default]
    Off,
    Connecting,
    On,
    /// The connection was lost and is tried again in a while.
    Waiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    /// Not asked for yet, because there is no connection.
    Waiting,
    /// In the other user's queue.
    Queued,
    Loading,
    Converting,
    Saving,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadView {
    pub id: u64,
    pub user: String,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub received: u64,
    /// Bytes per second.
    pub speed: f64,
    /// Place in the other user's queue.
    pub place: Option<u32>,
    pub state: JobState,
    pub error: Option<String>,
    /// Why a finished download was not converted.
    pub note: Option<String>,
    /// The track in the library, once it is there.
    pub track: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SoulseekView {
    pub state: LinkState,
    pub error: Option<String>,
    pub downloads: Vec<DownloadView>,
    pub ffmpeg: Ffmpeg,
}

struct Job {
    view: DownloadView,
    status: Option<Receiver<Status>>,
    /// A folder of its own, so that files of the same name cannot meet.
    dir: PathBuf,
    /// Folder of the day it was asked for. A long queue or a night does not split a session.
    session: String,
    convert: Option<AudioFormat>,
}

#[derive(Default)]
struct Link {
    state: LinkState,
    error: Option<String>,
    stop: Option<Stop>,
    client: Option<Arc<Client>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub(crate) struct Online {
    /// Rises with every connect and disconnect, which ends the thread before.
    run: AtomicU64,
    link: Mutex<Link>,
    jobs: Mutex<Vec<Job>>,
    /// A search that has not been sent yet.
    query: Mutex<Option<String>>,
    serial: AtomicU64,
    /// Rises with every folder asked for, which ends the wait for the one before.
    folder: AtomicU64,
    shown: Mutex<SoulseekView>,
    /// Finished files are put away one by one, so that each finds a free name.
    putting: Mutex<()>,
    ffmpeg: Mutex<Ffmpeg>,
    /// Files are converted one by one, to leave the computer to the decks.
    converting: Mutex<()>,
}

struct Search {
    query: String,
    since: Instant,
    answers: usize,
}

/// Where the password for the next connection comes from.
struct Login {
    account: Account,
    remember: bool,
    typed: bool,
    /// Keep trying when the first attempt finds no network.
    patient: bool,
}

impl Session {
    /// Called once when the app opens.
    pub(crate) fn start_soulseek(&self) {
        // Whatever was not finished when the app closed.
        let _ = std::fs::remove_dir_all(self.staging());
        self.look_for_ffmpeg();
        let s = self.state().settings.soulseek.clone();
        if s.at_start && s.saved {
            self.connect(&s.username, None, true, true);
        }
    }

    /// Emptied at every start. The name must differ from the download folder's by more
    /// than capitals, because both can be in the same place.
    fn staging(&self) -> PathBuf {
        self.0.paths.data.join("unfinished-downloads")
    }

    pub(crate) fn soulseek_view(&self) -> SoulseekView {
        let downloads = lock(&self.0.online.jobs).iter().map(|j| j.view.clone()).collect();
        let ffmpeg = *lock(&self.0.online.ffmpeg);
        let link = lock(&self.0.online.link);
        SoulseekView { state: link.state, error: link.error.clone(), downloads, ffmpeg }
    }

    /// Tells the UI, if there is anything new.
    fn show_soulseek(&self) {
        let view = self.soulseek_view();
        let mut shown = lock(&self.0.online.shown);
        if *shown != view {
            *shown = view.clone();
            self.emit(Event::Soulseek { view });
        }
    }

    // Commands ---------------------------------------------------------------

    /// Logs in, or creates the account if nobody has the name. Without a password the
    /// saved one is used. With `remember` it is saved once it has worked.
    pub fn soulseek_connect(&self, username: &str, password: Option<String>, remember: bool) -> Result<()> {
        ensure!(!username.trim().is_empty(), "Type a user name.");
        ensure!(password.as_ref().is_none_or(|p| !p.is_empty()), "Type a password.");
        self.connect(username.trim(), password, remember, false);
        Ok(())
    }

    fn connect(&self, username: &str, password: Option<String>, remember: bool, patient: bool) {
        let settings = self.state().settings.soulseek.clone();
        let account = Account {
            username: username.into(),
            password: password.clone().unwrap_or_default(),
            port: settings.port,
            share: settings.share,
            server: settings.server,
        };
        let login = Login { account, remember, typed: password.is_some(), patient };
        let o = &self.0.online;
        let run = o.run.fetch_add(1, Relaxed) + 1;
        let mut link = lock(&o.link);
        if let Some(s) = link.stop.take() {
            s.stop();
        }
        let before = link.thread.take();
        link.state = LinkState::Connecting;
        link.error = None;
        let w = Arc::downgrade(&self.0);
        let spawned = std::thread::Builder::new().name("soulseek".into()).spawn(move || {
            // It may still hold the port.
            if let Some(t) = before {
                let _ = t.join();
            }
            stay_connected(&w, run, login);
        });
        match spawned {
            Ok(t) => link.thread = Some(t),
            Err(e) => {
                link.state = LinkState::Off;
                link.error = Some(e.to_string());
            }
        }
        drop(link);
        self.show_soulseek();
    }

    /// Goes offline. Unfinished downloads wait for the next connection.
    pub fn soulseek_disconnect(&self) {
        let o = &self.0.online;
        o.run.fetch_add(1, Relaxed);
        {
            let mut link = lock(&o.link);
            if let Some(s) = link.stop.take() {
                s.stop();
            }
            link.state = LinkState::Off;
            link.error = None;
        }
        self.show_soulseek();
    }

    /// Goes offline and forgets the password.
    pub fn soulseek_sign_out(&self) -> Result<()> {
        self.soulseek_disconnect();
        let mut new = self.state().settings.clone();
        if new.soulseek.saved {
            forget_password(&new.soulseek.username);
        }
        new.soulseek.saved = false;
        new.soulseek.at_start = false;
        self.set_settings(new)
    }

    pub fn soulseek_search(&self, query: &str) -> Result<()> {
        ensure!(!query.trim().is_empty(), "Type something to search for.");
        self.online_now()?;
        *lock(&self.0.online.query) = Some(query.trim().into());
        Ok(())
    }

    fn online_now(&self) -> Result<Arc<Client>> {
        lock(&self.0.online.link).client.clone().context("Connect to Soulseek first.")
    }

    /// What is in the folder of a file from the search results. Waits for the other user.
    pub fn soulseek_folder(&self, user: &str, path: &str) -> Result<Vec<Hit>> {
        let client = self.online_now()?;
        let asked = &self.0.online.folder;
        let mine = asked.fetch_add(1, Relaxed) + 1;
        client.ask_folder(user, path).context("The folder could not be asked for")?;
        let since = Instant::now();
        while since.elapsed() < FOLDER {
            // An answer is given out only once, so it must go to the newest question.
            ensure!(asked.load(Relaxed) == mine, "Another folder was opened.");
            if let Some(files) = client.folder(user, path) {
                return Ok(files);
            }
            let same = self.online_now().is_ok_and(|c| Arc::ptr_eq(&c, &client));
            ensure!(same, "The connection to Soulseek was lost.");
            std::thread::sleep(TICK);
        }
        bail!("{user} did not say what is in this folder. They may be offline.")
    }

    /// Adds a file from the search results to the downloads.
    pub fn soulseek_download(&self, user: &str, path: &str, size: u64) -> Result<()> {
        let name = ::soulseek::safe_name(path).context("This file has a name that cannot be saved on this computer.")?;
        let settings = self.state().settings.soulseek.clone();
        let session = day_folder(&settings.day_prefix, &chrono::Local::now().format("%Y %m %d").to_string());
        let o = &self.0.online;
        {
            let mut jobs = lock(&o.jobs);
            let busy = |j: &Job| j.view.user == user && j.view.path == path && !matches!(j.view.state, JobState::Done | JobState::Failed);
            ensure!(!jobs.iter().any(busy), "This file is already on its way.");
            jobs.retain(|j| j.view.user != user || j.view.path != path);
            let view = DownloadView {
                id: o.serial.fetch_add(1, Relaxed) + 1,
                user: user.into(),
                path: path.into(),
                name: name.into(),
                size,
                received: 0,
                speed: 0.0,
                place: None,
                state: JobState::Waiting,
                error: None,
                note: None,
                track: None,
            };
            jobs.push(Job { view, status: None, dir: PathBuf::new(), session, convert: settings.convert });
        }
        self.show_soulseek();
        Ok(())
    }

    /// Starts a failed download again, from the beginning.
    pub fn soulseek_retry(&self, id: u64) {
        if let Some(j) = lock(&self.0.online.jobs).iter_mut().find(|j| j.view.id == id && j.view.state == JobState::Failed) {
            j.wait();
        }
        self.show_soulseek();
    }

    /// Stops a download, or takes a finished one off the list. The file stays.
    pub fn soulseek_remove(&self, id: u64) {
        let client = self.online_now().ok();
        lock(&self.0.online.jobs).retain(|j| {
            if j.view.id != id || matches!(j.view.state, JobState::Converting | JobState::Saving) {
                return true;
            }
            j.abandon(client.as_deref());
            false
        });
        self.show_soulseek();
    }

    pub(crate) fn share_changed(&self, folders: Vec<PathBuf>) {
        let Ok(client) = self.online_now() else { return };
        let s = self.clone();
        // Reading a large folder takes a while.
        std::thread::spawn(move || {
            if let Err(e) = client.share(&folders) {
                s.error(format!("Could not change the shared folders: {e:#}"));
            }
        });
    }

    // The connection's thread ------------------------------------------------

    fn set_link(&self, run: u64, state: LinkState, error: Option<String>, client: Option<Arc<Client>>) {
        {
            let mut link = lock(&self.0.online.link);
            // Checked under the lock: a newer connection's state must stay.
            if self.0.online.run.load(Relaxed) != run {
                return;
            }
            link.state = state;
            link.error = error;
            link.client = client;
        }
        self.show_soulseek();
    }

    /// The login worked.
    fn remember_login(&self, l: &Login) {
        let mut new = self.state().settings.clone();
        let s = &mut new.soulseek;
        if l.typed && s.saved && (!l.remember || s.username != l.account.username) {
            forget_password(&s.username);
        }
        s.username = l.account.username.clone();
        if l.typed {
            s.saved = l.remember
                && match entry(&s.username).and_then(|e| e.set_password(&l.account.password)) {
                    Ok(()) => true,
                    Err(e) => {
                        self.error(format!("The password could not be saved: {e}"));
                        false
                    }
                };
            s.at_start &= s.saved;
        }
        if new != self.state().settings
            && let Err(e) = self.set_settings(new)
        {
            self.error(format!("{e:#}"));
        }
    }

    /// One round of work while connected.
    fn serve(&self, c: &Client, n: u32, search: &mut Option<Search>) {
        let asked = lock(&self.0.online.query).take();
        if let Some(query) = asked {
            if let Some(old) = search.take() {
                c.forget(&old.query);
            }
            match c.search(&query) {
                Ok(()) => {
                    self.emit(Event::SoulseekHits { query: query.clone(), hits: vec![], searching: true });
                    *search = Some(Search { query, since: Instant::now(), answers: 0 });
                }
                Err(e) => self.error(format!("The search could not be sent: {e:#}")),
            }
        }
        if let Some(s) = search
            && n.is_multiple_of(5)
        {
            let answers = c.answers(&s.query);
            let over = s.since.elapsed() >= SEARCH;
            if answers != s.answers || over {
                s.answers = answers;
                let hits = ::soulseek::best(c.hits(&s.query), SHOWN);
                self.emit(Event::SoulseekHits { query: s.query.clone(), hits, searching: !over });
            }
            if over {
                c.forget(&s.query);
                *search = None;
            }
        }
        self.serve_downloads(c, n);
        if n.is_multiple_of(4) {
            self.show_soulseek();
        }
    }

    fn serve_downloads(&self, c: &Client, n: u32) {
        let o = &self.0.online;
        let mut jobs = lock(&o.jobs);
        if n.is_multiple_of(20) && jobs.iter().any(|j| j.view.state == JobState::Queued) {
            let places = c.places();
            for j in jobs.iter_mut() {
                j.view.place = places.iter().find(|(u, p, _)| *u == j.view.user && *p == j.view.path).map(|x| x.2);
            }
        }
        for j in jobs.iter_mut() {
            if j.view.state == JobState::Waiting {
                j.dir = self.staging().join(o.serial.fetch_add(1, Relaxed).to_string());
                let asked = std::fs::create_dir_all(&j.dir)
                    .map_err(Into::into)
                    .and_then(|()| c.download(&j.view.user, &j.view.path, j.view.size, &j.dir));
                match asked {
                    Ok(r) => {
                        j.status = Some(r);
                        j.view.state = JobState::Queued;
                    }
                    Err(e) => j.fail(format!("{e:#}")),
                }
            }
            if j.follow() {
                let (s, id, file, size) = (self.clone(), j.view.id, j.dir.join(&j.view.name), j.view.size);
                let (session, convert) = (j.session.clone(), j.convert);
                std::thread::spawn(move || s.finish_download(id, &file, size, &session, convert));
            }
        }
    }

    fn finish_download(&self, id: u64, file: &Path, size: u64, session: &str, convert: Option<AudioFormat>) {
        let mut note = None;
        let r = whole(file, size).and_then(|()| {
            let made = convert.filter(|f| f.wanted(file)).map(|f| {
                self.set_job(id, JobState::Converting);
                let made = self.convert(file, f);
                self.set_job(id, JobState::Saving);
                made
            });
            let file = match made {
                Some(Ok(new)) => new,
                // Better in the wrong format than not at all.
                Some(Err(e)) => {
                    note = Some(format!("Not converted: {e:#}"));
                    file.into()
                }
                None => file.into(),
            };
            Ok((self.take_in(&file, session)?, file))
        });
        if let Some(j) = lock(&self.0.online.jobs).iter_mut().find(|j| j.view.id == id) {
            match r {
                Ok((track, file)) => {
                    j.view.state = JobState::Done;
                    j.view.note = note;
                    j.view.name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    j.view.track = Some(track);
                    let _ = std::fs::remove_dir_all(&j.dir);
                }
                Err(e) => j.fail(format!("{e:#}")),
            }
        }
        self.show_soulseek();
    }

    fn set_job(&self, id: u64, state: JobState) {
        if let Some(j) = lock(&self.0.online.jobs).iter_mut().find(|j| j.view.id == id) {
            j.view.state = state;
        }
        self.show_soulseek();
    }

    // FFmpeg -----------------------------------------------------------------

    #[cfg(not(any(target_os = "ios", target_os = "wasi")))]
    fn ffmpeg_dir(&self) -> PathBuf {
        self.0.paths.data.join("ffmpeg")
    }

    fn set_ffmpeg(&self, to: Ffmpeg) {
        *lock(&self.0.online.ffmpeg) = to;
        self.show_soulseek();
    }

    #[cfg(not(any(target_os = "ios", target_os = "wasi")))]
    fn look_for_ffmpeg(&self) {
        let (w, dir) = (Arc::downgrade(&self.0), self.ffmpeg_dir());
        std::thread::spawn(move || {
            let found = crate::convert::find(&dir).is_some();
            let Some(s) = alive(&w) else { return };
            // A download may have started in the meantime.
            if *lock(&s.0.online.ffmpeg) == Ffmpeg::Unknown {
                s.set_ffmpeg(if found { Ffmpeg::Ready } else { Ffmpeg::Missing });
            }
        });
    }

    /// Downloads FFmpeg, which converts downloads. Returns when it is there.
    #[cfg(not(any(target_os = "ios", target_os = "wasi")))]
    pub fn get_ffmpeg(&self) -> Result<()> {
        {
            let mut now = lock(&self.0.online.ffmpeg);
            if matches!(*now, Ffmpeg::Loading(_) | Ffmpeg::Ready) {
                return Ok(());
            }
            *now = Ffmpeg::Loading(0);
        }
        self.show_soulseek();
        let done = crate::convert::install(&self.ffmpeg_dir(), |percent| {
            if *lock(&self.0.online.ffmpeg) != Ffmpeg::Loading(percent) {
                self.set_ffmpeg(Ffmpeg::Loading(percent));
            }
        });
        self.set_ffmpeg(if done.is_ok() { Ffmpeg::Ready } else { Ffmpeg::Missing });
        done.context("FFmpeg could not be downloaded")
    }

    #[cfg(not(any(target_os = "ios", target_os = "wasi")))]
    fn convert(&self, file: &Path, to: AudioFormat) -> Result<PathBuf> {
        let _one = lock(&self.0.online.converting);
        while matches!(*lock(&self.0.online.ffmpeg), Ffmpeg::Unknown | Ffmpeg::Loading(_)) {
            ensure!(!self.0.closing.load(Relaxed), "The app was closed");
            std::thread::sleep(TICK);
        }
        let program = crate::convert::find(&self.ffmpeg_dir()).context("FFmpeg is missing")?;
        crate::convert::convert(&program, file, to)
    }

    // An iOS app or a web page cannot start other programs.
    #[cfg(any(target_os = "ios", target_os = "wasi"))]
    fn look_for_ffmpeg(&self) {
        self.set_ffmpeg(Ffmpeg::Missing);
    }

    #[cfg(any(target_os = "ios", target_os = "wasi"))]
    pub fn get_ffmpeg(&self) -> Result<()> {
        bail!("Converting does not work on this device.")
    }

    #[cfg(any(target_os = "ios", target_os = "wasi"))]
    fn convert(&self, _: &Path, _: AudioFormat) -> Result<PathBuf> {
        let _one = lock(&self.0.online.converting);
        bail!("this does not work on this device")
    }

    /// Moves a finished file to the download folder and adds it to the library. Never
    /// replaces a file that is there already.
    fn take_in(&self, file: &Path, session: &str) -> Result<i64> {
        let _one = lock(&self.0.online.putting);
        let settings = self.state().settings.soulseek.clone();
        let folder = settings.folder.unwrap_or_else(|| self.0.paths.music.join("Soulseek"));
        let into = if settings.by_day { folder.join(session) } else { folder.clone() };
        std::fs::create_dir_all(&into).with_context(|| format!("Cannot create {}", into.display()))?;
        let to = free_path(&into, file.file_name().context("The file has no name")?.as_ref());
        move_file(file, &to).with_context(|| format!("Cannot write to {}", into.display()))?;
        let lib = &self.0.library;
        if !lib.folders()?.iter().any(|f| folder.starts_with(f)) {
            self.add_folder(&folder)?;
        }
        // The folder is watched too, but this way it can go on a deck at once.
        let id = lib.add_file(&to)?;
        self.0.analysis_wanted.store(true, Relaxed);
        self.emit(Event::Library);
        Ok(id)
    }
}

impl Job {
    fn wait(&mut self) {
        self.status = None;
        let v = &mut self.view;
        (v.state, v.received, v.speed, v.place, v.error) = (JobState::Waiting, 0, 0.0, None, None);
    }

    fn fail(&mut self, why: String) {
        self.wait();
        self.view.state = JobState::Failed;
        self.view.error = Some(why);
        self.clean();
    }

    fn clean(&self) {
        if !self.dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn abandon(&self, c: Option<&Client>) {
        if let (Some(c), JobState::Queued | JobState::Loading) = (c, self.view.state) {
            c.cancel(&self.view.user, &self.view.path);
        }
        self.clean();
    }

    /// Reads the news about a transfer. Returns true when the file is complete.
    fn follow(&mut self) -> bool {
        loop {
            let Some(status) = &self.status else { return false };
            match status.try_recv() {
                Ok(Status::Queued) => self.view.state = JobState::Queued,
                Ok(Status::InProgress { bytes_downloaded, speed_bytes_per_sec, .. }) => {
                    self.view.state = JobState::Loading;
                    self.view.received = bytes_downloaded;
                    self.view.speed = speed_bytes_per_sec;
                }
                Ok(Status::Paused { .. }) | Err(TryRecvError::Empty) => return false,
                Ok(Status::Completed) => {
                    self.status = None;
                    self.view.state = JobState::Saving;
                    self.view.received = self.view.size;
                    return true;
                }
                Ok(Status::Failed(why)) => self.fail(why.unwrap_or_else(|| "The other user stopped the transfer.".into())),
                Ok(Status::TimedOut) => self.fail("The other user did not answer.".into()),
                Ok(Status::Cancelled) | Err(TryRecvError::Disconnected) => self.fail("The transfer was stopped.".into()),
            }
        }
    }
}

/// Runs until the user disconnects, the login is refused or the app closes.
fn stay_connected(w: &Weak<Inner>, run: u64, mut login: Login) {
    let current = || alive(w).filter(|s| s.0.online.run.load(Relaxed) == run);
    let off = |why: String| {
        if let Some(s) = current() {
            s.set_link(run, LinkState::Off, Some(why), None);
        }
    };
    if !login.typed {
        match entry(&login.account.username).and_then(|e| e.get_password()) {
            Ok(p) => login.account.password = p,
            Err(_) => return off("The saved password is gone. Type it again.".into()),
        }
    }
    let mut pause = Duration::from_secs(5);
    loop {
        let mut client = match Client::new(&login.account) {
            Ok(c) => c,
            Err(e) => return off(format!("{e:#}")),
        };
        {
            let Some(s) = current() else { return };
            lock(&s.0.online.link).stop = Some(client.stopper());
            s.set_link(run, LinkState::Connecting, None, None);
        }
        // Disconnecting in between has not seen the stopper.
        if current().is_none() {
            return;
        }
        let problem = match client.connect() {
            Ok(()) => {
                let client = Arc::new(client);
                let Some(s) = current() else { return };
                s.set_link(run, LinkState::On, None, Some(client.clone()));
                s.remember_login(&login);
                drop(s);
                // From now on this is an ordinary reconnect with the same password.
                (login.typed, login.patient) = (false, true);
                pause = Duration::from_secs(5);
                match while_connected(&current, &client) {
                    None => return,
                    Some(Lost::Replaced) => {
                        return off("Somebody logged in with this account in another program, so this connection was closed.".into());
                    }
                    Some(Lost::Disconnected) => "The connection to Soulseek was lost.".to_string(),
                }
            }
            Err(Refused::Login(e)) => return off(e),
            Err(Refused::Network(e)) if !login.patient => return off(e),
            Err(Refused::Network(e)) => e,
        };
        let Some(s) = current() else { return };
        s.set_link(run, LinkState::Waiting, Some(problem), None);
        drop(s);
        let since = Instant::now();
        while since.elapsed() < pause {
            std::thread::sleep(TICK);
            if current().is_none() {
                return;
            }
        }
        pause = (pause * 2).min(Duration::from_secs(300));
    }
}

/// Returns why the connection ended, or `None` if we ended it.
fn while_connected(current: &dyn Fn() -> Option<Session>, client: &Arc<Client>) -> Option<Lost> {
    let mut search = None;
    let mut n = 0u32;
    let mut last = current()?;
    let lost = loop {
        last.serve(client, n, &mut search);
        n = n.wrapping_add(1);
        if let Some(l) = client.lost() {
            break Some(l);
        }
        std::thread::sleep(TICK);
        match current() {
            Some(s) => last = s,
            None => break None,
        }
    };
    if let Some(s) = search {
        let hits = ::soulseek::best(client.hits(&s.query), SHOWN);
        last.emit(Event::SoulseekHits { query: s.query, hits, searching: false });
    }
    let mut link = lock(&last.0.online.link);
    // A newer connection may have put its own there.
    if link.client.as_ref().is_some_and(|c| Arc::ptr_eq(c, client)) {
        link.client = None;
    }
    drop(link);
    for j in lock(&last.0.online.jobs).iter_mut().filter(|j| matches!(j.view.state, JobState::Queued | JobState::Loading)) {
        j.abandon(Some(client));
        j.wait();
    }
    last.show_soulseek();
    lost
}

#[cfg(not(any(target_os = "ios", target_os = "wasi")))]
fn entry(username: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, username)
}

/// A web page has no password store, and cannot reach the network behind it either.
#[cfg(target_os = "wasi")]
fn entry(_: &str) -> Result<NoStore> {
    bail!("a web page cannot keep passwords")
}

#[cfg(target_os = "wasi")]
struct NoStore;

#[cfg(target_os = "wasi")]
impl NoStore {
    fn set_password(&self, _: &str) -> Result<()> {
        Ok(())
    }
    fn get_password(&self) -> Result<String> {
        Ok(String::new())
    }
}

#[cfg(target_os = "ios")]
fn entry(username: &str) -> keyring_core::Result<keyring_core::Entry> {
    static STORE: std::sync::Once = std::sync::Once::new();
    STORE.call_once(|| {
        if let Ok(s) = apple_native_keyring_store::protected::Store::new() {
            keyring_core::set_default_store(s);
        }
    });
    keyring_core::Entry::new(SERVICE, username)
}

#[cfg(not(target_os = "wasi"))]
fn forget_password(username: &str) {
    let _ = entry(username).and_then(|e| e.delete_credential());
}

#[cfg(target_os = "wasi")]
fn forget_password(_: &str) {}

/// `dig session 2026 12 25`, or only the date without a prefix. The user types the prefix,
/// so what cannot be in the name of one folder is left out.
fn day_folder(prefix: &str, date: &str) -> String {
    let ok = |c: &char| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c);
    let clean: String = prefix.chars().filter(ok).collect();
    let short: String = clean.trim_start_matches(['.', ' ']).chars().take(60).collect();
    format!("{} {date}", short.trim_end()).trim_start().into()
}

/// Checks that a file arrived in one piece.
fn whole(file: &Path, size: u64) -> Result<()> {
    let got = file.metadata().context("The file did not arrive")?.len();
    ensure!(got == size, "Only {got} of {size} bytes arrived");
    ensure!(decode::read_meta(file).0.duration > 0.0, "The file is damaged or not music");
    Ok(())
}

/// `Song.flac`, or `Song (2).flac` if that is taken.
fn free_path(folder: &Path, name: &Path) -> PathBuf {
    let text = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = (text(name.file_stem()), text(name.extension()));
    let numbered = (2..).map(|n| folder.join(format!("{stem} ({n}).{ext}")));
    std::iter::once(folder.join(name)).chain(numbered).find(|p| !p.exists()).unwrap_or_else(|| folder.join(name))
}

/// Moves a file, also to another drive. The folder is watched, so a copy gets its real
/// name only when it is complete.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let done = std::fs::copy(from, &part).and_then(|_| std::fs::rename(&part, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    } else {
        let _ = std::fs::remove_file(from);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_folder_of_a_day() {
        let name = |prefix| day_folder(prefix, "2026 12 25");
        assert_eq!(name("dig session"), "dig session 2026 12 25");
        assert_eq!(name("  "), "2026 12 25");
        assert_eq!(name(r"..\..\a/b: c "), "ab c 2026 12 25");
        assert_eq!(name("C:/"), "C 2026 12 25");
    }

    #[test]
    fn never_the_name_of_another_file() {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        assert_eq!(free_path(d.path(), "a.b.mp3".as_ref()), at("a.b.mp3"));
        std::fs::write(at("a.b.mp3"), "1").unwrap();
        assert_eq!(free_path(d.path(), "a.b.mp3".as_ref()), at("a.b (2).mp3"));
        std::fs::write(at("a.b (2).mp3"), "2").unwrap();
        assert_eq!(free_path(d.path(), "a.b.mp3".as_ref()), at("a.b (3).mp3"));
    }
}
