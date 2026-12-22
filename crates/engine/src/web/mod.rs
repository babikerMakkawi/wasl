//! The engine: connections, retries, resume, mirrors, final check.

pub mod journal;
pub mod net;
pub mod pieces;
pub mod sources;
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

// ---------------------------------------------------------------- starting

/// How a server came to be asked, and so how much its word counts.
#[derive(Clone, Copy, PartialEq)]
enum Trust {
    /// Nobody changed the link: tags and dates must agree.
    SameLink,
    /// The same link handed out a new address.
    Renewed,
    /// A mirror, or a new link: only the data itself is proof.
    Stranger,
}

async fn begin(
    job: Job,
    mut opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    if let Some(h) = &mut opts.sha256 {
        *h = h.trim().to_ascii_lowercase();
        if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::BadServer(
                "a SHA-256 has 64 characters, 0-9 and a-f".into(),
            ));
        }
    }
    let job = match job {
        Job::Get(link) if torrent::is_magnet(&link) => Job::Torrent(TorrentJob {
            link,
            ..Default::default()
        }),
        j => j,
    };
    let job = match job {
        // Big futures, and most downloads are not torrents.
        Job::Torrent(t) => return Box::pin(torrent::get(t, opts, tx, stop)).await,
        Job::Share(s) => return Box::pin(torrent::share(s, opts, tx, stop)).await,
        j => j,
    };
    opts.max_connections = opts.max_connections.clamp(1, 64);
    opts.per_server = opts.per_server.clamp(1, 32);
    let client = Client::new(opts.connect_timeout)?;
    match job {
        Job::Resume { file, new_link } => {
            let link = new_link.map(|l| parse_link(&l)).transpose()?;
            let target = target_of(&file);
            if stream::is_stream(&storage::journal_path(&target)) {
                return Box::pin(stream::resume(target, link, opts, client, tx, stop)).await;
            }
            // The page was opened again, and knows a new address of the file.
            if let Some(g) = &opts.given {
                let page = opts.session.headers.iter().find(|h| h.0 == "Referer");
                let page = page.map(|h| h.1.clone()).or(g.files.first().cloned());
                if let Some(page) = page
                    && let Some(f) =
                        stream::plain_file(&client, &parse_link(&page)?, &opts, &stop).await?
                {
                    opts.session = f.session;
                    return resume(target, Some(f.url), opts, client, tx, stop).await;
                }
            }
            resume(target, link, opts, client, tx, stop).await
        }
        Job::Get(link) => {
            let link = parse_link(&link)?;
            std::fs::create_dir_all(&opts.dir)?;
            if opts.given.is_some() {
                return Box::pin(stream::begin_given(link, opts, client, tx, stop)).await;
            }
            if let Some(target) = find_started(&opts.dir, link.as_str()) {
                if !opts.restart {
                    return resume(target, None, opts, client, tx, stop).await;
                }
                let _ = std::fs::remove_file(storage::part_path(&target));
                let _ = std::fs::remove_file(storage::journal_path(&target));
            }
            fresh(link, opts, client, tx, stop).await
        }
        Job::Torrent(_) | Job::Share(_) => unreachable!("handled above"),
    }
}

/// Accept `a.zip`, `a.zip.part` or `a.zip.part.thrust`.
pub fn target_of(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let s = s.strip_suffix(".thrust").unwrap_or(&s);
    PathBuf::from(s.strip_suffix(".part").unwrap_or(s))
}

/// Unfinished downloads in a folder: target, header, finished share.
pub fn unfinished(dir: &Path) -> Vec<(PathBuf, Header, f64)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if !p.to_string_lossy().ends_with(".part.thrust") {
            continue;
        }
        let t = target_of(&p);
        if !storage::part_path(&t).exists() {
            continue;
        }
        if let Ok(l) = Journal::load(&p) {
            let n = l.header.size.div_ceil(l.header.piece);
            out.push((t, l.header, (l.pieces.len() as f64 / n as f64).min(1.0)));
        }
    }
    out
}

fn find_started(dir: &Path, link: &str) -> Option<PathBuf> {
    unfinished(dir)
        .into_iter()
        .find(|(_, h, _)| h.url == link)
        .map(|x| x.0)
}

fn is_web_page(o: &Opened, first: &Option<Bytes>, name: &str) -> bool {
    if matches!(filename::extension(name).as_str(), "html" | "htm" | "xhtml") && !o.meta.attachment
    {
        // A link that says "page.html" is an honest page.
        let by_url =
            filename::from_url(&o.url).is_some_and(|n| filename::extension(&n).starts_with("htm"));
        if by_url {
            return false;
        }
    }
    let typed = net::is_html_type(&o.meta.content_type) && !o.meta.attachment;
    let ext = filename::extension(name);
    let looks = first.as_deref().is_some_and(net::looks_like_html);
    // Text formats may honestly begin with HTML.
    let text = [
        "", "htm", "html", "txt", "md", "php", "vue", "svelte", "xml", "svg", "tpl", "mhtml",
    ];
    typed || (looks && !text.contains(&ext.as_str()))
}

/// A session may only travel to the site it belongs to, never to the place a
/// link redirected to.
fn at_home<'a>(session: Option<&'a Session>, link: &Url, url: &Url) -> Option<&'a Session> {
    session.filter(|_| net::origin(link) == net::origin(url))
}

/// Ask until somebody answers. A handful of tries when we have never reached
/// the file; no limit when there is already progress worth waiting for.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn knock(
    client: &Client,
    link: &Url,
    session: Option<&Session>,
    from: u64,
    patient: bool,
    opts: &Options,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> std::result::Result<Opened, Trouble> {
    let mut tries = 0u32;
    let began = Instant::now();
    let mut range = Some((from, None));
    loop {
        let r = tokio::select! {
            _ = stop.cancelled() => return Err(Trouble::Fatal(Error::Cancelled)),
            r = client.get(link, session, range, None, opts.answer_timeout) => r,
        };
        let t = match r {
            Ok(o) => return Ok(o),
            // Some servers dislike ranges, and empty files answer 416.
            Err(Trouble::Denied(400 | 405 | 416)) if range.is_some() && from == 0 => {
                range = None;
                continue;
            }
            Err(t) => t,
        };
        tries += 1;
        let asked = match &t {
            Trouble::Network(_) => {
                let too_long = opts.offline_limit.is_some_and(|l| began.elapsed() > l);
                if too_long || (!patient && tries >= 5) {
                    return Err(t);
                }
                None
            }
            Trouble::Busy(w) if tries < 8 => *w,
            Trouble::Server(_) if tries < 6 => None,
            _ => return Err(t),
        };
        tx.send_modify(|p| p.phase = Phase::WaitingForInternet);
        let pause = asked
            .unwrap_or(Duration::from_millis(500) * 2u32.pow(tries.min(6) - 1))
            .min(if asked.is_some() {
                Duration::from_secs(300)
            } else {
                opts.longest_pause
            });
        tokio::select! {
            _ = stop.cancelled() => return Err(Trouble::Fatal(Error::Cancelled)),
            _ = tokio::time::sleep(pause) => {}
        }
    }
}

pub(crate) async fn fresh(
    link: Url,
    mut opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    // The main link first; if it does not work, the mirrors may.
    let mut links = vec![(link.clone(), Some(opts.session.clone()))];
    for m in &opts.mirrors {
        links.push((parse_link(m)?, None));
    }
    let mut first_error = None;
    let mut opened = None;
    for (i, (l, s)) in links.iter().enumerate() {
        match knock(&client, l, s.as_ref(), 0, false, &opts, &tx, &stop).await {
            Ok(o) => {
                opened = Some((i, o));
                break;
            }
            Err(Trouble::Fatal(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(t) => {
                first_error.get_or_insert(t.into_error());
            }
        }
    }
    let Some((index, mut o)) = opened else {
        return Err(first_error.unwrap());
    };
    let mut first = tokio::select! {
        _ = stop.cancelled() => return Err(Error::Cancelled),
        r = tokio::time::timeout(opts.silence_timeout, o.resp.chunk()) => match r {
            Ok(Ok(c)) => c,
            _ => None,
        }
    };
    // A film in many pieces: what came is only the list of them.
    let listed = |b: &&Bytes| {
        let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
        b.starts_with(b"#EXTM3U") || crate::film::dash::is_list(&head)
    };
    if let Some(b) = first.as_ref().filter(listed) {
        let text = stream::rest_of(&mut o, b.to_vec(), &opts, &stop).await?;
        if stream::is_list(&text) {
            let (link, at) = (links[index].0.clone(), o.url.clone());
            return Box::pin(stream::begin(link, at, text, opts, client, tx, stop)).await;
        }
        // An honest list of songs: from the beginning, as any file.
        let (l, s) = &links[index];
        o = knock(&client, l, s.as_ref(), 0, false, &opts, &tx, &stop)
            .await
            .map_err(Trouble::into_error)?;
        first = None;
    }
    let name = opts
        .name
        .as_deref()
        .and_then(filename::sanitize)
        .or_else(|| o.meta.name.clone())
        .or_else(|| {
            // Where the link led, like browsers do, unless only the link
            // itself has a proper file ending.
            let names = [filename::from_url(&o.url), filename::from_url(&link)];
            let good = names
                .iter()
                .flatten()
                .find(|n| !filename::extension(n).is_empty());
            good.or(names.iter().flatten().next()).cloned()
        })
        .unwrap_or_else(|| "download".into());
    if !opts.allow_html && is_web_page(&o, &first, &name) {
        return Err(Error::GotWebPage);
    }
    let name = filename::with_type(name, o.meta.content_type.as_deref());
    if let Some(e) = &o.meta.encoding
        && !filename::is_compressed(&name)
    {
        return Err(Error::BadServer(format!(
            "it sends the file packed ({e}), which would not be the real file"
        )));
    }
    opts.dir = opts.place(&name);
    std::fs::create_dir_all(&opts.dir)?;
    // The claim ends with the download.
    let (target, _claim) = if opts.overwrite {
        (opts.dir.join(&name), None)
    } else {
        let (target, claim) = storage::claim(&opts.dir, &name);
        (target, Some(claim))
    };
    if let Some(size) = o.meta.size {
        storage::check_space(&opts.dir, size)?;
    }
    // A fingerprint the person gave beats one from the server.
    opts.sha256 = opts.sha256.take().or(o.meta.sha256.clone());

    // "200" although we asked for a part: does this server support parts at all?
    if !o.meta.ranges && o.meta.size.is_some_and(|s| s > pieces::MIN_PIECE) {
        let (l, s) = &links[index];
        let test = client.get(
            &o.url,
            at_home(s.as_ref(), l, &o.url),
            Some((1, Some(2))),
            None,
            opts.answer_timeout,
        );
        if let Ok(t) = test.await {
            o.meta.ranges = t.meta.ranges && t.meta.size == o.meta.size;
        }
    }
    let size = match o.meta.size {
        Some(s) if o.meta.ranges && s > 0 => s,
        _ => {
            let (l, s) = links[index].clone();
            return Simple {
                link: l,
                session: s,
                client,
                opts,
                tx,
                stop,
                target,
                name,
            }
            .run(o, first)
            .await;
        }
    };

    let mut mirrors = opts.mirrors.clone();
    // Mirrors named by the site are used only when the finished file can be
    // checked against a fingerprint; otherwise a bad mirror could go unnoticed.
    if opts.sha256.is_some() {
        mirrors.extend(o.meta.mirrors.iter().cloned());
    }
    let header = Header {
        v: 1,
        url: link.to_string(),
        mirrors,
        size,
        piece: pieces::piece_size_for(size),
        etag: o.meta.etag.clone(),
        last_modified: o.meta.last_modified.clone(),
        sha256: opts.sha256.clone(),
    };
    // Journal first: it carries the lock that keeps a second window away.
    let journal = Journal::create(&storage::journal_path(&target), &header)?;
    let part = match PartFile::create(&storage::part_path(&target), Some(size)) {
        Ok(p) => p,
        Err(e) => {
            drop(journal);
            let _ = std::fs::remove_file(storage::journal_path(&target));
            return Err(e);
        }
    };
    let pieces = Pieces::new(size, header.piece);
    let (l, s) = links[index].clone();
    let src = Source::new(index, l, s, o.url.clone(), &o.meta, opts.per_server);
    let engine = Engine::new(
        client,
        opts,
        header,
        part,
        pieces,
        vec![src],
        vec![],
        tx,
        stop,
        target,
    );
    *engine.first.lock().unwrap() = Some((o, first));
    engine.go(journal, index).await
}

async fn resume(
    target: PathBuf,
    new_link: Option<Url>,
    mut opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let loaded = Journal::load(&storage::journal_path(&target))?;
    let (mut journal, mut header) = (loaded.journal, loaded.header);
    let part = PartFile::open(&storage::part_path(&target))
        .map_err(|_| Error::NothingToResume(target.display().to_string()))?;
    opts.sha256 = opts.sha256.take().or(header.sha256.clone());
    header.sha256 = opts.sha256.clone();
    for m in &opts.mirrors {
        parse_link(m)?;
        if !header.mirrors.contains(m) {
            header.mirrors.push(m.clone());
        }
    }
    let mut pieces = Pieces::new(header.size, header.piece);
    let mut masks = vec![0u32; pieces.count() as usize];
    tx.send_modify(|p| p.phase = Phase::Checking);

    // Trust, but verify: re-read some pieces. If one is damaged, re-read all.
    let recorded = loaded.pieces;
    if part.size()? == header.size {
        let (pt, rec, ranges) = (part.clone(), recorded.clone(), {
            let p = &pieces;
            recorded.iter().map(|r| p.range(r.0)).collect::<Vec<_>>()
        });
        let st = stop.clone();
        let good = spawn_blocking(move || {
            let ok = |i: usize| {
                !st.is_cancelled()
                    && pt
                        .hash_range(ranges[i].0, ranges[i].1)
                        .is_ok_and(|h| h.to_hex().as_str() == rec[i].1)
            };
            if worth_checking(&ranges).into_iter().all(ok) {
                vec![true; rec.len()]
            } else {
                (0..rec.len()).map(ok).collect()
            }
        })
        .await
        .map_err(|e| Error::Disk(e.to_string()))?;
        if stop.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut bad = vec![];
        for (r, ok) in recorded.iter().zip(good) {
            if ok {
                pieces.complete(r.0);
                masks[r.0 as usize] |= r.2;
            } else {
                bad.push(Entry::Bad(r.0));
            }
        }
        if !bad.is_empty() {
            journal.append(&bad)?;
        }
    } else {
        // The part file was cut or replaced: nothing in it can be trusted.
        let bad: Vec<_> = recorded.iter().map(|r| Entry::Bad(r.0)).collect();
        journal.append(&bad)?;
        drop(part);
        let part = PartFile::create(&storage::part_path(&target), Some(header.size))?;
        return resume_net(
            target, new_link, opts, client, tx, stop, journal, header, part, pieces, masks,
        )
        .await;
    }
    resume_net(
        target, new_link, opts, client, tx, stop, journal, header, part, pieces, masks,
    )
    .await
}

/// Packed for the way, so its bytes are not those of the file. A .gz is packed by
/// nature, and some servers say so.
fn is_packed(m: &Meta, file: &Path) -> bool {
    m.encoding.is_some() && !filename::is_compressed(&file.to_string_lossy())
}

/// Which finished pieces to re-read before a resume: everything up to 1 GB (a
/// second or so), otherwise the newest 16, where a crash does its damage, and
/// 48 spread over the rest, where a failing disk does.
fn worth_checking(ranges: &[(u64, u64)]) -> Vec<usize> {
    let n = ranges.len();
    if n <= 64 || ranges.iter().map(|r| r.1 - r.0).sum::<u64>() <= 1 << 30 {
        return (0..n).collect();
    }
    let old = n - 16;
    (0..48).map(|i| i * old / 48).chain(old..n).collect()
}

#[allow(clippy::too_many_arguments)]
async fn resume_net(
    target: PathBuf,
    new_link: Option<Url>,
    opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
    mut journal: Journal,
    mut header: Header,
    part: PartFile,
    pieces: Pieces,
    masks: Vec<u32>,
) -> Result<Finished> {
    let link = match &new_link {
        Some(u) => u.clone(),
        None => parse_link(&header.url)?,
    };
    let left = header.size - pieces.done_bytes();
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        storage::check_space(dir, left)?;
    }
    let from = pieces.first_missing().map(|p| pieces.range(p).0);
    let overlap = from.unwrap_or(0).min(OVERLAP);
    let per_server = opts.per_server;
    let session = opts.session.clone();
    let engine = Engine::new(
        client,
        opts,
        header.clone(),
        part,
        pieces,
        vec![],
        masks,
        tx,
        stop,
        target,
    );
    let Some(from) = from else {
        return engine.go(journal, 0).await; // everything is here; only finish it
    };

    let mut links = vec![(link.clone(), Some(session))];
    for m in &header.mirrors {
        links.push((parse_link(m)?, None));
    }
    let mut first_error = None;
    let mut chosen = None;
    let mut retries = 0;
    let mut i = 0;
    while let Some((l, s)) = links.get(i) {
        let tried = knock(
            &engine.client,
            l,
            s.as_ref(),
            from - overlap,
            true,
            &engine.opts,
            &engine.tx,
            &engine.stop,
        );
        let mut o = match tried.await {
            Ok(o) => o,
            Err(Trouble::Fatal(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(t) => {
                first_error.get_or_insert(match t {
                    // It worked before, so the link is what changed.
                    Trouble::Denied(_) => Error::LinkExpired,
                    t => t.into_error(),
                });
                i += 1;
                continue;
            }
        };
        if net::is_html_type(&o.meta.content_type) && !o.meta.ranges {
            first_error.get_or_insert(Error::LinkExpired);
            i += 1;
            continue;
        }
        if !o.meta.ranges || is_packed(&o.meta, &engine.target) {
            first_error.get_or_insert(Error::BadServer("it cannot continue a started file".into()));
            i += 1;
            continue;
        }
        let trust = if i == 0 && new_link.is_none() {
            Trust::SameLink
        } else {
            Trust::Stranger
        };
        let compared = engine.compare_overlap(&mut o, overlap).await;
        let verdict = match &compared {
            Ok(Some(_)) => {
                let home = at_home(s.as_ref(), l, &o.url);
                engine
                    .same_file(&o.meta, &o.url, home, trust, overlap > 0)
                    .await
            }
            Ok(None) => Ok(false),
            Err(t) => Err(t.clone()),
        };
        match verdict {
            Ok(true) => {
                chosen = Some((i, o, compared.ok().flatten()));
                break;
            }
            Ok(false) => {
                first_error.get_or_insert(Error::FileChanged);
            }
            // A hiccup while comparing says nothing about the file.
            Err(Trouble::Network(_) | Trouble::Busy(_) | Trouble::Server(_)) if retries < 8 => {
                retries += 1;
                tokio::select! {
                    _ = engine.stop.cancelled() => return Err(Error::Cancelled),
                    _ = tokio::time::sleep(engine.opts.longest_pause.min(Duration::from_secs(2))) => {}
                }
                continue;
            }
            Err(t) => {
                first_error.get_or_insert(t.into_error());
            }
        }
        i += 1;
    }
    if engine.stop.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let Some((index, o, head)) = chosen else {
        return Err(first_error.unwrap());
    };
    header.url = link.to_string();
    header.etag = o.meta.etag.clone();
    header.last_modified = o.meta.last_modified.clone();
    journal.append(&[Entry::Head(header.clone())])?;
    let (l, s) = links[index].clone();
    let src = Source::new(index, l, s, o.url.clone(), &o.meta, per_server);
    engine.sources.write().unwrap().push(src);
    *engine.header.lock().unwrap() = header;
    *engine.first.lock().unwrap() = Some((o, head));
    engine.go(journal, index).await
}

// ---------------------------------------------------------------- the engine

struct Engine {
    client: Client,
    opts: Options,
    header: Mutex<Header>,
    part: PartFile,
    pieces: Mutex<Pieces>,
    /// Which sources delivered each piece (bit per source).
    masks: Mutex<Vec<u32>>,
    /// Writing a piece and declaring it finished must not overlap.
    locks: Vec<tokio::sync::Mutex<()>>,
    sources: RwLock<Vec<Arc<Source>>>,
    /// The first answer is already flowing; do not waste it.
    first: Mutex<Option<(Opened, Option<Bytes>)>>,
    tx: watch::Sender<Progress>,
    user_stop: CancellationToken,
    stop: CancellationToken,
    failure: Mutex<Option<Error>>,
    target: PathBuf,
    wake: Notify,
    fetched: AtomicU64,
    last_byte: Mutex<Instant>,
    live: AtomicUsize,
    wanted: AtomicUsize,
    limiter: Arc<Limiter>,
    saving: Mutex<Option<mpsc::UnboundedSender<Entry>>>,
    mirrors_allowed: AtomicBool,
}

enum Outcome {
    /// Nothing more to do with this run.
    Over,
    /// Connection ended; continue from where it stopped.
    Again,
}

struct Cursor {
    id: RunId,
    piece: u32,
    off: u64,
    hash: blake3::Hasher,
    buf: BytesMut,
    /// Sources that delivered bytes of this piece.
    mask: u32,
    /// Source of the open connection.
    current: u32,
    replaced: u8,
}

impl Engine {
    #[allow(clippy::too_many_arguments)]
    fn new(
        client: Client,
        opts: Options,
        header: Header,
        part: PartFile,
        pieces: Pieces,
        sources: Vec<Arc<Source>>,
        masks: Vec<u32>,
        tx: watch::Sender<Progress>,
        user_stop: CancellationToken,
        target: PathBuf,
    ) -> Arc<Self> {
        let masks = if masks.is_empty() {
            vec![0; pieces.count() as usize]
        } else {
            masks
        };
        let resumed = pieces.done_bytes();
        let name = target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let path = target.clone();
        tx.send_modify(|p| {
            p.name = name;
            p.path = Some(path);
            p.size = Some(header.size);
            p.received = resumed;
            p.resumed_from = resumed;
            p.can_resume = true;
        });
        let engine = Arc::new(Engine {
            client,
            limiter: Limiter::of(&opts),
            opts,
            header: Mutex::new(header),
            part,
            pieces: Mutex::new(pieces),
            masks: Mutex::new(masks),
            locks: (0..64).map(|_| Default::default()).collect(),
            sources: RwLock::new(sources),
            first: Mutex::new(None),
            tx,
            stop: user_stop.child_token(),
            user_stop,
            failure: Mutex::new(None),
            target,
            wake: Notify::new(),
            fetched: AtomicU64::new(0),
            last_byte: Mutex::new(Instant::now()),
            live: AtomicUsize::new(0),
            wanted: AtomicUsize::new(0),
            saving: Mutex::new(None),
            mirrors_allowed: AtomicBool::new(true),
        });
        let view = Peek(Arc::downgrade(&engine));
        engine.tx.send_modify(|p| p.view = Some(view));
        engine
    }

    fn fail(&self, e: Error) {
        self.failure.lock().unwrap().get_or_insert(e);
        self.stop.cancel();
        self.wake.notify_one();
    }

    fn fail_disk(&self, e: std::io::Error) {
        let e = match Error::from(e) {
            Error::DiskFull { .. } => {
                let p = self.pieces.lock().unwrap();
                let dir = self.target.parent().unwrap_or(Path::new("."));
                Error::DiskFull {
                    needed: p.size - p.done_bytes(),
                    free: fs4::available_space(dir).unwrap_or(0),
                }
            }
            e => e,
        };
        self.fail(e);
    }

    fn note(&self, s: String) {
        self.tx.send_modify(|p| p.note = Some(s));
    }

    async fn go(self: Arc<Self>, journal: Journal, used: usize) -> Result<Finished> {
        let mut journal = journal;
        let mut second_round = false;
        loop {
            journal = self.clone().round(journal, used).await?;
            let Some(want) = self.opts.sha256.clone() else {
                break;
            };
            self.tx.send_modify(|p| p.phase = Phase::Checking);
            let (part, size, st) = (
                self.part.clone(),
                self.header.lock().unwrap().size,
                self.stop.clone(),
            );
            let got = spawn_blocking(move || part.sha256(size, || !st.is_cancelled()))
                .await
                .map_err(|e| Error::Disk(e.to_string()))??;
            let Some(got) = got else {
                return Err(Error::Cancelled);
            };
            if got == want {
                break;
            }
            // Wrong. If mirrors took part, replace exactly their pieces.
            let suspects: Vec<u32> = {
                let m = self.masks.lock().unwrap();
                (0..m.len() as u32)
                    .filter(|p| m[*p as usize] & !1 != 0)
                    .collect()
            };
            let main_ok = self
                .sources
                .read()
                .unwrap()
                .iter()
                .any(|s| s.index == 0 && s.alive());
            if second_round || suspects.is_empty() || !main_ok {
                return Err(Error::HashMismatch {
                    expected: want,
                    actual: got,
                });
            }
            second_round = true;
            self.note(format!(
                "A mirror sent wrong data. Replacing {} pieces from the main site.",
                suspects.len()
            ));
            self.mirrors_allowed.store(false, Relaxed);
            self.sources.write().unwrap().retain(|s| s.index == 0);
            let bad: Vec<_> = suspects.iter().map(|p| Entry::Bad(*p)).collect();
            journal.append(&bad)?;
            let mut p = self.pieces.lock().unwrap();
            let mut m = self.masks.lock().unwrap();
            for s in suspects {
                p.reopen(s);
                m[s as usize] = 0;
            }
        }
        let size = self.header.lock().unwrap().size;
        let me = self.clone();
        let path = spawn_blocking(move || -> Result<PathBuf> {
            me.part.finish()?;
            // The mark moves along with the rename, so the finished file never
            // exists without it.
            let part = storage::part_path(&me.target);
            let link = me.header.lock().unwrap().url.clone();
            if let Ok(u) = Url::parse(&link) {
                storage::mark_from_internet(&part, &net::origin(&u));
            }
            // A crash during an earlier finish can leave our empty placeholder.
            let empty = std::fs::metadata(&me.target).is_ok_and(|m| m.is_file() && m.len() == 0);
            storage::publish(&part, &me.target, me.opts.overwrite || empty)
        })
        .await
        .map_err(|e| Error::Disk(e.to_string()))??;
        drop(journal);
        let _ = std::fs::remove_file(storage::journal_path(&self.target));
        self.tx.send_modify(|p| {
            p.phase = Phase::Done;
            p.received = size;
            p.speed = 0.0;
            p.seconds_left = Some(0);
            p.connections = 0;
            p.map = "9".repeat(64);
            p.path = Some(path.clone());
            p.name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        });
        Ok(Finished {
            path,
            size,
            fetched: self.fetched.load(Relaxed),
            verified: self.opts.sha256.is_some(),
        })
    }

    /// Never want more connections than the servers allow together.
    fn room(&self) -> usize {
        let all = self.sources.read().unwrap();
        let caps = all
            .iter()
            .map(|s| s.st.lock().unwrap())
            .filter(|s| s.dead.is_none())
            .map(|s| s.cap);
        caps.sum::<usize>().max(1)
    }

    /// Download until every piece is there.
    async fn round(self: Arc<Self>, journal: Journal, used: usize) -> Result<Journal> {
        if self.pieces.lock().unwrap().finished() {
            return Ok(journal);
        }
        let (save, rx) = mpsc::unbounded_channel();
        *self.saving.lock().unwrap() = Some(save);
        let keeper = tokio::spawn(self.clone().keep_journal(journal, rx));
        let mut side = JoinSet::new();
        if self.mirrors_allowed.load(Relaxed) {
            let h = self.header.lock().unwrap().clone();
            let mut all = vec![h.url];
            all.extend(h.mirrors);
            for (i, l) in all.into_iter().enumerate().take(32) {
                if i != used
                    && let Ok(u) = parse_link(&l)
                {
                    side.spawn(self.clone().invite(i, u));
                }
            }
        }

        let over = self.stop.child_token();
        let ceiling = self.opts.max_connections;
        let began = Instant::now();
        // Start where IDM and aria2 users usually start; grow only if it helps.
        let mut tuner = Tuner::new(START_CONNECTIONS, ceiling, began);
        let mut workers = JoinSet::new();
        let mut seen: std::collections::VecDeque<(Instant, u64)> =
            [(began, self.fetched.load(Relaxed))].into();
        let mut smooth = 0.0;
        let mut was_silent = false;
        let mut known_servers = self.sources.read().unwrap().len();
        *self.last_byte.lock().unwrap() = Instant::now();
        loop {
            if self.stop.is_cancelled() || self.pieces.lock().unwrap().finished() {
                break;
            }
            tuner.max = ceiling.min(self.room());
            tuner.target = tuner.target.min(tuner.max);
            self.wanted.store(tuner.target, Relaxed);
            while self.live.load(Relaxed) < tuner.target {
                self.live.fetch_add(1, Relaxed);
                workers.spawn(self.clone().worker(over.clone()));
            }
            tokio::select! {
                _ = self.stop.cancelled() => break,
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
            while workers.try_join_next().is_some() {}
            let now = Instant::now();
            let total = self.fetched.load(Relaxed);
            seen.push_back((now, total));
            while seen.len() > 2 && now - seen[0].0 > Duration::from_millis(1200) {
                seen.pop_front();
            }
            let dt = (now - seen[0].0).as_secs_f64().max(0.001);
            let rate = (total - seen[0].1) as f64 / dt;
            smooth = if smooth == 0.0 {
                rate
            } else {
                smooth * 0.8 + rate * 0.2
            };
            let silent = self.last_byte.lock().unwrap().elapsed();
            if self.opts.offline_limit.is_some_and(|l| silent > l) {
                self.fail(Error::Unreachable("no data for too long".into()));
                break;
            }
            let busy: usize = self
                .sources
                .read()
                .unwrap()
                .iter()
                .map(|s| s.st.lock().unwrap().active)
                .sum();
            let capped = self.limiter.is_busy();
            let servers = self
                .sources
                .read()
                .unwrap()
                .iter()
                .filter(|s| s.alive())
                .count();
            if servers > known_servers && total > 0 {
                // The ceiling first: the old one has no room for the newcomer.
                tuner.max = ceiling.min(self.room());
                tuner.server_joined(now, rate);
            }
            known_servers = servers;
            tuner.look(
                now,
                rate,
                silent < Duration::from_secs(1) && busy >= tuner.target && !capped,
            );
            // Lines that failed during an outage looked like a server limit.
            // Forget that as soon as data flows again.
            if silent > Duration::from_secs(4) {
                was_silent = true;
            } else if was_silent && silent < Duration::from_secs(1) {
                was_silent = false;
                for s in self.sources.read().unwrap().iter() {
                    let mut s = s.st.lock().unwrap();
                    s.cap = s.max_cap;
                    s.not_before = now;
                }
            }
            self.regrow_caps();
            self.publish_progress(smooth, silent);
        }
        side.abort_all();
        // Connections notice at once, but finish a running disk write first.
        self.wanted.store(0, Relaxed);
        over.cancel();
        while workers.join_next().await.is_some() {}
        while side.join_next().await.is_some() {}
        self.live.store(0, Relaxed);
        *self.saving.lock().unwrap() = None; // closes the channel: last save, then stop
        let journal = keeper.await.map_err(|e| Error::Disk(e.to_string()))?;
        if let Some(e) = self.failure.lock().unwrap().clone() {
            return Err(e);
        }
        if self.user_stop.is_cancelled() && !self.pieces.lock().unwrap().finished() {
            return Err(Error::Cancelled);
        }
        journal
    }
}

// -------------------------------------------------------------- connections

impl Engine {
    /// Saves finished pieces in small groups. The data is forced to disk before
    /// the journal says it is there, so the journal never promises too much.
    async fn keep_journal(
        self: Arc<Self>,
        mut journal: Journal,
        mut rx: mpsc::UnboundedReceiver<Entry>,
    ) -> Result<Journal> {
        let mut pause = Duration::from_secs(1);
        while let Some(first) = rx.recv().await {
            let mut group = vec![first];
            let wait = tokio::time::sleep(pause);
            tokio::pin!(wait);
            loop {
                tokio::select! {
                    _ = &mut wait => break,
                    e = rx.recv() => match e {
                        Some(e) => group.push(e),
                        None => break, // the round is over: save now
                    }
                }
            }
            let part = self.part.clone();
            let t = Instant::now();
            let r = spawn_blocking(move || {
                let r = part
                    .sync()
                    .map_err(Error::from)
                    .and_then(|_| journal.append(&group));
                (journal, r)
            })
            .await;
            let (j, r) = r.map_err(|e| Error::Disk(e.to_string()))?;
            journal = j;
            if let Err(e) = r {
                self.fail(e.clone());
                return Err(e);
            }
            // On a slow disk, save less often instead of slowing the download.
            pause = (t.elapsed() * 5).clamp(Duration::from_secs(1), Duration::from_secs(10));
        }
        Ok(journal)
    }

    async fn worker(self: Arc<Self>, over: CancellationToken) {
        loop {
            if over.is_cancelled() {
                break;
            }
            // Leave when fewer connections are wanted.
            #[allow(deprecated)] // the new name, try_update, needs a newer Rust
            let leave = self
                .live
                .fetch_update(Relaxed, Relaxed, |l| {
                    (l > self.wanted.load(Relaxed)).then(|| l - 1)
                })
                .is_ok();
            if leave {
                return;
            }
            let usual = self
                .sources
                .read()
                .unwrap()
                .iter()
                .map(|s| s.st.lock().unwrap())
                .filter(|s| s.dead.is_none())
                .map(|s| s.speed)
                .fold(0.0, f64::max);
            let job = self.pieces.lock().unwrap().next_job(usual);
            match job {
                Work::Finished => {
                    self.wake.notify_one();
                    break;
                }
                Work::Wait => tokio::select! {
                    _ = over.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                },
                Work::Run { id, start } => {
                    let first = self.first.lock().unwrap().take();
                    self.do_run(id, start, first, &over).await;
                    self.pieces.lock().unwrap().release(id);
                }
                Work::Race { victim, piece } => {
                    self.do_race(victim, piece, &over).await;
                    self.pieces.lock().unwrap().race_over(victim, piece);
                }
            }
        }
        self.live.fetch_sub(1, Relaxed);
    }

    /// Wait for a server that will take one more connection.
    async fn acquire(&self, avoid: Option<usize>, over: &CancellationToken) -> Option<Permit> {
        loop {
            if over.is_cancelled() {
                return None;
            }
            {
                let all = self.sources.read().unwrap();
                if let Some(p) = pick(&all, avoid) {
                    return Some(p);
                }
                if all.iter().all(|s| !s.alive()) {
                    let e = all.iter().find_map(|s| s.st.lock().unwrap().dead.clone());
                    self.fail(e.unwrap_or(Error::Unreachable("no server left".into())));
                    return None;
                }
            }
            tokio::select! {
                _ = over.cancelled() => return None,
                _ = tokio::time::sleep(Duration::from_millis(60)) => {}
            }
        }
    }

    async fn ask(
        &self,
        src: &Source,
        from: u64,
        to: u64,
    ) -> (u32, std::result::Result<Opened, Trouble>) {
        let (url, generation, tag) = {
            let s = src.st.lock().unwrap();
            (
                s.url.clone(),
                s.generation,
                net::strong(&s.etag).map(str::to_string),
            )
        };
        // The session goes only to the site it belongs to.
        let session = at_home(src.session.as_ref(), &src.link, &url);
        let r = self
            .client
            .get(
                &url,
                session,
                Some((from, Some(to))),
                tag.as_deref(),
                self.opts.answer_timeout,
            )
            .await;
        (generation, r)
    }

    fn set_run(&self, id: RunId, f: impl FnOnce(&mut pieces::Run)) {
        if let Some(r) = self.pieces.lock().unwrap().run_mut(id) {
            f(r);
        }
    }

    /// A short reconnect is normal. Only after two seconds without data may
    /// other connections take this one's work away.
    async fn patiently<T>(&self, id: RunId, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);
        match tokio::time::timeout(Duration::from_secs(2), &mut work).await {
            Ok(v) => v,
            Err(_) => {
                self.set_run(id, |r| r.stalled = true);
                work.await
            }
        }
    }

    async fn do_run(
        &self,
        id: RunId,
        start: u32,
        mut first: Option<(Opened, Option<Bytes>)>,
        over: &CancellationToken,
    ) {
        let mut c = Cursor {
            id,
            piece: start,
            off: 0,
            hash: blake3::Hasher::new(),
            buf: BytesMut::with_capacity(BLOCK),
            mask: 0,
            current: 0,
            replaced: 0,
        };
        loop {
            if over.is_cancelled() || self.pieces.lock().unwrap().is_done(c.piece) {
                return;
            }
            let Some(permit) = self.patiently(id, self.acquire(None, over)).await else {
                return;
            };
            let src = permit.0.clone();
            let (at, end) = {
                let p = self.pieces.lock().unwrap();
                (p.range(c.piece).0 + c.off, p.run_end(id))
            };
            if at >= end {
                return;
            }
            let usable = first.take().filter(|(o, _)| o.start == at);
            let (generation, opened, head) = match usable {
                Some((o, head)) => (0, Ok(o), head),
                None => {
                    let (g, r) = tokio::select! {
                        _ = over.cancelled() => return,
                        r = self.patiently(id, self.ask(&src, at, end)) => r,
                    };
                    (g, r, None)
                }
            };
            let opened = match opened {
                Ok(o) => match tokio::select! {
                    _ = over.cancelled() => return,
                    r = self.accept(&src, o, at) => r,
                } {
                    Ok(o) => o,
                    Err(t) => {
                        self.trouble(&src, generation, t, over).await;
                        continue;
                    }
                },
                Err(t) => {
                    self.trouble(&src, generation, t, over).await;
                    continue;
                }
            };
            c.current = 1 << src.index.min(31);
            c.mask |= c.current;
            self.set_run(id, |r| r.source = Some(src.index));
            match self.pour(&mut c, &src, opened, head, over).await {
                Outcome::Over => return,
                Outcome::Again => {}
            }
        }
    }

    /// Is this answer really the next part of the same file?
    async fn accept(
        &self,
        src: &Source,
        o: Opened,
        at: u64,
    ) -> std::result::Result<Opened, Trouble> {
        let size = self.header.lock().unwrap().size;
        if net::is_html_type(&o.meta.content_type) && !o.meta.ranges {
            return Err(Trouble::Denied(403)); // a sign-in or "link expired" page
        }
        if is_packed(&o.meta, &self.target) {
            return Err(Trouble::Server(o.status.as_u16())); // others may do it right
        }
        if o.meta.size.is_some_and(|s| s != size) {
            return Err(Trouble::Fatal(Error::FileChanged));
        }
        let (etag, modified) = {
            let s = src.st.lock().unwrap();
            (s.etag.clone(), s.last_modified.clone())
        };
        let differs =
            |a: &Option<String>, b: &Option<String>| matches!((a, b), (Some(a), Some(b)) if a != b);
        let tag_differs = match (net::strong(&etag), net::strong(&o.meta.etag)) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
        let same_tag =
            net::strong(&etag).is_some() && !tag_differs && net::strong(&o.meta.etag).is_some();
        let date_differs = !same_tag && differs(&modified, &o.meta.last_modified);
        if tag_differs || date_differs {
            // Server farms sometimes give the same file different tags. With the
            // same date and identical samples it is still the same file.
            let same_date = modified.is_some() && modified == o.meta.last_modified;
            // A replaced file changes its tag once. Many tags for one date mean
            // the tags are simply not reliable here.
            let many = same_date && src.tags_vary(&o.meta.etag);
            if many
                || (same_date
                    && self
                        .samples_match(&o.url, at_home(src.session.as_ref(), &src.link, &o.url), 1)
                        .await?)
            {
                src.st.lock().unwrap().etag = None; // stop comparing tags here
                if o.start == at && o.meta.ranges {
                    return Ok(o);
                }
                return Err(Trouble::Network("asking again without the tag".into()));
            }
            return Err(Trouble::Fatal(Error::FileChanged));
        }
        if o.start != at {
            return Err(Trouble::Server(200)); // ignored our range this time
        }
        Ok(o)
    }

    /// Move one answer onto the disk, piece after piece.
    async fn pour(
        &self,
        c: &mut Cursor,
        src: &Source,
        mut o: Opened,
        head: Option<Bytes>,
        over: &CancellationToken,
    ) -> Outcome {
        let mut waiting = head;
        let opened = Instant::now();
        let (mut mark, mut mark_bytes) = (opened, 0u64);
        let mut heard = opened;
        let mut speed = 0.0f64;
        loop {
            let chunk = match waiting.take() {
                Some(b) => Ok(Ok(Some(b))),
                None => tokio::select! {
                    biased;
                    _ = over.cancelled() => {
                        let _ = self.flush(c).await;
                        return Outcome::Over;
                    }
                    r = tokio::time::timeout(Duration::from_secs(1), o.resp.chunk()) => r,
                },
            };
            let now = Instant::now();
            match chunk {
                Err(_) => {
                    // One silent second.
                    let quiet = now - heard;
                    if quiet >= Duration::from_secs(3) {
                        self.set_run(c.id, |r| r.stalled = true);
                        if self.pieces.lock().unwrap().is_done(c.piece) {
                            return Outcome::Over; // somebody else brought it
                        }
                    }
                    // Everything silent at once usually means the network changed
                    // (Wi-Fi to phone, for example): reconnect sooner.
                    let all_quiet =
                        self.last_byte.lock().unwrap().elapsed() > Duration::from_secs(6);
                    if quiet >= self.opts.silence_timeout
                        || (all_quiet && heard > opened && quiet >= Duration::from_secs(6))
                    {
                        drop(o);
                        self.trouble(src, 0, Trouble::Cut, over).await;
                        return self.keep(c).await;
                    }
                    continue;
                }
                Ok(Err(_)) => {
                    drop(o);
                    self.trouble(src, 0, Trouble::Cut, over).await;
                    return self.keep(c).await;
                }
                Ok(Ok(None)) => {
                    // Complete answer, yet our run is not finished.
                    drop(o);
                    self.trouble(src, 0, Trouble::Cut, over).await;
                    return self.keep(c).await;
                }
                Ok(Ok(Some(b))) => {
                    let n = b.len() as u64;
                    src.on_bytes(n);
                    // Pay first: bytes count only once the limit allows them.
                    tokio::select! {
                        _ = over.cancelled() => {}
                        _ = self.limiter.pay(n) => {}
                    }
                    // Waiting for our own limit is not silence.
                    heard = Instant::now();
                    self.fetched.fetch_add(n, Relaxed);
                    *self.last_byte.lock().unwrap() = heard;
                    mark_bytes += n;
                    match self.take(c, b).await {
                        Ok(true) => {}
                        Ok(false) => return Outcome::Over,
                        Err(()) => return Outcome::Again,
                    }
                }
            }
            let dt = now - mark;
            // The very first measurement comes early: it guides splitting.
            let due = if speed == 0.0 { 100 } else { 500 };
            if dt >= Duration::from_millis(due) && (mark_bytes > 0 || speed > 0.0) {
                let v = mark_bytes as f64 / dt.as_secs_f64();
                speed = if speed == 0.0 {
                    v
                } else {
                    speed * 0.7 + v * 0.3
                };
                (mark, mark_bytes) = (now, 0);
                src.on_speed(v);
                self.set_run(c.id, |r| {
                    r.speed = speed;
                    r.stalled = false;
                });
                // Much slower than its neighbours: a fresh connection often
                // lands on a better route or a less busy machine.
                let (usual, n) = {
                    let s = src.st.lock().unwrap();
                    (s.speed, s.active)
                };
                if n >= 3
                    && c.replaced < 2
                    && now - opened > Duration::from_secs(8)
                    && speed < usual * 0.2
                {
                    c.replaced += 1;
                    return self.keep(c).await;
                }
            }
        }
    }

    /// Save what has arrived, then let the caller reconnect.
    async fn keep(&self, c: &mut Cursor) -> Outcome {
        match self.flush(c).await {
            Ok(true) => Outcome::Again,
            _ => Outcome::Over,
        }
    }

    /// Ok(true): want more. Ok(false): run over. Err: continue with a new request.
    async fn take(&self, c: &mut Cursor, mut b: Bytes) -> std::result::Result<bool, ()> {
        while !b.is_empty() {
            let len = self.pieces.lock().unwrap().len_of(c.piece);
            let n = (b.len() as u64)
                .min(len - c.off)
                .min((BLOCK - c.buf.len()) as u64) as usize;
            let now = b.split_to(n);
            c.hash.update(&now);
            c.buf.extend_from_slice(&now);
            c.off += n as u64;
            let complete = c.off == len;
            if !complete && c.buf.len() == BLOCK {
                match self.flush(c).await {
                    Ok(true) => {}
                    _ => return Ok(false),
                }
            }
            if complete {
                let hash = std::mem::take(&mut c.hash).finalize();
                match self.flush_last(c, &hash).await {
                    Ok(true) => {}
                    _ => return Ok(false),
                }
                let next = {
                    c.off = 0;
                    c.mask = c.current;
                    self.pieces.lock().unwrap().advance(c.id)
                };
                match next {
                    None => return Ok(false),
                    Some(p) if p == c.piece + 1 => c.piece = p,
                    Some(p) => {
                        // A racer already brought the next one: jump over it.
                        c.piece = p;
                        c.mask = 0;
                        return Err(());
                    }
                }
            } else {
                let off = c.off;
                self.set_run(c.id, |r| r.partial = off);
            }
        }
        Ok(true)
    }

    fn finish_piece(&self, piece: u32, hash: &blake3::Hash, mask: u32) {
        let (fresh, all) = {
            let mut p = self.pieces.lock().unwrap();
            (p.complete(piece), p.finished())
        };
        if fresh {
            self.masks.lock().unwrap()[piece as usize] = mask;
            if let Some(tx) = &*self.saving.lock().unwrap() {
                let _ = tx.send(Entry::P(piece, hash.to_hex().to_string(), mask));
            }
        }
        if all {
            self.wake.notify_one();
        }
    }

    /// Ok(false): another connection already finished this piece.
    async fn flush(&self, c: &mut Cursor) -> std::result::Result<bool, ()> {
        if c.buf.is_empty() {
            return Ok(true);
        }
        let (data, at) = self.unsaved(c);
        self.write(c.piece, data, at, None).await
    }

    /// The last bytes of a piece, and the piece with them.
    async fn flush_last(
        &self,
        c: &mut Cursor,
        hash: &blake3::Hash,
    ) -> std::result::Result<bool, ()> {
        let (data, at) = self.unsaved(c);
        self.write(c.piece, data, at, Some((hash, c.mask))).await
    }

    fn unsaved(&self, c: &mut Cursor) -> (Bytes, u64) {
        let data = std::mem::replace(&mut c.buf, BytesMut::with_capacity(BLOCK)).freeze();
        let at = self.pieces.lock().unwrap().range(c.piece).0 + c.off - data.len() as u64;
        (data, at)
    }

    /// With `done`, the piece is also declared finished before its lock opens.
    /// Otherwise a racer could write in between, and the fingerprint and the
    /// source on record would belong to bytes that are no longer there.
    async fn write(
        &self,
        piece: u32,
        data: Bytes,
        at: u64,
        done: Option<(&blake3::Hash, u32)>,
    ) -> std::result::Result<bool, ()> {
        let _alone = self.locks[piece as usize % self.locks.len()].lock().await;
        if self.pieces.lock().unwrap().is_done(piece) {
            return Ok(false);
        }
        let part = self.part.clone();
        match spawn_blocking(move || part.write_at(&data, at)).await {
            Ok(Ok(())) => {
                if let Some((hash, mask)) = done {
                    self.finish_piece(piece, hash, mask);
                }
                Ok(true)
            }
            Ok(Err(e)) => {
                self.fail_disk(e);
                Err(())
            }
            Err(e) => {
                self.fail(Error::Disk(e.to_string()));
                Err(())
            }
        }
    }

    /// Fetch a second copy of a slow piece, in memory. First one home wins.
    async fn do_race(&self, victim: RunId, piece: u32, over: &CancellationToken) {
        let slow = self
            .pieces
            .lock()
            .unwrap()
            .run(victim)
            .and_then(|r| r.source);
        let Some(permit) = self.acquire(slow, over).await else {
            return;
        };
        let src = permit.0.clone();
        let (from, to) = self.pieces.lock().unwrap().range(piece);
        let (generation, r) = tokio::select! {
            _ = over.cancelled() => return,
            r = self.ask(&src, from, to) => r,
        };
        let mut o = match r {
            Ok(o) => match self.accept(&src, o, from).await {
                Ok(o) => o,
                Err(t) => return self.trouble(&src, generation, t, over).await,
            },
            Err(t) => return self.trouble(&src, generation, t, over).await,
        };
        let len = (to - from) as usize;
        let mut got = BytesMut::with_capacity(len);
        while got.len() < len {
            if self.pieces.lock().unwrap().is_done(piece) {
                return; // the original made it
            }
            let r = tokio::select! {
                _ = over.cancelled() => return,
                r = tokio::time::timeout(self.opts.silence_timeout, o.resp.chunk()) => r,
            };
            match r {
                Ok(Ok(Some(b))) => {
                    let n = b.len() as u64;
                    src.on_bytes(n);
                    tokio::select! {
                        _ = over.cancelled() => return,
                        _ = self.limiter.pay(n) => {}
                    }
                    self.fetched.fetch_add(n, Relaxed);
                    *self.last_byte.lock().unwrap() = Instant::now();
                    got.extend_from_slice(&b[..b.len().min(len - got.len())]);
                }
                _ => return self.trouble(&src, generation, Trouble::Cut, over).await,
            }
        }
        let data = got.freeze();
        let hash = blake3::hash(&data);
        let _alone = self.locks[piece as usize % self.locks.len()].lock().await;
        if self.pieces.lock().unwrap().is_done(piece) {
            return;
        }
        let part = self.part.clone();
        match spawn_blocking(move || part.write_at(&data, from)).await {
            Ok(Ok(())) => self.finish_piece(piece, &hash, 1 << src.index.min(31)),
            Ok(Err(e)) => self.fail_disk(e),
            Err(e) => self.fail(Error::Disk(e.to_string())),
        }
    }

    // ---------------------------------------------------------- when it fails

    fn kill(&self, src: &Source, e: Error) {
        let was = src.st.lock().unwrap().dead.replace(e.clone());
        if was.is_none() && self.sources.read().unwrap().iter().any(|s| s.alive()) {
            self.note(format!(
                "Stopped using {}: {e}. Continuing with the other sources.",
                src.host()
            ));
        }
    }

    async fn trouble(&self, src: &Source, generation: u32, t: Trouble, over: &CancellationToken) {
        let max = self.opts.longest_pause;
        match t {
            Trouble::Cut => {
                // It worked for a while, so this says nothing about a limit.
                let mut s = src.st.lock().unwrap();
                if s.others_receiving() {
                    s.not_before = s
                        .not_before
                        .max(Instant::now() + Duration::from_millis(100));
                } else {
                    s.back_off(None, max);
                }
            }
            Trouble::Network(_) => {
                let mut s = src.st.lock().unwrap();
                if s.others_receiving() {
                    // Only this connection was dropped.
                    let n = s.active - 1;
                    s.lower_cap(n);
                    s.not_before = s
                        .not_before
                        .max(Instant::now() + Duration::from_millis(300));
                } else {
                    s.back_off(None, max);
                }
            }
            Trouble::Busy(wait) => {
                let mut s = src.st.lock().unwrap();
                let half = if s.others_receiving() {
                    s.active - 1
                } else {
                    s.active / 2
                };
                s.lower_cap(half);
                s.back_off(wait, max);
                if s.fails > self.opts.server_tries {
                    drop(s);
                    self.kill(src, Error::ServerTrouble(503));
                }
            }
            Trouble::Server(code) => {
                let fails = {
                    let mut s = src.st.lock().unwrap();
                    s.back_off(None, max);
                    s.fails
                };
                // 200: it keeps ignoring ranges, which waiting will not cure.
                if code == 200 && fails > 4 {
                    self.kill(src, Error::BadServer("it stopped supporting resume".into()));
                } else if fails > self.opts.server_tries {
                    self.kill(src, Error::ServerTrouble(code));
                }
            }
            Trouble::Denied(code) => {
                {
                    // Some sites say 403 when they mean "too many connections".
                    let mut s = src.st.lock().unwrap();
                    if code == 403 && s.others_receiving() {
                        let n = s.active - 1;
                        s.lower_cap(n);
                        s.not_before = s.not_before.max(Instant::now() + Duration::from_secs(1));
                        return;
                    }
                }
                tokio::select! {
                    _ = over.cancelled() => {}
                    _ = self.renew(src, generation) => {}
                }
            }
            Trouble::Fatal(e) => {
                if e == Error::FileChanged && src.index == 0 {
                    self.fail(e);
                } else {
                    self.kill(src, e);
                }
            }
        }
    }

    /// The address stopped working. Very often the original link still works
    /// and simply hands out a new temporary address.
    async fn renew(&self, src: &Source, generation: u32) {
        let _one = src.renewing.lock().await;
        {
            let mut s = src.st.lock().unwrap();
            if s.generation != generation || s.dead.is_some() {
                return; // somebody already did it
            }
            s.renewals += 1;
            if s.renewals > 3 {
                drop(s);
                return self.kill(src, Error::LinkExpired);
            }
        }
        // The old address is known to be dead, so a hiccup here is retried here
        // instead of knocking on the dead address again.
        let mut tries = 0u32;
        let r = loop {
            let ask = self.client.get(
                &src.link,
                src.session.as_ref(),
                Some((0, Some(1))),
                None,
                self.opts.answer_timeout,
            );
            match ask.await {
                Err(Trouble::Server(_) | Trouble::Network(_)) if tries < 4 => {
                    tries += 1;
                    let pause = Duration::from_millis(250) * 2u32.pow(tries);
                    tokio::time::sleep(pause.min(self.opts.longest_pause)).await;
                }
                r => break r,
            }
        };
        match r {
            Ok(o) if net::is_html_type(&o.meta.content_type) && !o.meta.ranges => {
                self.kill(src, Error::LinkExpired)
            }
            Ok(o) => match self
                .same_file(
                    &o.meta,
                    &o.url,
                    at_home(src.session.as_ref(), &src.link, &o.url),
                    Trust::Renewed,
                    false,
                )
                .await
            {
                Ok(true) => {
                    let vary = src.tags_vary(&o.meta.etag);
                    let mut s = src.st.lock().unwrap();
                    s.url = o.url;
                    s.etag = if vary { None } else { o.meta.etag };
                    s.last_modified = o.meta.last_modified;
                    s.generation += 1;
                }
                Ok(false) => {
                    self.kill(src, Error::FileChanged);
                }
                Err(_) => src
                    .st
                    .lock()
                    .unwrap()
                    .back_off(None, self.opts.longest_pause),
            },
            Err(Trouble::Denied(code)) => {
                // Data was flowing moments ago, so this may only mean "too many
                // connections". Slow down and ask again; the count above ends it.
                let mut s = src.st.lock().unwrap();
                let recent = s
                    .last_byte
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(20));
                if code == 403 && recent {
                    s.lower_cap(1);
                    s.back_off(None, self.opts.longest_pause);
                } else {
                    drop(s);
                    self.kill(src, Error::LinkExpired);
                }
            }
            Err(Trouble::Fatal(e)) => self.kill(src, e),
            Err(_) => {
                let mut s = src.st.lock().unwrap();
                s.renewals -= 1; // no answer is not a refusal
                s.back_off(None, self.opts.longest_pause);
            }
        }
    }

    // ----------------------------------------------------------- same file?

    async fn same_file(
        &self,
        m: &Meta,
        url: &Url,
        session: Option<&Session>,
        trust: Trust,
        proven: bool,
    ) -> std::result::Result<bool, Trouble> {
        let h = self.header.lock().unwrap().clone();
        if m.size != Some(h.size) {
            return Ok(false);
        }
        let tags = (net::strong(&h.etag), net::strong(&m.etag));
        let dates = (&h.last_modified, &m.last_modified);
        let same_tag = matches!(tags, (Some(a), Some(b)) if a == b);
        let same_date = dates.0.is_some() && dates.0 == dates.1;
        if trust == Trust::Renewed && (same_tag || same_date) {
            // Do not spend the new address on samples: it may only work a few times.
            return Ok(true);
        }
        if trust == Trust::SameLink {
            match tags {
                (Some(a), Some(b)) if a == b => return Ok(true),
                (Some(_), Some(_)) if dates.0.is_none() || dates.0 != dates.1 => return Ok(false),
                _ => {}
            }
            if let (Some(a), Some(b)) = dates
                && a != b
            {
                return Ok(false);
            }
            if proven && same_date {
                return Ok(true);
            }
        }
        match self.samples_match(url, session, 5).await {
            // A link that works only once: the overlap already proved it.
            Err(Trouble::Denied(_)) if proven => Ok(true),
            r => r,
        }
    }

    /// The first bytes of a resumed answer must equal the last bytes on disk.
    /// Returns the rest of the stream's first block, or None if they differ.
    async fn compare_overlap(
        &self,
        o: &mut Opened,
        overlap: u64,
    ) -> std::result::Result<Option<Bytes>, Trouble> {
        let start = o.start;
        let want = overlap as usize;
        let mut got = BytesMut::new();
        while got.len() < want {
            match tokio::time::timeout(self.opts.silence_timeout, o.resp.chunk()).await {
                Ok(Ok(Some(c))) => got.extend_from_slice(&c),
                _ => return Err(Trouble::Network("cut off while comparing".into())),
            }
        }
        let rest = got.split_off(want).freeze();
        let part = self.part.clone();
        let mut mine = vec![0u8; want];
        let mine = spawn_blocking(move || part.read_at(&mut mine, start).map(|_| mine))
            .await
            .map_err(|e| Trouble::Network(e.to_string()))?
            .map_err(|e| Trouble::Fatal(e.into()))?;
        o.start += overlap;
        Ok((got[..] == mine[..]).then_some(rest))
    }

    /// Compare a few small random slices with what is already on disk.
    async fn samples_match(
        &self,
        url: &Url,
        session: Option<&Session>,
        count: usize,
    ) -> std::result::Result<bool, Trouble> {
        let slices: Vec<(u64, u64)> = {
            let p = self.pieces.lock().unwrap();
            let done = p.done_list();
            let n = done.len().min(count);
            (0..n)
                .map(|i| {
                    let (a, b) = p.range(
                        done[if n == 1 {
                            0
                        } else {
                            i * (done.len() - 1) / (n - 1)
                        }],
                    );
                    let room = (b - a).saturating_sub(SAMPLE);
                    let s = a + (room as f64 * crate::web::sources::jitter()) as u64;
                    (s, (s + SAMPLE).min(b))
                })
                .collect()
        };
        for (a, b) in slices {
            let mut mine = vec![0u8; (b - a) as usize];
            let part = self.part.clone();
            let mine = spawn_blocking(move || part.read_at(&mut mine, a).map(|_| mine))
                .await
                .map_err(|e| Trouble::Network(e.to_string()))?
                .map_err(|e| Trouble::Fatal(e.into()))?;
            let mut theirs = self.slice(url, session, a, b).await;
            for pause in [200, 800, 2000] {
                if !matches!(theirs, Err(Trouble::Network(_) | Trouble::Server(_))) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(pause)).await;
                theirs = self.slice(url, session, a, b).await;
            }
            let Some(theirs) = theirs? else {
                return Ok(false);
            };
            if theirs != mine {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// None: the server does not give parts.
    async fn slice(
        &self,
        url: &Url,
        session: Option<&Session>,
        a: u64,
        b: u64,
    ) -> std::result::Result<Option<Vec<u8>>, Trouble> {
        let mut o = self
            .client
            .get(
                url,
                session,
                Some((a, Some(b))),
                None,
                self.opts.answer_timeout,
            )
            .await?;
        if o.start != a {
            return Ok(None);
        }
        let want = (b - a) as usize;
        let mut got = Vec::with_capacity(want);
        while got.len() < want {
            match tokio::time::timeout(self.opts.silence_timeout, o.resp.chunk()).await {
                Ok(Ok(Some(c))) => got.extend_from_slice(&c),
                _ => return Err(Trouble::Network("cut off while comparing".into())),
            }
        }
        got.truncate(want);
        Ok(Some(got))
    }

    /// Let a mirror join, but only after it proved to have the same file.
    async fn invite(self: Arc<Self>, index: usize, link: Url) {
        loop {
            let enough = {
                let p = self.pieces.lock().unwrap();
                p.done_list().len() >= (p.count() as usize).min(4)
            };
            if enough {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let session = (index == 0).then(|| self.opts.session.clone());
        let mut why = String::new();
        for wait in [0u64, 2, 10, 30] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let r = self.client.get(
                &link,
                session.as_ref(),
                Some((0, Some(1))),
                None,
                self.opts.answer_timeout,
            );
            let t = match r.await {
                Ok(o) => match self
                    .same_file(
                        &o.meta,
                        &o.url,
                        at_home(session.as_ref(), &link, &o.url),
                        Trust::Stranger,
                        false,
                    )
                    .await
                {
                    Ok(true) => {
                        let s = Source::new(
                            index,
                            link,
                            session,
                            o.url.clone(),
                            &o.meta,
                            self.opts.per_server,
                        );
                        self.sources.write().unwrap().push(s);
                        return;
                    }
                    Ok(false) => {
                        self.note(format!(
                            "{} has a different file, so it is not used.",
                            link.host_str().unwrap_or("A mirror")
                        ));
                        return;
                    }
                    Err(t) => t,
                },
                Err(t) => t,
            };
            let stop = matches!(t, Trouble::Denied(_) | Trouble::Fatal(_));
            why = t.into_error().to_string();
            if stop {
                break;
            }
        }
        self.note(format!(
            "{} cannot help: {why}.",
            link.host_str().unwrap_or("A mirror")
        ));
    }

    // -------------------------------------------------------------- reporting

    /// After a calm while, try again whether a server takes more connections.
    fn regrow_caps(&self) {
        for s in self.sources.read().unwrap().iter() {
            let mut s = s.st.lock().unwrap();
            if s.cap < s.max_cap && s.cap_changed.elapsed() > Duration::from_secs(20) {
                s.cap += 1;
                s.cap_changed = Instant::now();
            }
        }
    }

    fn publish_progress(&self, speed: f64, silent: Duration) {
        let hosts: Vec<_> = self
            .sources
            .read()
            .unwrap()
            .iter()
            .map(|s| s.host())
            .collect();
        let (received, size, map, lanes) = {
            let p = self.pieces.lock().unwrap();
            let lane = |(id, r): (u64, &pieces::Run)| Lane {
                id,
                host: r.source.and_then(|n| hosts.get(n).cloned()),
                from: p.range(r.first).0,
                at: (p.range(r.cur.min(r.end - 1)).0 + r.partial).min(p.run_end(id)),
                to: p.run_end(id),
                speed: r.speed,
                stalled: r.stalled,
            };
            let lanes = p.lanes().into_iter().map(lane).collect();
            (p.received_bytes(), p.size, p.map(64), lanes)
        };
        let sources: Vec<_> = self
            .sources
            .read()
            .unwrap()
            .iter()
            .map(|s| {
                let st = s.st.lock().unwrap();
                SourceInfo {
                    host: s.host(),
                    connections: st.active,
                    bytes: st.bytes,
                    alive: st.dead.is_none(),
                }
            })
            .collect();
        self.tx.send_modify(|p| {
            p.phase = match silent {
                s if s > Duration::from_secs(4) => Phase::WaitingForInternet,
                _ if self.fetched.load(Relaxed) == 0 => Phase::Connecting,
                _ => Phase::Downloading,
            };
            p.received = received;
            p.speed = if p.phase == Phase::WaitingForInternet {
                0.0
            } else {
                speed
            };
            p.seconds_left =
                (p.speed > 1.0).then(|| ((size - received) as f64 / p.speed).ceil() as u64);
            p.connections = sources.iter().map(|s| s.connections).sum();
            p.sources = sources;
            p.lanes = lanes;
            p.map = map;
        });
    }
}

// -------------------------------------------------------------- speed limit

/// Keeps the total speed under a limit. It can be shared by many downloads and
/// changed while they run.
#[derive(Debug)]
pub struct Limiter {
    /// Bytes per second. 0: no limit.
    rate: AtomicU64,
    next: Mutex<Instant>,
    /// When a download from the web last used it.
    web: Mutex<Option<Instant>>,
    /// The limit of everything together, which holds as well.
    over: Option<Arc<Limiter>>,
}

impl Limiter {
    pub fn new(rate: Option<u64>) -> Self {
        let l = Limiter {
            rate: AtomicU64::new(0),
            next: Mutex::new(Instant::now()),
            web: Mutex::new(None),
            over: None,
        };
        l.set(rate);
        l
    }

    /// A limit for one download, beside the one for all.
    pub fn below(over: Arc<Limiter>, rate: Option<u64>) -> Self {
        Limiter {
            over: Some(over),
            ..Limiter::new(rate)
        }
    }

    /// Bytes per second. Works at once, also for running downloads.
    pub fn set(&self, rate: Option<u64>) {
        self.rate.store(rate.map_or(0, |r| r.max(1024)), Relaxed);
        *self.next.lock().unwrap() = Instant::now();
    }

    pub(crate) fn of(opts: &Options) -> Arc<Self> {
        opts.limiter
            .clone()
            .unwrap_or_else(|| Arc::new(Limiter::new(opts.limit)))
    }

    /// The limit is holding somebody back right now.
    fn is_busy(&self) -> bool {
        (self.rate.load(Relaxed) > 0 && *self.next.lock().unwrap() > Instant::now())
            || self.over.as_ref().is_some_and(|o| o.is_busy())
    }

    /// What torrents may use: everything, or half while the web needs some.
    pub(crate) fn for_torrents(&self) -> Option<u64> {
        let rate = self.rate.load(Relaxed);
        let web = self.web.lock().unwrap();
        let shared = web.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        (rate > 0).then_some(if shared { rate / 2 } else { rate })
    }

    /// Bytes a torrent has received. The web gets that much less.
    pub(crate) fn charge(&self, n: u64) {
        let rate = self.rate.load(Relaxed);
        if rate > 0 {
            let mut next = self.next.lock().unwrap();
            let now = Instant::now();
            // Never a debt of more than a second.
            *next = ((*next).max(now) + Duration::from_secs_f64(n as f64 / rate as f64))
                .min(now + Duration::from_secs(1));
        }
    }

    /// Pay for bytes already received; the pause slows the sender down.
    pub(crate) async fn pay(&self, n: u64) {
        self.pay_here(n).await;
        if let Some(o) = &self.over {
            o.pay_here(n).await;
        }
    }

    async fn pay_here(&self, n: u64) {
        let rate = self.rate.load(Relaxed);
        if rate == 0 {
            return;
        }
        *self.web.lock().unwrap() = Some(Instant::now());
        let until = {
            let mut next = self.next.lock().unwrap();
            let now = Instant::now();
            *next = (*next).max(now - Duration::from_millis(100))
                + Duration::from_secs_f64(n as f64 / rate as f64);
            *next
        };
        // Short naps, so that a changed limit is noticed soon.
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || self.rate.load(Relaxed) != rate {
                return;
            }
            tokio::time::sleep(left.min(Duration::from_millis(500))).await;
        }
    }
}

// --------------------------------------- servers that cannot resume at all

/// One plain stream. If it breaks, it has to start over; that is the
/// server's limit, and the person is told so.
struct Simple {
    link: Url,
    session: Option<Session>,
    client: Client,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
    target: PathBuf,
    name: String,
}

impl Simple {
    async fn run(self, opened: Opened, first: Option<Bytes>) -> Result<Finished> {
        let part_path = storage::part_path(&self.target);
        // Another Thrust may have begun this very file a moment ago.
        if !self.opts.overwrite {
            let mut new = std::fs::OpenOptions::new();
            match new.write(true).create_new(true).open(&part_path) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(Error::AlreadyRunning);
                }
                r => drop(r?),
            }
        }
        let r = self.attempts(opened, first, &part_path).await;
        if r.is_err() {
            let _ = std::fs::remove_file(&part_path); // useless without resume
        }
        r
    }

    async fn attempts(
        &self,
        opened: Opened,
        first: Option<Bytes>,
        path: &Path,
    ) -> Result<Finished> {
        let limiter = Limiter::of(&self.opts);
        let mut next = Some((opened, first));
        let mut fetched = 0;
        let mut tries = 0;
        loop {
            let (o, first) = match next.take() {
                Some(x) => x,
                None => (
                    knock(
                        &self.client,
                        &self.link,
                        self.session.as_ref(),
                        0,
                        true,
                        &self.opts,
                        &self.tx,
                        &self.stop,
                    )
                    .await
                    .map_err(Trouble::into_error)?,
                    None,
                ),
            };
            if is_packed(&o.meta, &self.target) {
                return Err(Error::BadServer("it sends the file packed".into()));
            }
            let size = o.meta.size;
            let origin = net::origin(&o.url);
            let part = PartFile::create(path, None)?;
            self.tx.send_modify(|p| {
                p.phase = Phase::Downloading;
                p.name = self.name.clone();
                p.path = Some(self.target.clone());
                p.size = size;
                p.received = 0;
                p.can_resume = false;
                p.connections = 1;
                p.note = Some(
                    "This server does not support resume. Keep the window open until it is done."
                        .into(),
                );
            });
            let (got, ok) = self.stream(o, first, &part, &limiter).await?;
            fetched += got;
            if !ok || size.is_some_and(|s| s != got) {
                tries += 1;
                if tries >= 5 {
                    return Err(Error::BadServer(
                        "the download keeps breaking and cannot resume".into(),
                    ));
                }
                continue;
            }
            self.tx.send_modify(|p| p.phase = Phase::Checking);
            let (target, over, want, st) = (
                self.target.clone(),
                self.opts.overwrite,
                self.opts.sha256.clone(),
                self.stop.clone(),
            );
            let path = path.to_path_buf();
            let done = spawn_blocking(move || -> Result<PathBuf> {
                if let Some(want) = want {
                    match part.sha256(got, || !st.is_cancelled())? {
                        None => return Err(Error::Cancelled),
                        Some(h) if h != want => {
                            return Err(Error::HashMismatch {
                                expected: want,
                                actual: h,
                            });
                        }
                        _ => {}
                    }
                }
                part.finish()?;
                drop(part);
                storage::mark_from_internet(&path, &origin);
                storage::publish(&path, &target, over)
            })
            .await
            .map_err(|e| Error::Disk(e.to_string()))??;
            self.tx.send_modify(|p| {
                p.phase = Phase::Done;
                p.received = got;
                p.size = Some(got);
                p.path = Some(done.clone());
                p.connections = 0;
                p.map = "9".repeat(64);
            });
            return Ok(Finished {
                path: done,
                size: got,
                fetched,
                verified: self.opts.sha256.is_some(),
            });
        }
    }

    async fn stream(
        &self,
        mut o: Opened,
        first: Option<Bytes>,
        part: &PartFile,
        limiter: &Limiter,
    ) -> Result<(u64, bool)> {
        let mut at = 0u64;
        let mut waiting = first;
        let began = Instant::now();
        let mut shown = began;
        loop {
            let chunk = match waiting.take() {
                Some(b) => Some(b),
                None => tokio::select! {
                    _ = self.stop.cancelled() => return Err(Error::Cancelled),
                    r = tokio::time::timeout(self.opts.silence_timeout, o.resp.chunk()) => match r {
                        Ok(Ok(c)) => c,
                        _ => return Ok((at, false)),
                    }
                },
            };
            let Some(b) = chunk else {
                return Ok((at, true));
            };
            let n = b.len() as u64;
            tokio::select! {
                _ = self.stop.cancelled() => return Err(Error::Cancelled),
                _ = limiter.pay(n) => {}
            }
            let p = part.clone();
            spawn_blocking(move || p.write_at(&b, at))
                .await
                .map_err(|e| Error::Disk(e.to_string()))??;
            at += n;
            if shown.elapsed() > Duration::from_millis(250) {
                shown = Instant::now();
                let v = at as f64 / began.elapsed().as_secs_f64();
                self.tx.send_modify(|p| {
                    p.received = at;
                    p.speed = v;
                    p.seconds_left = p
                        .size
                        .map(|s| (s.saturating_sub(at) as f64 / v).ceil() as u64);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_rereads_the_right_pieces() {
        let pieces = |n: u64, size: u64| (0..n).map(|i| (i * size, (i + 1) * size)).collect();
        let small: Vec<(u64, u64)> = pieces(500, 1 << 20);
        assert_eq!(worth_checking(&small).len(), 500);
        let big: Vec<(u64, u64)> = pieces(5000, 16 << 20);
        let v = worth_checking(&big);
        assert_eq!((v.len(), v[0], *v.last().unwrap()), (64, 0, 4999));
        assert!(v.windows(2).all(|w| w[0] < w[1]));
        assert!(worth_checking(&[]).is_empty());
    }
}
