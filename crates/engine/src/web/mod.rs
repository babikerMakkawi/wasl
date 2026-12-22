//! The engine: connections, retries, resume, mirrors, final check.

mod connections;
mod engine;
pub mod journal;
mod limiter;
pub mod net;
pub mod pieces;
mod simple;
pub mod sources;
mod start;
mod trouble;
pub mod tuner;

use crate::error::{Error, Result};
use crate::filename;
use crate::film::stream;
use crate::storage::{self, PartFile};
use crate::torrent::{self, ShareJob, TorrentFile, TorrentJob, Torrents};
use bytes::{Bytes, BytesMut};
use journal::{Entry, Header, Journal};
use net::{Client, Meta, Opened, Session, Trouble};
use pieces::{Job as Work, Pieces, RunId};
use serde::Serialize;
use sources::{Permit, Source, pick};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::{JoinHandle, JoinSet, spawn_blocking};
use tokio_util::sync::CancellationToken;
use tuner::Tuner;
use url::Url;

pub use limiter::Limiter;
pub(crate) use start::{fresh, knock};
pub use start::{target_of, unfinished};

use engine::*;
use simple::*;
use start::*;

const BLOCK: usize = 1024 * 1024;
const SAMPLE: u64 = 32 * 1024;
const START_CONNECTIONS: usize = 8;
/// A resume starts this much early, to compare with what is already here.
const OVERLAP: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub enum Job {
    /// Download a link (continues by itself if it was started before).
    Get(String),
    /// Continue a file, optionally with a fresh link.
    Resume {
        file: PathBuf,
        new_link: Option<String>,
    },
    /// Get a torrent. Needs `Options::torrents`.
    Torrent(TorrentJob),
    /// Give a finished torrent to others.
    Share(ShareJob),
}

/// Folders the person chose for some kinds of files.
#[derive(Clone, Debug, Default)]
pub struct Homes {
    /// Names the kind of a file.
    pub kind: Option<fn(&str) -> Option<String>>,
    pub at: std::collections::HashMap<String, PathBuf>,
}

impl Homes {
    fn of(&self, name: &str) -> Option<&PathBuf> {
        self.at.get(&self.kind?(name)?)
    }
}

impl Options {
    /// Where a file of this name goes. The folder may not exist yet.
    pub(crate) fn place(&self, name: &str) -> PathBuf {
        if let Some(home) = self.homes.of(name) {
            return home.clone();
        }
        // One plain folder name, whatever the function says.
        let sub = self.folder_for.and_then(|f| f(name));
        match sub.and_then(|s| filename::sanitize(&s)) {
            Some(s) => self.dir.join(s),
            None => self.dir.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub dir: PathBuf,
    /// Chooses a folder inside `dir` once the file's real name is known.
    pub folder_for: Option<fn(&str) -> Option<String>>,
    /// Kinds of files with a folder of their own, instead of one inside `dir`.
    pub homes: Homes,
    pub name: Option<String>,
    pub mirrors: Vec<String>,
    pub session: Session,
    pub sha256: Option<String>,
    pub max_connections: usize,
    pub per_server: usize,
    /// Bytes per second, for this download alone.
    pub limit: Option<u64>,
    /// One limit shared by several downloads; used instead of `limit`.
    pub limiter: Option<Arc<Limiter>>,
    /// What all torrents share. None: no torrents.
    pub torrents: Option<Arc<Torrents>>,
    /// A film that has no link of its own. The link is then that of its page.
    pub given: Option<crate::film::parts::Given>,
    /// Streamed films: not higher than this many lines. None: the best.
    pub quality: Option<u32>,
    pub allow_html: bool,
    pub overwrite: bool,
    pub restart: bool,
    pub connect_timeout: Duration,
    pub answer_timeout: Duration,
    pub silence_timeout: Duration,
    pub longest_pause: Duration,
    /// Give up after this long without internet. None: wait forever.
    pub offline_limit: Option<Duration>,
    pub server_tries: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            dir: ".".into(),
            folder_for: None,
            homes: Homes::default(),
            name: None,
            mirrors: vec![],
            session: Session::default(),
            sha256: None,
            max_connections: 16,
            per_server: 8,
            limit: None,
            limiter: None,
            torrents: None,
            given: None,
            quality: None,
            allow_html: false,
            overwrite: false,
            restart: false,
            connect_timeout: Duration::from_secs(15),
            answer_timeout: Duration::from_secs(30),
            silence_timeout: Duration::from_secs(15),
            longest_pause: Duration::from_secs(10),
            offline_limit: None,
            server_tries: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Connecting,
    Downloading,
    /// A torrent looks for people who have it.
    Searching,
    /// A finished torrent is given to others.
    Sharing,
    /// No data from anywhere; it continues by itself when the internet returns.
    WaitingForInternet,
    Checking,
    Done,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct SourceInfo {
    pub host: String,
    pub connections: usize,
    pub bytes: u64,
    pub alive: bool,
}

/// One open connection: the part of the file it works on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    pub id: u64,
    /// None: still knocking at the door.
    pub host: Option<String>,
    /// Bytes of the file: where it began, where it is, where it will end.
    pub from: u64,
    pub at: u64,
    pub to: u64,
    pub speed: f64,
    /// Nothing has come for a while.
    pub stalled: bool,
}

/// Everything a window needs to draw. Published four times a second.
#[derive(Clone, Debug, Serialize, Default)]
pub struct Progress {
    pub phase: Phase,
    pub name: String,
    /// Where the finished file will be.
    pub path: Option<PathBuf>,
    pub size: Option<u64>,
    pub received: u64,
    /// Bytes that were already on disk when this session began.
    pub resumed_from: u64,
    pub speed: f64,
    pub seconds_left: Option<u64>,
    pub connections: usize,
    pub can_resume: bool,
    pub sources: Vec<SourceInfo>,
    /// The live piece map: 64 cells, each 0 (empty) to 9 (complete).
    pub map: String,
    /// What each open connection is doing.
    #[serde(skip)]
    pub lanes: Vec<Lane>,
    /// It comes in pieces that are joined at the end.
    pub stream: bool,
    /// Streamed films: the sizes there are, and the chosen one in lines.
    #[serde(skip)]
    pub qualities: Arc<Vec<crate::film::hls::Quality>>,
    pub quality: u32,
    /// Torrents: given to others in this session, and how fast.
    pub uploaded: u64,
    pub up_speed: f64,
    /// Torrents: a web server helps too.
    pub web: bool,
    /// Torrents: wanted files that changed on that server. Unless somebody
    /// has the old ones, they will never be complete.
    #[serde(skip)]
    pub lost: Arc<Vec<usize>>,
    /// Torrents: what is inside, and how much of each file is here.
    #[serde(skip)]
    pub files: Arc<Vec<TorrentFile>>,
    #[serde(skip)]
    pub files_done: Arc<Vec<u64>>,
    /// Looks into the unfinished file, for a player. None: not possible.
    #[serde(skip)]
    pub view: Option<Peek>,
    /// Latest plain-words note, for example about a dropped mirror.
    pub note: Option<String>,
}

/// A look into a file that is still being downloaded. It does not keep the
/// download alive; when that is over, there is simply nothing to see.
#[derive(Clone)]
pub struct Peek(std::sync::Weak<Engine>);

impl std::fmt::Debug for Peek {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Peek(..)")
    }
}

impl Peek {
    /// Somebody reads here: fetch this and what follows first.
    pub fn wish(&self, key: u64, at: u64) {
        if let Some(e) = self.0.upgrade() {
            let mut p = e.pieces.lock().unwrap();
            if at < p.size {
                let piece = (at / p.piece) as u32;
                p.read_from(key, piece);
            }
        }
    }

    pub fn unwish(&self, key: u64) {
        if let Some(e) = self.0.upgrade() {
            e.pieces.lock().unwrap().read_over(key);
        }
    }

    /// Finished bytes from this place on. None: not here yet, or it is over.
    pub async fn read(&self, at: u64, most: usize) -> Option<Vec<u8>> {
        let e = self.0.upgrade()?;
        let n = {
            let p = e.pieces.lock().unwrap();
            let (first, mut to) = ((at / p.piece) as u32, at);
            for n in first..p.count() {
                if !p.is_done(n) || to >= at + most as u64 {
                    break;
                }
                to = p.range(n).1;
            }
            (to - at).min(most as u64) as usize
        };
        if n == 0 {
            return None;
        }
        let part = e.part.clone();
        drop(e);
        let r = spawn_blocking(move || {
            let mut buf = vec![0; n];
            part.read_at(&mut buf, at).map(|()| buf)
        });
        r.await.ok()?.ok()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finished {
    pub path: PathBuf,
    pub size: u64,
    /// Bytes fetched in this session.
    pub fetched: u64,
    /// True when the file matched a published or given SHA-256.
    pub verified: bool,
}

pub struct Handle {
    pub progress: watch::Receiver<Progress>,
    stop: CancellationToken,
    task: JoinHandle<Result<Finished>>,
}

impl Handle {
    /// Stop safely. Finished pieces are kept.
    pub fn pause(&self) {
        self.stop.cancel();
    }
    pub fn stopper(&self) -> CancellationToken {
        self.stop.clone()
    }
    pub async fn wait(self) -> Result<Finished> {
        match self.task.await {
            Ok(r) => r,
            Err(e) => Err(Error::Disk(format!("internal problem: {e}"))),
        }
    }
}

/// Start in the background. Must be called inside a Tokio runtime.
pub fn download(job: Job, opts: Options) -> Handle {
    let (tx, rx) = watch::channel(Progress::default());
    let stop = CancellationToken::new();
    let s = stop.clone();
    let task = tokio::spawn(async move { begin(job, opts, tx, s).await });
    Handle {
        progress: rx,
        stop,
        task,
    }
}

pub(crate) fn parse_link(s: &str) -> Result<Url> {
    let s = s.trim();
    let u = Url::parse(s).map_err(|_| Error::InvalidUrl(s.chars().take(80).collect()))?;
    match u.scheme() {
        "http" | "https" if u.host_str().is_some() => Ok(u),
        other => Err(Error::InvalidUrl(format!(
            "\"{other}\" links are not supported"
        ))),
    }
}
