//! Searching and downloading on the Soulseek network. Everything that knows the
//! library behind it is in this crate, so that it can be replaced.

pub mod fake_server;
mod hit;

pub use hit::{Hit, Quality, best, safe_name};
pub use soulseek_rs::DownloadStatus as Status;

use anyhow::{Result, anyhow, bail};
use soulseek_rs::{CancelHandle, ClientSettings, ClientVersion, PeerAddress, SessionLoss, SoulseekRs};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

pub const SERVER: &str = "server.slsknet.org:2416";

/// The library's own number with a minor version from its block for experiments.
/// A public release needs a block of its own:
/// <https://github.com/michel/soulseek-rs/issues/12>.
const VERSION: ClientVersion = ClientVersion { major: ClientVersion::MAJOR, minor: 9900 };

#[derive(Clone)]
pub struct Account {
    pub username: String,
    pub password: String,
    /// Other users connect to this port. Another one is used if it is taken.
    pub port: u16,
    /// Folders that other users can search and download from.
    pub share: Vec<PathBuf>,
    /// `host:port`
    pub server: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The same account logged in somewhere else.
    Replaced,
    Disconnected,
}

/// Why connecting failed.
#[derive(Debug)]
pub enum Refused {
    /// Trying again will not help.
    Login(String),
    Network(String),
}

/// One connection to the network. Dropping it logs out.
pub struct Client(soulseek_rs::Client);

/// Ends [`Client::connect`] early from another thread.
#[derive(Clone)]
pub struct Stop(CancelHandle);

impl Stop {
    pub fn stop(&self) {
        self.0.cancel();
    }
}

impl Client {
    /// Does not touch the network yet.
    pub fn new(a: &Account) -> Result<Self> {
        let (host, port) = a.server.rsplit_once(':').ok_or_else(|| anyhow!("the server address needs a port"))?;
        Ok(Self(soulseek_rs::Client::with_settings(ClientSettings {
            server_address: PeerAddress::new(host.into(), port.parse()?),
            enable_listen: true,
            listen_port: a.port,
            shared_directories: texts(&a.share),
            version: VERSION,
            ..ClientSettings::new(&a.username, &a.password)
        })))
    }

    pub fn stopper(&self) -> Stop {
        Stop(self.0.cancel_handle())
    }

    /// Connects and logs in. Reads the shared folders first, which can take a while.
    pub fn connect(&mut self) -> Result<(), Refused> {
        self.0.connect().map_err(refused)?;
        match self.0.login() {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refused::Login("Soulseek refused the login.".into())),
            Err(e) => Err(refused(e)),
        }
    }

    pub fn lost(&self) -> Option<Lost> {
        self.0.session_loss().map(|l| match l {
            SessionLoss::Displaced => Lost::Replaced,
            SessionLoss::Disconnected => Lost::Disconnected,
        })
    }

    /// Sends a search. Answers trickle in; read them with [`Client::hits`].
    pub fn search(&self, query: &str) -> Result<()> {
        let _ = self.0.forget_search(query);
        // Without a waiting time this only sends the question.
        self.0.search(query, Duration::ZERO).map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// How many users have answered so far.
    pub fn answers(&self, query: &str) -> usize {
        self.0.get_search_results_count(query)
    }

    /// Every playable file found so far, in no particular order.
    pub fn hits(&self, query: &str) -> Vec<Hit> {
        self.0.get_search_results(query).iter().flat_map(Hit::from_answer).collect()
    }

    /// Later answers to this search are dropped.
    pub fn forget(&self, query: &str) {
        let _ = self.0.forget_search(query);
    }

    /// Asks a user what is in the folder of one of their files. The answer comes later;
    /// take it with [`Client::folder`].
    pub fn ask_folder(&self, user: &str, path: &str) -> Result<()> {
        let folder = hit::split(path).0;
        if folder.is_empty() {
            bail!("this file is not in a folder");
        }
        // An older answer that nobody took.
        let _ = self.0.take_folder_contents(user, folder);
        self.0.request_folder_contents(user, folder).map_err(|e| anyhow!("{e}"))
    }

    /// The playable files in the folder of this file, once the user has answered.
    pub fn folder(&self, user: &str, path: &str) -> Option<Vec<Hit>> {
        let folder = hit::split(path).0;
        self.0.take_folder_contents(user, folder).map(|dirs| Hit::from_folder(user, folder, &dirs))
    }

    /// Asks a user for a file. It is written into `dir` under the name the user gave
    /// it, replacing a file of that name, so `dir` should be empty.
    pub fn download(&self, user: &str, path: &str, size: u64, dir: &Path) -> Result<Receiver<Status>> {
        if safe_name(path).is_none() {
            bail!("this file has a name that cannot be saved here");
        }
        // A failed attempt stays in the library's list and would be found first.
        let _ = self.0.remove_download(user, path);
        let dir = dir.to_str().ok_or_else(|| anyhow!("{} is not a usable folder", dir.display()))?;
        let (_, status) = self.0.download(path.into(), user.into(), size, dir.into()).map_err(|e| anyhow!("{e}"))?;
        Ok(status)
    }

    /// Stops a download and deletes what has arrived of it.
    pub fn cancel(&self, user: &str, path: &str) {
        let _ = self.0.cancel_download(user, path);
        let _ = self.0.remove_download(user, path);
    }

    /// Our place in the other user's queue, if they told us.
    pub fn places(&self) -> Vec<(String, String, u32)> {
        let all = self.0.get_all_downloads().into_iter();
        all.filter_map(|d| d.queue_position.map(|p| (d.username, d.filename, p))).collect()
    }

    /// Replaces the shared folders. Reads them, which can take a while.
    pub fn share(&self, folders: &[PathBuf]) -> Result<()> {
        self.0.set_shared_directories(texts(folders)).map_err(|e| anyhow!("{e}"))
    }

    /// Shared folders and files.
    pub fn shared(&self) -> (u32, u32) {
        self.0.shared_counts()
    }
}

fn texts(folders: &[PathBuf]) -> Vec<String> {
    folders.iter().map(|f| f.to_string_lossy().into_owned()).collect()
}

fn refused(e: SoulseekRs) -> Refused {
    match e {
        SoulseekRs::AuthenticationFailed => Refused::Login("Soulseek refused the login.".into()),
        SoulseekRs::LoginRejected { reason, detail } => Refused::Login(match reason.as_str() {
            "INVALIDPASS" => "Wrong password. If you wanted a new account, this name is already taken.".into(),
            "INVALIDUSERNAME" => format!("Soulseek does not accept this name. {}", detail.unwrap_or_default()).trim_end().into(),
            "INVALIDVERSION" => "Soulseek no longer accepts this version of the app.".into(),
            r => format!("Soulseek refused the login: {r}"),
        }),
        SoulseekRs::Timeout => Refused::Network("The Soulseek server did not answer.".into()),
        SoulseekRs::NotConnected | SoulseekRs::ConnectionClosed => Refused::Network("The Soulseek server cannot be reached.".into()),
        e => Refused::Network(format!("Could not connect to Soulseek: {e}")),
    }
}
