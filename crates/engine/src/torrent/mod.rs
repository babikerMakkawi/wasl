//! Torrents. `librqbit` finds people and moves the pieces; everything that
//! touches the disk is ours, so the promises of the engine hold here too:
//! unfinished data is called `.part`, nothing of yours is ever overwritten,
//! names from a torrent are made safe, and after a restart every piece is
//! compared with its fingerprint again before it counts.

mod contents;
mod files;
mod job;
mod magnet;
#[cfg(test)]
mod tests;
pub(crate) mod webseed;

use crate::error::{Error, Result};
use crate::filename;
use crate::storage::{self, Claim, PartFile};
use crate::web::net;
use crate::web::{Finished, Limiter, Options, Phase, Progress};
use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerOptions,
    ManagedTorrent, ManagedTorrentShared, ManagedTorrentState, Session, SessionOptions,
    TorrentMetadata, TorrentStatsState, torrent_from_bytes,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;
use webseed::{Source, WebFile, Webseed, small_file};

pub use contents::{TorrentFile, belongings, is_note, put_back, usual, wipe};
pub use job::{ShareJob, TorrentJob};
pub(crate) use job::{get, share};
pub use magnet::{Magnet, from_outside, hash_of, is_magnet, magnet};

use contents::*;
use files::*;
use job::*;

/// A bigger `.torrent` is not a torrent.
pub const LARGEST_FILE: u64 = 32 << 20;
const TICK: Duration = Duration::from_millis(250);
/// Files held open at the same time, for torrents with thousands of them.
const MOST_OPEN: usize = 200;
/// The library asks for pieces in blocks of this size.
const BLOCK: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Setup {
    /// Let others connect to us, and ask the router to allow it.
    pub open_port: bool,
    /// Most bytes per second to give to others.
    pub upload: Option<u64>,
    /// Only talk to addresses in the link. For tests.
    pub alone: bool,
}

/// A file of a torrent, read while it arrives.
pub trait ReadSeek: tokio::io::AsyncRead + tokio::io::AsyncSeek + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncSeek + Send + Unpin> ReadSeek for T {}
pub type Stream = Box<dyn ReadSeek>;

#[derive(Clone)]
struct Kept {
    store: Arc<Store>,
    /// Which files the person wants now.
    want: Arc<Mutex<BTreeSet<usize>>>,
    seed: Option<Arc<Webseed>>,
}

/// Everything torrents share: the connection to the network of people, and a
/// folder that remembers torrent files. Nothing is opened before the first one.
pub struct Torrents {
    home: PathBuf,
    setup: Mutex<Setup>,
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    kept: Mutex<HashMap<String, Kept>>,
    busy: Mutex<HashSet<String>>,
}

impl std::fmt::Debug for Torrents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Torrents in {}", self.home.display())
    }
}

/// One task per torrent.
struct Turn<'a>(&'a Torrents, String);
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap().remove(&self.1);
    }
}

impl Torrents {
    pub fn new(home: PathBuf, setup: Setup) -> Self {
        Torrents {
            home,
            setup: Mutex::new(setup),
            session: Default::default(),
            kept: Default::default(),
            busy: Default::default(),
        }
    }

    /// The upload limit works at once, the open port from the next start.
    pub fn set(&self, s: Setup) {
        *self.setup.lock().unwrap() = s;
    }

    /// Remember a torrent file. Gives the magnet link that stands for it.
    /// `source`: where it came from, if others may know that.
    pub fn adopt(&self, bytes: &[u8], source: Option<&str>) -> Result<String> {
        let plan = Plan::read(bytes)?;
        self.remember(&plan.hash, bytes)?;
        let m = Magnet {
            hash: plan.hash,
            name: Some(plan.name),
            trackers: plan.trackers,
            peers: vec![],
            source: source.map(str::to_string),
            servers: vec![],
        };
        Ok(m.link())
    }

    /// Read a file of a running torrent, also where it is not here yet: what
    /// is read is fetched first. None: it does not run.
    pub async fn reader(&self, hash: &str, file: usize) -> Option<Stream> {
        let s = self.session.lock().await.clone()?;
        let h = s.get(TorrentIdOrHash::parse(hash).ok()?)?;
        Some(Box::new(h.stream(file).await.ok()?))
    }

    /// Choose other files of a torrent that is running.
    pub fn choose(&self, hash: &str, only: &[usize]) {
        if let Some(k) = self.kept.lock().unwrap().get(hash)
            && !only.is_empty()
        {
            let most = k.store.files.len();
            *k.want.lock().unwrap() = only.iter().copied().filter(|i| *i < most).collect();
        }
    }

    /// The person removed it: forget everything except the files.
    pub async fn forget(&self, hash: &str) {
        // A task that is just ending still needs it. If it goes on, somebody
        // wants the torrent again; `tidy` would find the leftovers.
        for _ in 0..40 {
            if !self.busy.lock().unwrap().contains(hash) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if self.busy.lock().unwrap().contains(hash) {
            return;
        }
        let session = self.session.lock().await.clone();
        if let Some(s) = session {
            self.drop_from(&s, hash).await;
        }
        self.settle().await;
        self.clean(hash);
    }

    fn clean(&self, hash: &str) {
        let _ = std::fs::remove_file(self.file(hash, "torrent"));
        let _ = std::fs::remove_file(self.file(hash, "place"));
        let _ = std::fs::remove_dir_all(self.file(hash, "rest"));
    }

    /// After a start: forget torrents that are in no list any more.
    pub fn tidy(&self, keep: &HashSet<String>) {
        for e in std::fs::read_dir(&self.home)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            let hash = name.split('.').next().unwrap_or("");
            if hash.len() == 40 && Id20::from_str(hash).is_ok() && !keep.contains(hash) {
                self.clean(hash);
            }
        }
    }

    fn file(&self, hash: &str, what: &str) -> PathBuf {
        self.home.join(format!("{hash}.{what}"))
    }

    /// Where all other unfinished torrents are, also those that rest and have no
    /// file yet.
    fn places_but(&self, hash: &str) -> BTreeSet<String> {
        let all = std::fs::read_dir(&self.home).into_iter().flatten();
        all.flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "place"))
            .filter(|p| p.file_stem().is_some_and(|s| s != hash))
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .map(|t| storage::key(Path::new(&t)))
            .collect()
    }

    fn remember(&self, hash: &str, bytes: &[u8]) -> Result<()> {
        std::fs::create_dir_all(&self.home)?;
        let new = self.file(hash, "torrent.new");
        std::fs::write(&new, bytes)?;
        Ok(std::fs::rename(new, self.file(hash, "torrent"))?)
    }

    fn known(&self, hash: &str) -> Option<(Vec<u8>, Plan)> {
        let bytes = std::fs::read(self.file(hash, "torrent")).ok()?;
        let plan = Plan::read(&bytes).ok().filter(|p| p.hash == hash)?;
        Some((bytes, plan))
    }

    fn turn(&self, hash: &str) -> Result<Turn<'_>> {
        match self.busy.lock().unwrap().insert(hash.into()) {
            true => Ok(Turn(self, hash.into())),
            false => Err(Error::AlreadyRunning),
        }
    }

    async fn session(&self) -> Result<Arc<Session>> {
        let mut s = self.session.lock().await;
        if let Some(s) = &*s {
            return Ok(s.clone());
        }
        crate::web::net::ready();
        std::fs::create_dir_all(&self.home)?;
        let setup = *self.setup.lock().unwrap();
        let opts = SessionOptions {
            dht: (!setup.alone).then(|| DhtSessionConfig {
                persistence: Some(DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(self.home.join("people.json")),
                }),
                ..Default::default()
            }),
            disable_trackers: setup.alone,
            // Nobody on the local network needs to hear what is downloaded.
            disable_local_service_discovery: true,
            listen: setup.open_port.then(|| ListenerOptions {
                enable_upnp_port_forwarding: !setup.alone,
                ..Default::default()
            }),
            client_name_and_version: Some(concat!("Thrust ", env!("CARGO_PKG_VERSION")).into()),
            ..Default::default()
        };
        let new = Session::new_with_opts(self.home.clone(), opts)
            .await
            .map_err(|e| trouble(&e))?;
        *s = Some(new.clone());
        Ok(new)
    }

    /// Nothing runs and nothing is paused: leave the network of people. The next
    /// torrent joins it again.
    async fn settle(&self) {
        // Whoever starts now waits for this lock, and then gets a new one.
        let mut session = self.session.lock().await;
        let quiet = self.busy.lock().unwrap().is_empty() && self.kept.lock().unwrap().is_empty();
        if quiet && let Some(s) = session.take() {
            tokio::spawn(async move { s.stop().await });
        }
    }

    /// Connected to the network of people?
    pub async fn online(&self) -> bool {
        self.session.lock().await.is_some()
    }

    async fn drop_from(&self, s: &Arc<Session>, hash: &str) {
        if let Ok(id) = TorrentIdOrHash::parse(hash) {
            let _ = s.delete(id, false).await;
        }
        let kept = self.kept.lock().unwrap().remove(hash);
        if let Some(k) = kept {
            k.store.close(None);
        }
    }

    /// Speed limits, shared with the downloads from the web.
    fn limits(&self, s: &Session, web: &Limiter) {
        let bps = |b: Option<u64>| {
            b.and_then(|b| NonZeroU32::new(b.clamp(BLOCK, u32::MAX as u64) as u32))
        };
        let (down, up) = (
            bps(web.for_torrents()),
            bps(self.setup.lock().unwrap().upload),
        );
        if s.ratelimits.get_download_bps() != down {
            s.ratelimits.set_download_bps(down);
        }
        if s.ratelimits.get_upload_bps() != up {
            s.ratelimits.set_upload_bps(up);
        }
    }

    /// The torrent file behind a magnet link: remembered, or from the people
    /// who have it.
    async fn plan(&self, s: &Arc<Session>, m: &Magnet) -> Result<(Vec<u8>, Plan)> {
        if let Some(k) = self.known(&m.hash) {
            return Ok(k);
        }
        let source = m.source.as_deref().and_then(|s| url::Url::parse(s).ok());
        loop {
            if let Some(u) = &source
                && let Ok(c) = crate::web::net::Client::new(Duration::from_secs(15))
                && let Ok(b) = small_file(&c, u, LARGEST_FILE).await
                && let Ok(plan) = Plan::read(&b)
                && plan.hash == m.hash
            {
                self.remember(&plan.hash, &b)?;
                return Ok((b, plan));
            }
            let found = self.plan_from_people(s, m);
            // Ask the web server again now and then; people may take forever.
            let found = match source.is_some() {
                true => match tokio::time::timeout(Duration::from_secs(60), found).await {
                    Ok(f) => f?,
                    Err(_) => continue,
                },
                false => found.await?,
            };
            return Ok(found);
        }
    }

    async fn plan_from_people(&self, s: &Arc<Session>, m: &Magnet) -> Result<(Vec<u8>, Plan)> {
        loop {
            let opts = AddTorrentOptions {
                list_only: true,
                initial_peers: Some(m.peers.clone()),
                ..Default::default()
            };
            match s
                .add_torrent(AddTorrent::from_url(m.link()), Some(opts))
                .await
            {
                Ok(AddTorrentResponse::ListOnly(l)) => {
                    let plan = Plan::read(&l.torrent_bytes)?;
                    if plan.hash != m.hash {
                        return Err(Error::BadTorrent("somebody sent a wrong one".into()));
                    }
                    self.remember(&plan.hash, &l.torrent_bytes)?;
                    return Ok((l.torrent_bytes.to_vec(), plan));
                }
                // Nobody there yet. People come and go, so keep asking.
                _ => tokio::time::sleep(Duration::from_secs(5)).await,
            }
        }
    }

    async fn add(
        &self,
        s: &Arc<Session>,
        bytes: Vec<u8>,
        m: &Magnet,
        store: &Arc<Store>,
        want: &BTreeSet<usize>,
        seed: Option<&Webseed>,
    ) -> Result<Arc<ManagedTorrent>> {
        let helpers = seed.iter().flat_map(|s| &s.peers);
        let peers = m.peers.iter().chain(helpers).copied().collect();
        let opts = AddTorrentOptions {
            // First the check of what is here, then the decision to go on.
            paused: true,
            overwrite: true,
            only_files: Some(want.iter().copied().collect()),
            output_folder: Some(store.root.to_string_lossy().into_owned()),
            initial_peers: Some(peers),
            trackers: Some(m.trackers.clone()),
            storage_factory: Some(Maker(store.clone()).boxed()),
            ..Default::default()
        };
        let r = s
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await;
        match r.map_err(|e| trouble(&e))? {
            AddTorrentResponse::Added(_, h) => Ok(h),
            _ => Err(Error::AlreadyRunning),
        }
    }
}

/// The reason behind an error of the library, if it is one people can act on.
fn trouble(e: &anyhow::Error) -> Error {
    match e.chain().find_map(|c| c.downcast_ref::<std::io::Error>()) {
        Some(io) => std::io::Error::new(io.kind(), io.to_string()).into(),
        None => Error::BadTorrent(format!("{e:#}")),
    }
}
