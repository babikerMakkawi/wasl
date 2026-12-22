//! Torrents. `librqbit` finds people and moves the pieces; everything that
//! touches the disk is ours, so the promises of the engine hold here too:
//! unfinished data is called `.part`, nothing of yours is ever overwritten,
//! names from a torrent are made safe, and after a restart every piece is
//! compared with its fingerprint again before it counts.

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

/// A bigger `.torrent` is not a torrent.
pub const LARGEST_FILE: u64 = 32 << 20;
const TICK: Duration = Duration::from_millis(250);
/// Files held open at the same time, for torrents with thousands of them.
const MOST_OPEN: usize = 200;
/// The library asks for pieces in blocks of this size.
const BLOCK: u64 = 16 * 1024;

// ------------------------------------------------------------------- links

/// What a magnet link says.
#[derive(Clone, Debug, PartialEq)]
pub struct Magnet {
    /// 40 characters, lower case. The same torrent always has the same.
    pub hash: String,
    pub name: Option<String>,
    trackers: Vec<String>,
    peers: Vec<SocketAddr>,
    /// Where the torrent file lies, and servers with the files themselves.
    source: Option<String>,
    servers: Vec<String>,
}

impl Magnet {
    pub fn parse(link: &str) -> Result<Self> {
        let bad = |s: &str| Error::BadTorrent(s.into());
        let u = url::Url::parse(link.trim()).map_err(|_| bad("the magnet link is damaged"))?;
        if u.scheme() != "magnet" {
            return Err(bad("this is not a magnet link"));
        }
        let mut m = Magnet {
            hash: String::new(),
            name: None,
            trackers: vec![],
            peers: vec![],
            source: None,
            servers: vec![],
        };
        let mut newer = false;
        for (k, v) in u.query_pairs() {
            match k.split('.').next().unwrap_or("") {
                "xt" => match v.strip_prefix("urn:btih:").map(Id20::from_str) {
                    Some(Ok(id)) => m.hash = id.as_string(),
                    Some(Err(_)) => return Err(bad("the magnet link is damaged")),
                    None => newer |= v.starts_with("urn:btmh:"),
                },
                "dn" if !v.trim().is_empty() => m.name = Some(v.trim().to_string()),
                "xs" | "as" if v.starts_with("http") => m.source = Some(v.into_owned()),
                "ws" => m.servers.push(v.into_owned()),
                "tr" => m.trackers.push(v.into_owned()),
                "x" if k == "x.pe" => m.peers.extend(v.parse::<SocketAddr>()),
                _ => {}
            }
        }
        match m.hash.is_empty() {
            false => Ok(m),
            true if newer => Err(bad("it only has the newer v2 format")),
            true => Err(bad("the magnet link has no fingerprint")),
        }
    }

    /// The torrent file lies on a computer of this network.
    fn is_from_near(&self) -> bool {
        let u = self.source.as_deref().and_then(|s| url::Url::parse(s).ok());
        u.is_some_and(|u| !net::is_public(&u))
    }

    /// What Windows may write down about the files: the site, never the magnet link,
    /// as trackers of closed groups have a person's key in their address.
    fn origin(&self) -> String {
        let u = self.source.as_deref().and_then(|s| url::Url::parse(s).ok());
        u.map_or("about:internet".into(), |u| net::origin(&u))
    }

    fn link(&self) -> String {
        use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode as enc};
        let mut s = format!("magnet:?xt=urn:btih:{}", self.hash);
        if let Some(n) = &self.name {
            s += &format!("&dn={}", enc(n, NON_ALPHANUMERIC));
        }
        for t in &self.trackers {
            s += &format!("&tr={}", enc(t, NON_ALPHANUMERIC));
        }
        if let Some(x) = &self.source {
            s += &format!("&xs={}", enc(x, NON_ALPHANUMERIC));
        }
        s
    }
}

/// A magnet link as a page or a person gives it, without addresses in this network:
/// whoever wrote it must not make us ask a router for something. `adopt` keeps them, as
/// there the person has given the address of the torrent file.
pub fn from_outside(link: &str) -> String {
    let Some((head, query)) = link.split_once('?').filter(|_| is_magnet(link)) else {
        return link.to_string();
    };
    let near = |pair: &str| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_encoding::percent_decode_str(v).decode_utf8_lossy();
        // A key may have a number: "xs.1".
        let k = k.split('.').next().unwrap_or("").to_ascii_lowercase();
        matches!(k.as_str(), "xs" | "as" | "ws")
            && !url::Url::parse(&v).is_ok_and(|u| net::is_public(&u))
    };
    let rest: Vec<&str> = query.split('&').filter(|p| !near(p)).collect();
    format!("{head}?{}", rest.join("&"))
}

/// A magnet link from its parts. `source`: the address of the torrent file, or
/// nothing. None: that is no fingerprint.
pub fn magnet(hash: &str, name: &str, source: &str) -> Option<String> {
    let id = Id20::from_str(hash.trim()).ok()?;
    let m = Magnet {
        hash: id.as_string(),
        name: Some(name.to_string()).filter(|n| !n.is_empty()),
        trackers: vec![],
        peers: vec![],
        source: Some(source.to_string()).filter(|s| !s.is_empty()),
        servers: vec![],
    };
    Some(m.link())
}

/// The fingerprint in a magnet link. None: something else.
pub fn hash_of(link: &str) -> Option<String> {
    is_magnet(link)
        .then(|| Magnet::parse(link).ok())?
        .map(|m| m.hash)
}

pub fn is_magnet(link: &str) -> bool {
    link.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
}

// ------------------------------------------------------- inside a torrent

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TorrentFile {
    /// Below the torrent's own folder, always with `/`, and safe to create.
    pub path: String,
    pub size: u64,
    /// Filler between files; never saved and not worth showing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pad: bool,
}

/// The notes the Internet Archive adds to every torrent. They change later, so
/// they often cannot be completed any more, and nobody misses them.
pub fn is_note(files: &[TorrentFile], i: usize) -> bool {
    let is = |f: &TorrentFile, ends: &[&str]| {
        !f.path.contains('/') && ends.iter().any(|e| f.path.ends_with(e))
    };
    const NOTES: [&str; 6] = [
        "_meta.xml",
        "_files.xml",
        "_meta.sqlite",
        "_reviews.xml",
        "_archive.torrent",
        "__ia_thumb.jpg",
    ];
    files.get(i).is_some_and(|f| is(f, &NOTES)) && files.iter().any(|f| is(f, &NOTES[..1]))
}

/// What is fetched if nobody chooses: everything except fillers and notes.
pub fn usual(files: &[TorrentFile]) -> Vec<usize> {
    let real = || (0..files.len()).filter(|i| !files[*i].pad);
    let some: Vec<_> = real().filter(|i| !is_note(files, *i)).collect();
    if some.is_empty() {
        real().collect()
    } else {
        some
    }
}

/// A torrent file that was read and checked.
#[derive(Clone, Debug)]
struct Plan {
    hash: String,
    name: String,
    /// Just one file, without a folder around it.
    single: bool,
    files: Arc<Vec<TorrentFile>>,
    piece: u64,
    trackers: Vec<String>,
    /// For fetching pieces from web servers.
    web: Arc<Source>,
}

impl Plan {
    fn read(bytes: &[u8]) -> Result<Self> {
        let bad = |e: String| Error::BadTorrent(e);
        let t = torrent_from_bytes(bytes).map_err(|_| bad("the file is damaged".into()))?;
        let single = t.info.data.files.is_none();
        let trackers = t
            .iter_announce()
            .filter_map(|b| std::str::from_utf8(b.as_ref()).ok())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let id = t.info_hash.0;
        let hash = t.info_hash.as_string();
        let sums = t.info.data.pieces.as_ref().to_vec();
        let info = t.info.data.validate().map_err(|e| bad(e.to_string()))?;
        let name = info
            .name()
            .and_then(|n| filename::sanitize(&n))
            .unwrap_or_else(|| hash.clone());
        let mut seen = HashSet::new();
        let (mut files, mut web) = (vec![], vec![]);
        for f in info.iter_file_details() {
            let pad = f.attrs().padding;
            web.push(WebFile {
                path: f.filename.to_vec(),
                size: f.len,
                pad,
            });
            let mut path: Vec<String> = f
                .filename
                .iter_components()
                .map(|c| filename::sanitize(&c).unwrap_or_else(|| "_".into()))
                .collect();
            // Two names can become the same, also because Windows does not
            // tell A from a.
            let last = path.pop().unwrap_or_else(|| "_".into());
            let (stem, ext) = filename::split_ext(&last);
            let dir: String = path.iter().map(|p| format!("{p}/")).collect();
            let mut full = format!("{dir}{last}");
            let mut n = 0;
            while !pad && !seen.insert(full.to_lowercase()) {
                n += 1;
                full = format!("{dir}{stem} ({n}){ext}");
            }
            files.push(TorrentFile {
                path: full,
                size: f.len,
                pad,
            });
        }
        let piece = info.info().piece_length as u64;
        let web = Source {
            hash: id,
            name: info.name().map(|n| n.into_owned()).unwrap_or_default(),
            single,
            files: web,
            piece,
            sums,
            servers: url_list(bytes),
        };
        Ok(Plan {
            hash,
            name,
            single,
            files: Arc::new(files),
            piece,
            trackers,
            web: Arc::new(web),
        })
    }

    /// The chosen files; nothing chosen means the usual ones.
    fn chosen(&self, only: &Option<Vec<usize>>) -> BTreeSet<usize> {
        let some: BTreeSet<usize> = only
            .iter()
            .flatten()
            .copied()
            .filter(|i| *i < self.files.len())
            .collect();
        if some.is_empty() {
            return usual(&self.files).into_iter().collect();
        }
        some
    }

    /// The name that says best what is inside.
    fn biggest(&self) -> &str {
        let f = self.files.iter().filter(|f| !f.pad).max_by_key(|f| f.size);
        f.map_or(&self.name, |f| f.path.rsplit('/').next().unwrap_or(""))
    }
}

/// The web servers in a torrent file. `librqbit` does not read that part.
fn url_list(b: &[u8]) -> Vec<String> {
    /// Where the value that begins at `i` ends.
    fn end(b: &[u8], i: usize, deep: usize) -> Option<usize> {
        match *b.get(i)? {
            b'i' => Some(i + b[i..].iter().position(|c| *c == b'e')? + 1),
            b'l' | b'd' if deep < 64 => {
                let mut i = i + 1;
                while *b.get(i)? != b'e' {
                    i = end(b, i, deep + 1)?;
                }
                Some(i + 1)
            }
            _ => Some(text(b, i)?.1),
        }
    }
    fn text(b: &[u8], i: usize) -> Option<(&[u8], usize)> {
        let colon = i + b.get(i..)?.iter().take(12).position(|c| *c == b':')?;
        let n: usize = std::str::from_utf8(&b[i..colon]).ok()?.parse().ok()?;
        let to = (colon + 1).checked_add(n)?;
        Some((b.get(colon + 1..to)?, to))
    }
    fn find(b: &[u8]) -> Option<Vec<&[u8]>> {
        let mut i = (*b.first()? == b'd').then_some(1)?;
        while *b.get(i)? != b'e' {
            let (key, at) = text(b, i)?;
            i = end(b, at, 0)?;
            if key == b"url-list" {
                if b[at] != b'l' {
                    return Some(vec![text(b, at)?.0]);
                }
                let (mut all, mut at) = (vec![], at + 1);
                while *b.get(at)? != b'e' {
                    let (one, next) = text(b, at)?;
                    all.push(one);
                    at = next;
                }
                return Some(all);
            }
        }
        None
    }
    let all = find(b).unwrap_or_default().into_iter();
    let all = all.filter_map(|u| std::str::from_utf8(u).ok());
    let web = all.filter(|u| u.starts_with("http://") || u.starts_with("https://"));
    web.take(8).map(str::to_string).collect()
}

/// Delete what a torrent has saved in `part`, its file or folder. Only files
/// of the torrent; then the folders that are empty.
pub fn wipe(part: &Path, files: &[TorrentFile]) {
    if part.is_file() {
        let _ = std::fs::remove_file(part);
        return;
    }
    let mut dirs = BTreeSet::new();
    for f in files {
        let Some(rel) = below(&f.path) else { continue };
        let _ = std::fs::remove_file(part.join(&rel));
        let mut up = rel.parent();
        while let Some(d) = up.filter(|d| !d.as_os_str().is_empty()) {
            dirs.insert(d.to_path_buf());
            up = d.parent();
        }
    }
    // A folder sorts before what is in it, so go backwards.
    for d in dirs.iter().rev() {
        let _ = std::fs::remove_dir(part.join(d)); // fails if not empty
    }
    let _ = std::fs::remove_dir(part);
}

/// What has to go when a finished torrent is deleted: its file or folder, or single
/// files if somebody put others into that folder.
pub fn belongings(at: &Path, files: &[TorrentFile]) -> Vec<PathBuf> {
    fn walk(dir: &Path, all: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path(), all),
                _ => all.push(e.path()),
            }
        }
    }
    if !at.is_dir() {
        return vec![at.into()];
    }
    let ours: BTreeSet<_> = files.iter().filter_map(|f| below(&f.path)).collect();
    let ours: BTreeSet<_> = ours.iter().map(|f| at.join(f)).collect();
    let mut here = vec![];
    walk(at, &mut here);
    if here.iter().all(|f| ours.contains(f)) {
        return vec![at.into()];
    }
    here.retain(|f| ours.contains(f));
    here
}

/// More files were wanted, and then not any more: the files in `had` were
/// finished before, so they get their old place back.
pub fn put_back(target: &Path, files: &[TorrentFile], had: &[usize]) {
    let part = storage::part_path(target);
    let new = files.iter().enumerate().filter(|(i, _)| !had.contains(i));
    wipe(&part, &new.map(|(_, f)| f.clone()).collect::<Vec<_>>());
    if part.is_dir() {
        let mut to = target.to_path_buf();
        if to.exists() {
            to = storage::free_name(target.parent().unwrap_or(target), &name_of(target));
        }
        let _ = std::fs::rename(part, to);
    }
}

fn below(path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(path);
    let safe = p.components().all(|c| matches!(c, Component::Normal(_)));
    (safe && !path.is_empty()).then_some(p)
}

// -------------------------------------------------------- files on the disk

#[derive(Default)]
struct Slot {
    file: Option<Arc<PartFile>>,
    wanted: bool,
}

/// The files of one torrent. They are created when the first byte arrives, so
/// files nobody chose never appear. Pieces can reach into such a file; those
/// bytes wait in `rest`, a folder of Thrust's own.
struct Store {
    root: PathBuf,
    rest: PathBuf,
    single: bool,
    read_only: bool,
    piece: u64,
    files: Arc<Vec<TorrentFile>>,
    slots: Vec<RwLock<Slot>>,
    open: AtomicUsize,
}

impl Store {
    fn new(plan: &Plan, root: PathBuf, rest: PathBuf, read_only: bool) -> Self {
        Store {
            root,
            rest,
            single: plan.single,
            read_only,
            piece: plan.piece,
            files: plan.files.clone(),
            slots: plan.files.iter().map(|_| RwLock::default()).collect(),
            open: AtomicUsize::new(0),
        }
    }

    fn main(&self, i: usize) -> PathBuf {
        match below(&self.files[i].path) {
            Some(rel) if !self.single => self.root.join(rel),
            _ => self.root.clone(),
        }
    }
    fn spare(&self, i: usize) -> PathBuf {
        self.rest.join(i.to_string())
    }

    fn get(&self, i: usize, write: bool) -> std::io::Result<Arc<PartFile>> {
        let slot = self.slots.get(i).ok_or(std::io::ErrorKind::NotFound)?;
        if let Some(f) = &slot.read().unwrap().file {
            return Ok(f.clone());
        }
        if self.open.load(Relaxed) >= MOST_OPEN {
            self.close(Some(i));
        }
        let mut slot = slot.write().unwrap();
        if let Some(f) = &slot.file {
            return Ok(f.clone());
        }
        let main = self.main(i);
        let path = if slot.wanted || main.exists() {
            main
        } else {
            self.spare(i)
        };
        let size = self.files[i].size;
        let f = if self.read_only {
            PartFile::look(&path)?
        } else if path.exists() {
            PartFile::light(&path, size)?
        } else if write {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            PartFile::light(&path, size)?
        } else {
            return Err(std::io::ErrorKind::NotFound.into());
        };
        let f = Arc::new(f);
        slot.file = Some(f.clone());
        self.open.fetch_add(1, Relaxed);
        Ok(f)
    }

    /// Work with a file that nobody moves meanwhile: `choose` waits for us. Bytes
    /// written through an older file would stay behind.
    fn with<T>(
        &self,
        i: usize,
        write: bool,
        work: impl FnOnce(&PartFile) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        loop {
            self.get(i, write)?;
            // Closed again since then: once more.
            if let Some(f) = &self.slots[i].read().unwrap().file {
                return work(f);
            }
        }
    }

    /// Let go of the files; they are opened again when needed.
    fn close(&self, but: Option<usize>) {
        for (i, s) in self.slots.iter().enumerate() {
            if Some(i) != but
                && let Some(_) = s.write().unwrap().file.take()
            {
                self.open.fetch_sub(1, Relaxed);
            }
        }
    }

    /// Choose other files. Bytes that were kept aside move to their place.
    fn choose(&self, want: &BTreeSet<usize>) -> std::io::Result<()> {
        for (i, s) in self.slots.iter().enumerate() {
            let mut s = s.write().unwrap();
            let (now, before) = (want.contains(&i), s.wanted);
            s.wanted = now;
            let spare = self.spare(i);
            if !now || before || self.read_only || self.files[i].pad || !spare.exists() {
                continue;
            }
            if s.file.take().is_some() {
                self.open.fetch_sub(1, Relaxed);
            }
            let (main, size) = (self.main(i), self.files[i].size);
            if let Some(dir) = main.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let from = PartFile::light(&spare, size)?;
            let to = PartFile::light(&main, size)?;
            // Only the pieces at both ends can have been written.
            let head = 0..self.piece.min(size);
            let tail = size.saturating_sub(self.piece).max(head.end)..size;
            for r in [head, tail] {
                let mut buf = vec![0; (r.end - r.start) as usize];
                from.read_at(&mut buf, r.start)?;
                to.write_at(&buf, r.start)?;
            }
            drop(from);
            let _ = std::fs::remove_file(spare);
        }
        Ok(())
    }

    /// All chosen files safely on the disk, and nothing else.
    fn finish(&self) -> std::io::Result<()> {
        for (i, f) in self.files.iter().enumerate().filter(|(_, f)| !f.pad) {
            if self.slots[i].read().unwrap().wanted {
                // Empty files have no piece that would have created them.
                let part = self.get(i, true)?;
                if part.size().map_err(std::io::Error::other)? != f.size {
                    return Err(std::io::Error::other("a file has the wrong length"));
                }
                part.finish()?;
                drop(part);
                if self.slots[i].write().unwrap().file.take().is_some() {
                    self.open.fetch_sub(1, Relaxed);
                }
            }
        }
        self.close(None);
        for (i, s) in self.slots.iter().enumerate() {
            if !self.single && !self.files[i].pad && !s.read().unwrap().wanted {
                let _ = std::fs::remove_file(self.main(i)); // was started, then unticked
            }
        }
        Ok(())
    }
}

/// What the library holds. After a pause it gets a new hand, and late writes
/// through the old one go nowhere.
struct Hand {
    store: Arc<Store>,
    off: AtomicBool,
}

impl Hand {
    fn on(&self) -> anyhow::Result<&Store> {
        anyhow::ensure!(!self.off.load(Relaxed), "this torrent was paused");
        Ok(&self.store)
    }
}

impl TorrentStorage for Hand {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }
    fn pread_exact(&self, i: usize, at: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        Ok(self.on()?.with(i, false, |f| f.read_at(buf, at))?)
    }
    fn pwrite_all(&self, i: usize, at: u64, buf: &[u8]) -> anyhow::Result<()> {
        let s = self.on()?;
        anyhow::ensure!(!s.read_only, "shared files are never changed");
        Ok(s.with(i, true, |f| f.write_at(buf, at))?)
    }
    fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
        Ok(()) // deleting is ours
    }
    fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    fn ensure_file_length(&self, _: usize, _: u64) -> anyhow::Result<()> {
        Ok(()) // every file gets its length when it is created
    }
    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        self.on()?;
        self.off.store(true, Relaxed);
        Ok(Box::new(Hand {
            store: self.store.clone(),
            off: AtomicBool::new(false),
        }))
    }
}

#[derive(Clone)]
struct Maker(Arc<Store>);

impl StorageFactory for Maker {
    type Storage = Hand;
    fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Hand> {
        Ok(Hand {
            store: self.0.clone(),
            off: AtomicBool::new(false),
        })
    }
    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

// ------------------------------------------------------------ all torrents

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

// -------------------------------------------------------------- one torrent

#[derive(Clone, Debug, Default)]
pub struct TorrentJob {
    /// The magnet link. A torrent file becomes one with `Torrents::adopt`.
    pub link: String,
    /// Where it was being saved before. None: choose a free name.
    pub target: Option<PathBuf>,
    /// The chosen files, by number. None: all.
    pub only: Option<Vec<usize>>,
    /// It was finished, and now more files are wanted.
    pub more: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ShareJob {
    pub link: String,
    /// The finished file or folder. It is only ever read.
    pub path: PathBuf,
    pub only: Option<Vec<usize>>,
    /// Stop after giving this much. None: go on until told to stop.
    pub until: Option<u64>,
}

pub(crate) async fn get(
    job: TorrentJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts.torrents.clone();
    let r = get_now(job, opts, tx, stop).await;
    if let Some(all) = all {
        all.settle().await;
    }
    r
}

async fn get_now(
    job: TorrentJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts
        .torrents
        .clone()
        .ok_or_else(|| Error::BadTorrent("torrents are switched off".into()))?;
    let m = Magnet::parse(&job.link)?;
    let _turn = all.turn(&m.hash)?;
    tx.send_modify(|p| {
        p.phase = Phase::Searching;
        p.name = m.name.clone().unwrap_or_else(|| m.hash.clone());
        p.can_resume = true;
    });
    let begin = async {
        let s = all.session().await?;
        let (bytes, plan) = all.plan(&s, &m).await?;
        Ok::<_, Error>((s, bytes, plan))
    };
    let (s, bytes, plan) = tokio::select! {
        biased;
        _ = stop.cancelled() => return Err(Error::Cancelled),
        r = begin => r?,
    };

    // The name is ours until the end, also while there is no file yet.
    let (target, _claim) = place(&all, &job, &opts, &plan)?;
    let part = storage::part_path(&target);
    if job.more && !part.exists() && target.exists() {
        std::fs::rename(&target, &part)?;
    }
    let want = plan.chosen(&job.only);
    let old = all.kept.lock().unwrap().get(&plan.hash).cloned();
    let id = TorrentIdOrHash::parse(&plan.hash).map_err(|e| trouble(&e))?;
    // Paused a moment ago: no need to read everything again.
    let again = s.get(id).zip(old).filter(|(h, k)| {
        let rests = h.with_state(|s| matches!(s, ManagedTorrentState::Paused(_)));
        rests && k.store.root == part && part.exists()
    });
    let (handle, kept) = match again {
        Some((h, k)) => {
            *k.want.lock().unwrap() = want;
            (h, k)
        }
        None => {
            all.drop_from(&s, &plan.hash).await;
            let rest = all.file(&plan.hash, "rest");
            let store = Arc::new(Store::new(&plan, part.clone(), rest, false));
            store.choose(&want)?;
            let mut web = plan.web.clone();
            let servers = &mut Arc::make_mut(&mut web).servers;
            servers.extend(m.servers.clone());
            if !m.is_from_near() {
                // A torrent from the web must not make us ask a router for something.
                servers.retain(|s| url::Url::parse(s).is_ok_and(|u| net::is_public(&u)));
            }
            let seed = Webseed::start(web).await.map(Arc::new);
            let h = all.add(&s, bytes, &m, &store, &want, seed.as_deref());
            let h = h.await?;
            let k = Kept {
                store,
                want: Arc::new(Mutex::new(want)),
                seed,
            };
            all.kept
                .lock()
                .unwrap()
                .insert(plan.hash.clone(), k.clone());
            (h, k)
        }
    };

    let web = Limiter::of(&opts);
    tx.send_modify(|p| {
        p.name = name_of(&target);
        p.path = Some(target.clone());
        p.files = plan.files.clone();
        p.phase = Phase::Checking;
    });
    let r = watch_over(&all, &s, &handle, &kept, &plan, &web, &tx, &stop).await;
    let fetched = match r {
        Ok(n) => n,
        Err(e) => {
            let rests = e == Error::Cancelled && s.pause(&handle).await.is_ok() && {
                handle.with_state(|s| matches!(s, ManagedTorrentState::Paused(_)))
            };
            if rests {
                let store = kept.store.clone();
                let _ = spawn_blocking(move || store.close(None)).await;
            } else {
                all.drop_from(&s, &plan.hash).await;
            }
            return Err(e);
        }
    };

    // Complete, and every piece fits its fingerprint. Now the real name.
    tx.send_modify(|p| p.phase = Phase::Checking);
    all.drop_from(&s, &plan.hash).await;
    let (store, single) = (kept.store.clone(), plan.single);
    let origin = m.origin();
    let (path, size) = spawn_blocking(move || {
        store.finish()?;
        // The mark moves along, so no finished file is ever without it.
        let mut size = 0;
        for (i, f) in store.files.iter().enumerate().filter(|(_, f)| !f.pad) {
            if store.slots[i].read().unwrap().wanted {
                size += f.size;
                storage::mark_from_internet(&store.main(i), &origin);
            }
        }
        let path = if single {
            storage::publish(&part, &target, false)?
        } else {
            storage::publish_folder(&part, &target)?
        };
        Ok::<_, Error>((path, size))
    })
    .await
    .map_err(|e| Error::Disk(e.to_string()))??;
    let _ = std::fs::remove_file(all.file(&plan.hash, "place"));
    tx.send_modify(|p| p.phase = Phase::Done);
    Ok(Finished {
        path,
        size,
        fetched,
        verified: true,
    })
}

fn name_of(p: &Path) -> String {
    let n = p.file_name().unwrap_or_default();
    n.to_string_lossy().into_owned()
}

/// Where it goes: where it was before, or a name nobody uses. Two torrents can have
/// the same name; in one folder each would overwrite what the other has checked.
fn place(
    all: &Torrents,
    job: &TorrentJob,
    opts: &Options,
    plan: &Plan,
) -> Result<(PathBuf, Claim)> {
    let note = all.file(&plan.hash, "place");
    let others = all.places_but(&plan.hash);
    let noted = std::fs::read_to_string(&note).ok().map(PathBuf::from);
    let before = job.target.clone().or_else(|| noted.clone());
    let (target, claim) = 'found: {
        if let Some(t) = before {
            // Ours is what our own note names. With a journal beside it, it belongs to a
            // download from the web.
            let ours = job.more || noted.is_some_and(|n| storage::key(&n) == storage::key(&t));
            let begun = storage::part_path(&t).exists() && !storage::journal_path(&t).exists();
            let begun = begun && ours;
            if (begun || (job.more && t.exists()))
                && !others.contains(&storage::key(&t))
                && let Some(claim) = storage::claim_again(&t)
            {
                break 'found (t, claim);
            }
        }
        let (dir, name) = match &job.target {
            Some(t) => (t.parent().unwrap_or(Path::new(".")).into(), name_of(t)),
            None => (opts.place(plan.biggest()), plan.name.clone()),
        };
        let dir = std::path::absolute(dir)?;
        std::fs::create_dir_all(&dir)?;
        storage::claim_beside(&dir, &name, &others)
    };
    std::fs::write(note, target.to_string_lossy().as_bytes())?;
    Ok((target, claim))
}

/// Until every chosen piece is here. Gives the number of bytes fetched.
#[allow(clippy::too_many_arguments)]
async fn watch_over(
    all: &Torrents,
    s: &Arc<Session>,
    handle: &Arc<ManagedTorrent>,
    kept: &Kept,
    plan: &Plan,
    web: &Limiter,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> Result<u64> {
    let api = Api::new(s.clone(), None);
    let (mut started, mut fetched, mut ticks) = (false, 0, 0u32);
    let mut applied: Option<BTreeSet<usize>> = None;
    loop {
        let stats = handle.stats();
        let checking = matches!(stats.state, TorrentStatsState::Initializing { .. });
        if matches!(stats.state, TorrentStatsState::Error) {
            return Err(handle.with_state(|s| match s {
                ManagedTorrentState::Error(e) => trouble(e),
                _ => Error::BadTorrent(stats.error.unwrap_or_default()),
            }));
        }
        if !checking {
            let want = kept.want.lock().unwrap().clone();
            if applied.as_ref() != Some(&want) {
                let (store, w) = (kept.store.clone(), want.clone());
                spawn_blocking(move || store.choose(&w))
                    .await
                    .map_err(|e| Error::Disk(e.to_string()))??;
                let set = want.iter().copied().collect();
                s.update_only_files(handle, &set)
                    .await
                    .map_err(|e| trouble(&e))?;
                applied = Some(want);
                let now = handle.stats();
                let dir = kept.store.root.parent().unwrap_or(Path::new("."));
                storage::check_space(dir, now.total_bytes.saturating_sub(now.progress_bytes))?;
                continue;
            }
            if stats.finished {
                return Ok(fetched);
            }
            if !started {
                started = true;
                all.limits(s, web);
                s.unpause(handle).await.map_err(|e| trouble(&e))?;
                continue;
            }
        }
        all.limits(s, web);
        let map = (!checking && ticks.is_multiple_of(4))
            .then(|| api.api_dump_haves(handle.info_hash().into()).ok())
            .flatten()
            .map(|(have, n)| map_of(n as usize, |i| have[i]));
        let mut p = tx.borrow().clone();
        let want: u64 = match &applied {
            Some(w) => w.iter().map(|i| plan.files[*i].size).sum(),
            None => stats.total_bytes,
        };
        // The library counts whole pieces, with fillers and bits of other files.
        let share = stats.progress_bytes as f64 / stats.total_bytes.max(1) as f64;
        p.size = Some(want);
        p.received = ((want as f64 * share) as u64).min(want);
        if ticks == 0 && !checking {
            p.resumed_from = p.received;
        }
        if let (Some(s), Some(w)) = (&kept.seed, &applied) {
            let lost = s.lost().into_iter().filter(|i| {
                let here = stats.file_progress.get(*i).copied().unwrap_or(0);
                w.contains(i) && here < plan.files[*i].size
            });
            let lost: Vec<_> = lost.collect();
            if *p.lost != lost {
                p.lost = Arc::new(lost);
            }
        }
        p.files_done = Arc::new(stats.file_progress);
        p.map = map.unwrap_or(p.map);
        p.phase = Phase::Checking;
        (p.speed, p.up_speed, p.connections) = (0.0, 0.0, 0);
        if let Some(l) = &stats.live {
            let people = &l.snapshot.peer_stats;
            web.charge(l.snapshot.fetched_bytes.saturating_sub(fetched));
            fetched = l.snapshot.fetched_bytes;
            let helpers = kept.seed.as_ref().map_or(0, |s| s.busy());
            p.web = helpers > 0;
            p.connections = (people.live as usize).saturating_sub(helpers);
            p.phase = match people.live {
                0 => Phase::Searching,
                _ => Phase::Downloading,
            };
            p.speed = l.download_speed.mbps * 1048576.0;
            p.up_speed = l.upload_speed.mbps * 1048576.0;
            p.uploaded = stats.uploaded_bytes;
        }
        let left = p.size.unwrap_or(0).saturating_sub(p.received) as f64;
        p.seconds_left = (p.speed > 1.0).then(|| (left / p.speed) as u64);
        tx.send_replace(p);
        if !checking {
            ticks += 1;
        }
        tokio::select! {
            _ = stop.cancelled() => return Err(Error::Cancelled),
            _ = tokio::time::sleep(TICK) => {}
        }
    }
}

/// 64 cells, each 0 (empty) to 9 (complete), like the downloads from the web.
fn map_of(n: usize, have: impl Fn(usize) -> bool) -> String {
    if n == 0 {
        return String::new();
    }
    let cell = |c: usize| {
        let from = c * n / 64;
        let to = ((c + 1) * n / 64).max(from + 1).min(n);
        let got = (from..to).filter(|i| have(*i)).count();
        let d = match got {
            0 => 0,
            g if g == to - from => 9,
            g => (g * 9 / (to - from)).clamp(1, 8),
        };
        char::from(b'0' + d as u8)
    };
    (0..64).map(cell).collect()
}

/// Give a finished torrent to others. The files are only read; if they were
/// changed, nothing is shared.
pub(crate) async fn share(
    job: ShareJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts.torrents.clone();
    let r = share_now(job, opts, tx, stop).await;
    if let Some(all) = all {
        all.settle().await;
    }
    r
}

async fn share_now(
    job: ShareJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts
        .torrents
        .clone()
        .ok_or_else(|| Error::BadTorrent("torrents are switched off".into()))?;
    let m = Magnet::parse(&job.link)?;
    let _turn = all.turn(&m.hash)?;
    let (bytes, plan) = all
        .known(&m.hash)
        .ok_or_else(|| Error::NothingToResume(name_of(&job.path)))?;
    tx.send_modify(|p| {
        p.phase = Phase::Checking;
        p.name = name_of(&job.path);
        p.path = Some(job.path.clone());
    });
    let s = all.session().await?;
    all.drop_from(&s, &plan.hash).await;
    let want = plan.chosen(&job.only);
    let rest = all.file(&plan.hash, "rest");
    let store = Arc::new(Store::new(&plan, job.path.clone(), rest, true));
    store.choose(&want)?;
    let web = Limiter::of(&opts);
    let handle = all.add(&s, bytes, &m, &store, &want, None).await?;
    let mut started = false;
    let r = loop {
        let stats = handle.stats();
        match stats.state {
            TorrentStatsState::Error => break Err(Error::FileChanged),
            TorrentStatsState::Paused if !stats.finished => break Err(Error::FileChanged),
            TorrentStatsState::Paused if !started => {
                started = true;
                if let Err(e) = s.unpause(&handle).await {
                    break Err(trouble(&e));
                }
            }
            _ => {}
        }
        all.limits(&s, &web);
        tx.send_modify(|p| {
            if let Some(l) = &stats.live {
                p.phase = Phase::Sharing;
                p.uploaded = stats.uploaded_bytes;
                p.up_speed = l.upload_speed.mbps * 1048576.0;
                p.connections = l.snapshot.peer_stats.live as usize;
            }
        });
        if job.until.is_some_and(|u| stats.uploaded_bytes >= u) {
            break Ok(());
        }
        tokio::select! {
            _ = stop.cancelled() => break Err(Error::Cancelled),
            _ = tokio::time::sleep(TICK) => {}
        }
    };
    all.drop_from(&s, &plan.hash).await;
    store.close(None);
    r.map(|()| Finished {
        path: job.path,
        size: want.iter().map(|i| plan.files[*i].size).sum(),
        fetched: 0,
        verified: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";

    #[test]
    fn magnets() {
        let m = Magnet::parse(&format!(
            "magnet:?xt=urn:btih:{}&dn=Big+Buck%20Bunny&tr=udp%3A%2F%2Fa.com%3A80&x.pe=1.2.3.4:5&ws=x",
            HASH.to_uppercase()
        ))
        .unwrap();
        assert_eq!(m.hash, HASH);
        assert_eq!(m.name.as_deref(), Some("Big Buck Bunny"));
        assert_eq!(m.trackers, ["udp://a.com:80"]);
        assert_eq!(m.peers, ["1.2.3.4:5".parse().unwrap()]);
        let back = Magnet::parse(&m.link()).unwrap();
        assert_eq!((back.hash, back.name), (m.hash, m.name));
        // The short way of writing the same fingerprint.
        let short = "magnet:?xt=urn:btih:BCW2LJ5GDA5K4HQJ3AY56Z2I2VTASWQQ";
        assert_eq!(hash_of(short).as_deref(), Some(HASH));
        for bad in [
            "magnet:?dn=x",
            "magnet:?xt=urn:btih:123",
            "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e",
            "https://a.com",
        ] {
            assert!(
                matches!(Magnet::parse(bad), Err(Error::BadTorrent(_))),
                "{bad}"
            );
        }
        assert!(is_magnet("MAGNET:?x") && !is_magnet("http://magnet:") && !is_magnet("مغناطيس"));
    }

    /// A torrent by hand, so that it can be a nasty one.
    fn torrent(name: &str, files: &[(&[&str], u64)]) -> Vec<u8> {
        let s = |s: &str| format!("{}:{s}", s.len());
        let list: String = files
            .iter()
            .map(|(path, n)| {
                let p: String = path.iter().map(|c| s(c)).collect();
                format!("d6:lengthi{n}e4:pathl{p}ee")
            })
            .collect();
        let total: u64 = files.iter().map(|f| f.1).sum();
        let pieces = total.div_ceil(16384) as usize * 20;
        format!(
            "d4:infod5:filesl{list}e4:name{}12:piece lengthi16384e6:pieces{pieces}:{}ee",
            s(name),
            "x".repeat(pieces)
        )
        .into_bytes()
    }

    #[test]
    fn web_servers_in_the_file() {
        let t = |s: &str| url_list(format!("d8:announce3:abc4:infod1:ai5ee{s}e").as_bytes());
        assert_eq!(t("8:url-list11:http://a.b/"), ["http://a.b/"]);
        assert_eq!(
            t("8:url-listl11:http://a.b/9:ftp://a.b12:https://a.b/e1:zi3e"),
            ["http://a.b/", "https://a.b/"]
        );
        for bad in [
            "",
            "8:url-list",
            "8:url-listl",
            "8:url-list99999999999:x",
            "8:url-listi5e",
        ] {
            assert!(t(bad).is_empty(), "{bad}");
        }
        assert!(url_list(b"").is_empty() && url_list(&[b'l'; 5000]).is_empty());
        assert!(url_list(format!("d1:a{}", "l".repeat(100_000)).as_bytes()).is_empty());
    }

    #[test]
    fn notes_of_the_archive() {
        let files = |names: &[&str]| -> Vec<TorrentFile> {
            let f = |n: &&str| TorrentFile {
                path: n.to_string(),
                size: 1,
                pad: *n == "pad",
            };
            names.iter().map(f).collect()
        };
        let f = files(&[
            "film.mp4",
            "pad",
            "x_meta.xml",
            "x_files.xml",
            "sub/y_meta.xml",
        ]);
        assert_eq!(usual(&f), [0, 4]);
        // Without the first note it is somebody else's torrent.
        assert_eq!(usual(&files(&["a", "x_files.xml"])), [0, 1]);
        assert_eq!(usual(&files(&["x_meta.xml"])), [0]);
    }

    #[test]
    fn names_are_made_safe() {
        let t = torrent(
            "a:b?",
            &[
                (&["CON", "nul.txt"], 5),
                (&["x<y>.mp4"], 5),
                (&["X_Y_.mp4"], 5),
                (&["file.txt:hidden"], 5),
                (&["c:"], 5),
            ],
        );
        let p = Plan::read(&t).unwrap();
        assert_eq!(p.name, "a_b_");
        let names: Vec<_> = p.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            names,
            [
                "_CON/_nul.txt",
                "x_y_.mp4",
                "X_Y_ (1).mp4",
                "file.txt_hidden",
                "c_"
            ]
        );
        assert!(names.iter().all(|n| below(n).is_some()));
        for bad in ["..", "a/b", "a\\b"] {
            assert!(Plan::read(&torrent("t", &[(&[bad, "x"], 5)])).is_err());
        }
        assert!(Plan::read(b"hello").is_err() && Plan::read(b"").is_err());
    }

    #[test]
    fn wiping_leaves_what_is_not_ours() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("T");
        let part = storage::part_path(&target);
        std::fs::create_dir_all(part.join("a/b")).unwrap();
        for f in ["a/b/1", "a/2", "a/mine.txt", "../outside"] {
            std::fs::write(part.join(f), "x").unwrap();
        }
        let files = ["a/b/1", "a/2", "../outside", "gone"].map(|p| TorrentFile {
            path: p.into(),
            size: 1,
            pad: false,
        });
        wipe(&part, &files);
        assert!(part.join("a/mine.txt").exists() && d.path().join("outside").exists());
        assert!(!part.join("a/b").exists() && !part.join("a/2").exists());
        std::fs::remove_file(part.join("a/mine.txt")).unwrap();
        wipe(&part, &files);
        assert!(!part.exists());
    }

    #[test]
    fn links_from_outside_lead_to_no_router() {
        let hash = "a".repeat(40);
        let at = |rest: &str| from_outside(&format!("magnet:?xt=urn:btih:{hash}{rest}"));
        let same = "&dn=A%20B&tr=http%3A%2F%2F10.0.0.1%2Fa&xs=https%3A%2F%2Fx.org%2Fa.torrent";
        assert!(at(same).ends_with(same));
        for bad in [
            "&xs=http%3A%2F%2F192.168.1.1%2Freboot",
            "&XS=http://192.168.1.1/",
            "&ws.1=http%3A%2F%2Flocalhost%3A9%2F&as=http://router/",
            "&ws=http://[::1]/",
        ] {
            assert_eq!(at(&format!("{bad}&dn=x")), at("&dn=x"), "{bad}");
        }
        assert_eq!(
            from_outside("http://nas/a?xs=http://nas/"),
            "http://nas/a?xs=http://nas/"
        );
    }

    /// A piece is being written in the moment when its file is chosen after all.
    #[test]
    fn a_write_while_files_are_chosen() {
        let plan = Plan::read(&torrent("t", &[(&["a"], 9)])).unwrap();
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(&plan, d.path().join("t.part"), d.path().join("rest"), false);
        s.with(0, true, |f| f.write_at(&[7; 5], 0)).unwrap(); // it waits in "rest"
        let (begun, wait) = std::sync::mpsc::channel();
        std::thread::scope(|all| {
            let s = &s;
            all.spawn(move || {
                let slowly = |f: &PartFile| {
                    begun.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                    f.write_at(&[7; 4], 5)
                };
                s.with(0, true, slowly).unwrap();
            });
            wait.recv().unwrap();
            s.choose(&BTreeSet::from([0])).unwrap();
        });
        s.finish().unwrap();
        assert_eq!(std::fs::read(d.path().join("t.part/a")).unwrap(), [7; 9]);
    }

    #[test]
    fn what_was_finished_comes_back() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("T");
        let part = storage::part_path(&target);
        std::fs::create_dir_all(part.join("new")).unwrap();
        for f in ["old", "new/half"] {
            std::fs::write(part.join(f), "x").unwrap();
        }
        let files = ["new/half", "old"].map(|p| TorrentFile {
            path: p.into(),
            size: 9,
            pad: false,
        });
        put_back(&target, &files, &[1]);
        assert!(target.join("old").exists() && !target.join("new").exists());
        assert!(!part.exists());
        put_back(&target, &files, &[1]); // nothing to do is fine too
        assert!(target.join("old").exists());
    }

    #[test]
    fn maps() {
        assert_eq!(map_of(64, |i| i < 32), "9".repeat(32) + &"0".repeat(32));
        assert_eq!(map_of(1, |_| true), "9".repeat(64));
        assert_eq!(map_of(640, |i| i % 10 == 0), "1".repeat(64));
        assert_eq!(map_of(0, |_| true), "");
    }

    #[test]
    fn only_our_files_are_deleted() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("Series");
        std::fs::create_dir_all(at.join("s1")).unwrap();
        let ours = at.join("s1").join("1.mkv");
        std::fs::write(&ours, "x").unwrap();
        let file = |p: &str| TorrentFile {
            path: p.into(),
            size: 1,
            pad: false,
        };
        let files = [file("s1/1.mkv"), file("s1/2.mkv")];
        assert_eq!(belongings(&at, &files), std::slice::from_ref(&at));
        std::fs::write(at.join("my notes.txt"), "mine").unwrap();
        assert_eq!(belongings(&at, &files), std::slice::from_ref(&ours));
        assert_eq!(belongings(&ours, &files[..1]), [ours]);
    }
}
