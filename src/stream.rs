//! Downloads films that are streamed in hundreds of small pieces (HLS).
//!
//! Every piece becomes a small file in a folder `film.mp4.part`, under its final
//! name only when it is complete. So after a pause, a crash or a power cut the
//! folder itself says what is there. At the end everything is joined.

use crate::engine::{
    Finished, Lane, Limiter, Options, Phase, Progress, SourceInfo, knock, parse_link,
};
use crate::error::{Error, Result};
use crate::hls::{self, Key, List, Piece, Place, Quality};
use crate::join::{self, Part, Strand};
use crate::net::{self, Client, Session, Trouble};
use crate::{filename, storage};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::{JoinSet, spawn_blocking};
use tokio_util::sync::CancellationToken;
use url::Url;

/// Longer than any honest list.
const LONGEST_LIST: usize = 32 << 20;
/// Pieces are a few megabytes; this is only against nonsense.
const LARGEST_PIECE: usize = 1 << 30;
/// Streams are made for one viewer, so servers do not expect many at once.
const MOST: usize = 6;

/// What is written beside the pieces, to go on later.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Plan {
    /// First, so that this file is easily told from other journals.
    stream: u32,
    link: String,
    /// The size that was chosen. None: the best.
    height: Option<u32>,
    /// The site it was watched on, without the page. Many servers ask for it.
    site: Option<String>,
    /// Pieces and seconds of each strand, to notice another film.
    shape: Vec<(usize, u64)>,
}

/// Does this journal belong to a stream?
pub(crate) fn is_stream(journal: &Path) -> bool {
    use std::io::Read;
    let mut b = [0; 10];
    let f = std::fs::File::open(journal).and_then(|mut f| f.read_exact(&mut b));
    f.is_ok() && b.starts_with(b"{\"stream\":")
}

fn load(target: &Path) -> Result<Plan> {
    let b = std::fs::read(storage::journal_path(target))?;
    serde_json::from_slice(&b).map_err(|e| Error::NothingToResume(e.to_string()))
}

fn save(target: &Path, p: &Plan) -> Result<()> {
    let to = storage::journal_path(target);
    let new = to.with_extension("new");
    let b = serde_json::to_vec(p).map_err(|e| Error::Disk(e.to_string()))?;
    std::fs::write(&new, b)?;
    Ok(std::fs::rename(new, to)?)
}

/// The unfinished stream of this link in a folder.
fn find_started(dir: &Path, link: &str) -> Option<PathBuf> {
    let all = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    let mut all = all.filter(|p| p.to_string_lossy().ends_with(".part.wasl") && is_stream(p));
    all.find_map(|p| {
        let t = crate::engine::target_of(&p);
        load(&t).ok().filter(|p| p.link == link).map(|_| t)
    })
}

// ----------------------------------------------------------------- who asks

/// What is sent with a request. Cookies stay at their site. Other servers of the
/// stream only hear from which site it is watched, as a browser tells them too.
struct Who {
    home: String,
    at_home: Session,
    away: Session,
}

impl Who {
    fn new(link: &Url, session: &Session, site: &Option<String>) -> Self {
        let mut at_home = session.clone();
        let mut away = Session {
            headers: vec![],
            user_agent: session.user_agent.clone(),
        };
        let home = net::origin(link);
        if let Some(site) = site {
            let referer = ("Referer".to_string(), format!("{site}/"));
            let origin = ("Origin".to_string(), site.clone());
            if !at_home.headers.iter().any(|h| h.0 == "Referer") {
                at_home.headers.push(referer.clone());
            }
            if *site != home {
                at_home.headers.push(origin.clone());
            }
            away.headers = vec![referer, origin];
        }
        Who {
            home,
            at_home,
            away,
        }
    }

    fn for_(&self, u: &Url) -> &Session {
        match net::origin(u) == self.home {
            true => &self.at_home,
            false => &self.away,
        }
    }
}

fn site_of(s: &Session) -> Option<String> {
    let r = s.headers.iter().find(|h| h.0 == "Referer")?;
    let u = Url::parse(&r.1).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| net::origin(&u))
}

// ----------------------------------------------------------------- beginning

/// `text`: the list the link gave, `at`: where it came from in the end.
pub(crate) async fn begin(
    link: Url,
    at: Url,
    text: String,
    opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let name = name_for(opts.name.as_deref(), &link, &at);
    let dir = opts.place(&name);
    std::fs::create_dir_all(&dir)?;
    if let Some(t) = find_started(&dir, link.as_str()) {
        if !opts.restart {
            return resume(t, None, opts, client, tx, stop).await;
        }
        storage::wipe_part(&t);
    }
    let site = site_of(&opts.session);
    let plan = Plan {
        stream: 1,
        link: link.to_string(),
        height: opts.quality,
        site,
        shape: vec![],
    };
    let target = match opts.overwrite {
        true => dir.join(&name),
        false => storage::free_name(&dir, &name),
    };
    go(target, plan, Some((at, text)), opts, client, tx, stop).await
}

pub(crate) async fn resume(
    target: PathBuf,
    new_link: Option<Url>,
    opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let mut plan = load(&target)?;
    if let Some(l) = new_link {
        plan.link = l.into();
    }
    plan.site = site_of(&opts.session).or(plan.site);
    go(target, plan, None, opts, client, tx, stop).await
}

/// A title for the file. Names of lists say nothing about the film.
fn name_for(given: Option<&str>, link: &Url, at: &Url) -> String {
    let empty = [
        "index",
        "master",
        "playlist",
        "manifest",
        "chunklist",
        "media",
        "video",
        "stream",
        "hls",
        "prog_index",
        "main",
        "m3u8",
        "live",
        "play",
        "list",
        "file",
    ];
    let plain = |s: &str| {
        let s = s.trim().to_string();
        let ext = filename::extension(&s);
        let known = ["m3u8", "m3u", "mp4", "ts", "m4v", "mkv", "webm", "mov"];
        match known.contains(&ext.as_str()) {
            true => s[..s.len() - ext.len() - 1].to_string(),
            false => s,
        }
    };
    let says = |s: &str| {
        let l = s.to_lowercase();
        let words = l.trim_matches(|c: char| !c.is_alphabetic());
        s.chars().count() > 2 && !empty.contains(&words) && words.chars().count() > 1
    };
    let from = |u: &Url| -> Option<String> {
        let parts: Vec<_> = u.path_segments()?.rev().take(4).collect();
        let part = |p: &&str| {
            let p = percent_encoding::percent_decode_str(p).decode_utf8_lossy();
            plain(&p)
        };
        parts.iter().map(part).find(|p| says(p))
    };
    let host = || at.host_str().unwrap_or("video").to_string();
    let name = given
        .map(plain)
        .filter(|s| !s.is_empty())
        .or_else(|| from(link))
        .or_else(|| from(at))
        .unwrap_or_else(host);
    filename::sanitize(&format!("{name}.mp4")).unwrap_or_else(|| "video.mp4".into())
}

// ------------------------------------------------------------------ the work

/// One piece to fetch, and where it goes.
struct Item {
    strand: usize,
    file: PathBuf,
    seconds: f64,
    /// Bytes, once it is here.
    size: AtomicU64,
}

struct Work {
    client: Client,
    opts: Options,
    who: Who,
    link: Url,
    height: Option<u32>,
    limiter: Arc<Limiter>,
    items: Vec<Item>,
    /// Where each one is on the web. New addresses when the old ones expire.
    places: RwLock<(u32, Vec<Place>)>,
    renewing: tokio::sync::Mutex<()>,
    queue: Mutex<VecDeque<usize>>,
    keys: tokio::sync::Mutex<HashMap<Url, [u8; 16]>>,
    lanes: Mutex<HashMap<usize, Lane>>,
    allowed: AtomicUsize,
    fetched: AtomicU64,
    last_byte: Mutex<Instant>,
    /// Renewals since the last piece that came.
    vain: AtomicU32,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
}

/// The lists of a film: for each strand its pieces.
struct Lists {
    strands: Vec<Vec<Piece>>,
    qualities: Vec<Quality>,
    chosen: Quality,
}

async fn text_of(
    client: &Client,
    who: &Who,
    u: &Url,
    opts: &Options,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> Result<(Url, String)> {
    let mut tries = 0;
    loop {
        let o = knock(client, u, Some(who.for_(u)), 0, true, opts, tx, stop).await;
        // For a list every "no" means that its time is over.
        let mut o = o.map_err(|t| match t {
            Trouble::Denied(403 | 404 | 410) => Error::LinkExpired,
            t => t.into_error(),
        })?;
        match rest_of(&mut o, vec![], opts, stop).await {
            Ok(t) => return Ok((o.url.clone(), t)),
            Err(Error::Unreachable(_)) if tries < 5 => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Everything a list says, after the first bytes of it.
pub(crate) async fn rest_of(
    o: &mut net::Opened,
    mut b: Vec<u8>,
    opts: &Options,
    stop: &CancellationToken,
) -> Result<String> {
    loop {
        let chunk = tokio::select! {
            _ = stop.cancelled() => return Err(Error::Cancelled),
            r = tokio::time::timeout(opts.silence_timeout, o.resp.chunk()) => r,
        };
        match chunk {
            Ok(Ok(Some(c))) => b.extend(c),
            Ok(Ok(None)) => return Ok(String::from_utf8_lossy(&b).into_owned()),
            Ok(Err(e)) => return Err(Error::Unreachable(net::explain(&e))),
            Err(_) => return Err(Error::Unreachable("the server went silent".into())),
        }
        if b.len() > LONGEST_LIST {
            return Err(Error::BadServer("its list has no end".into()));
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn lists(
    client: &Client,
    who: &Who,
    link: &Url,
    first: Option<(Url, String)>,
    height: Option<u32>,
    opts: &Options,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> Result<Lists> {
    let (at, text) = match first {
        Some(x) => x,
        None => text_of(client, who, link, opts, tx, stop).await?,
    };
    if !hls::is_list(text.as_bytes()) {
        return Err(Error::LinkExpired);
    }
    let m = match hls::read(&text, &at)? {
        List::Pieces(p) => {
            return Ok(Lists {
                strands: vec![p],
                qualities: vec![],
                chosen: Quality::default(),
            });
        }
        List::Master(m) => m,
    };
    let (variant, sound) = m.choose(height);
    let mut strands = vec![];
    let sound = sound.and_then(|s| s.url.as_ref());
    for u in [Some(&variant.url), sound.filter(|u| **u != variant.url)] {
        let Some(u) = u else { continue };
        let (at, text) = text_of(client, who, u, opts, tx, stop).await?;
        match hls::read(&text, &at)? {
            List::Pieces(p) => strands.push(p),
            List::Master(_) => return Err(Error::BadServer("a list of lists of lists".into())),
        }
    }
    Ok(Lists {
        strands,
        qualities: m.qualities(),
        chosen: variant.quality.clone(),
    })
}

fn shape(l: &Lists) -> Vec<(usize, u64)> {
    let long = |p: &[Piece]| p.iter().map(|p| p.seconds).sum::<f64>().round() as u64;
    l.strands.iter().map(|s| (s.len(), long(s))).collect()
}

/// All pieces and beginnings in the order in which they are wanted, and how
/// to join them.
fn layout(l: &Lists, dir: &Path) -> (Vec<Item>, Vec<Place>, Vec<Strand>) {
    let mut all: Vec<(f64, Item, Place)> = vec![];
    let mut strands = vec![];
    for (n, pieces) in l.strands.iter().enumerate() {
        let mut strand = Strand::default();
        let mut starts: Vec<Place> = vec![];
        let mut at = 0.0;
        for (i, p) in pieces.iter().enumerate() {
            let start = p.start.as_ref().map(|s| {
                starts.iter().position(|x| *x == **s).unwrap_or_else(|| {
                    let file = dir.join(format!("{n}-start{}", starts.len()));
                    starts.push((**s).clone());
                    strand.starts.push(file.clone());
                    let item = Item {
                        strand: n,
                        file,
                        seconds: 0.0,
                        size: AtomicU64::new(0),
                    };
                    all.push((-1.0, item, (**s).clone()));
                    starts.len() - 1
                })
            });
            let file = dir.join(format!("{n}-{i:06}"));
            strand.parts.push(Part {
                file: file.clone(),
                seconds: p.seconds,
                jump: p.jump,
                start,
                origin: p.place.range.map_or(0, |r| r.0),
            });
            let item = Item {
                strand: n,
                file,
                seconds: p.seconds,
                size: AtomicU64::new(0),
            };
            all.push((at, item, p.place.clone()));
            at += p.seconds;
        }
        strands.push(strand);
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut items = vec![];
    let mut places = vec![];
    for (_, i, p) in all {
        items.push(i);
        places.push(p);
    }
    (items, places, strands)
}

#[allow(clippy::too_many_arguments)]
async fn go(
    target: PathBuf,
    mut plan: Plan,
    first: Option<(Url, String)>,
    opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let link = parse_link(&plan.link)?;
    let who = Who::new(&link, &opts.session, &plan.site);
    let l = lists(&client, &who, &link, first, plan.height, &opts, &tx, &stop).await?;
    let now = shape(&l);
    if !plan.shape.is_empty() && plan.shape != now {
        return Err(Error::FileChanged);
    }
    plan.shape = now;

    let dir = storage::part_path(&target);
    std::fs::create_dir_all(&dir)?;
    let lock = std::fs::File::create(dir.join("lock"))?;
    if let Err(std::fs::TryLockError::WouldBlock) = lock.try_lock() {
        return Err(Error::AlreadyRunning);
    }
    let (items, places, strands) = layout(&l, &dir);
    let mut queue = VecDeque::new();
    let mut here = 0;
    for (i, item) in items.iter().enumerate() {
        match std::fs::metadata(&item.file) {
            Ok(m) if m.len() > 0 => {
                item.size.store(m.len(), Relaxed);
                here += m.len();
            }
            _ => queue.push_back(i),
        }
    }
    let seconds: f64 = l.strands[0].iter().map(|p| p.seconds).sum();
    let guess = (l.chosen.rate as f64 / 8.0 * seconds) as u64;
    if let Some(folder) = target.parent() {
        // Once as pieces, once joined.
        storage::check_space(folder, (guess * 2).saturating_sub(here))?;
    }
    save(&target, &plan)?;
    let name = target.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    tx.send_modify(|p| {
        p.name = name;
        p.path = Some(target.clone());
        p.can_resume = true;
        p.stream = true;
        p.received = here;
        p.resumed_from = here;
        p.size = (guess > here).then_some(guess);
        p.qualities = Arc::new(l.qualities.clone());
        p.quality = l.chosen.height;
    });

    let round = stop.child_token();
    let many = opts.per_server.min(opts.max_connections).clamp(1, MOST);
    let work = Arc::new(Work {
        limiter: Limiter::of(&opts),
        client,
        opts,
        who,
        link,
        height: plan.height,
        items,
        places: RwLock::new((0, places)),
        renewing: Default::default(),
        queue: Mutex::new(queue),
        keys: Default::default(),
        lanes: Default::default(),
        allowed: AtomicUsize::new(many),
        fetched: AtomicU64::new(0),
        last_byte: Mutex::new(Instant::now()),
        vain: AtomicU32::new(0),
        tx: tx.clone(),
        stop: round.clone(),
    });
    let r = work.clone().fetch_all(guess).await;
    let fetched = work.fetched.load(Relaxed);
    if stop.is_cancelled() {
        return Err(Error::Cancelled);
    }
    r?;

    tx.send_modify(|p| {
        p.phase = Phase::Checking;
        (p.speed, p.seconds_left, p.connections) = (0.0, None, 0);
        p.lanes.clear();
        p.size = Some(work.here());
        p.received = work.here();
        p.map = "9".repeat(64);
    });
    let (origin, over) = (net::origin(&work.link), work.opts.overwrite);
    drop(work);
    let to = target.clone();
    let (path, size) = spawn_blocking(move || -> Result<(PathBuf, u64)> {
        let film = dir.join("film");
        let needed: u64 = strands
            .iter()
            .flat_map(|s| &s.parts)
            .filter_map(|p| std::fs::metadata(&p.file).ok())
            .map(|m| m.len())
            .sum();
        storage::check_space(&dir, needed)?;
        let made = join::join(&strands, &film, &|| stop.is_cancelled())?;
        let mut to = to;
        if made.ending() != "mp4" {
            let name = to.with_extension(made.ending());
            let name = name.file_name().unwrap_or_default().to_string_lossy();
            to = storage::free_name(to.parent().unwrap_or(Path::new(".")), &name);
        }
        storage::mark_from_internet(&film, &origin);
        let size = std::fs::metadata(&film)?.len();
        let path = storage::publish(&film, &to, over)?;
        drop(lock);
        Ok((path, size))
    })
    .await
    .map_err(|e| Error::Disk(e.to_string()))??;
    storage::wipe_part(&target);
    tx.send_modify(|p| {
        p.phase = Phase::Done;
        p.path = Some(path.clone());
        (p.size, p.received) = (Some(size), size);
    });
    Ok(Finished {
        path,
        size,
        fetched,
        verified: false,
    })
}

impl Work {
    fn here(&self) -> u64 {
        self.items.iter().map(|i| i.size.load(Relaxed)).sum()
    }

    async fn fetch_all(self: Arc<Self>, guess: u64) -> Result<()> {
        let mut workers = JoinSet::new();
        let many = self.allowed.load(Relaxed);
        for n in 0..many.min(self.queue.lock().unwrap().len()) {
            let me = self.clone();
            workers.spawn(async move { me.worker(n).await });
        }
        let mut every = tokio::time::interval(Duration::from_millis(250));
        let mut seen = VecDeque::from([(Instant::now(), 0u64)]);
        let mut smooth = 0.0;
        let mut result = Ok(());
        loop {
            tokio::select! {
                done = workers.join_next() => match done {
                    None => {
                        // A piece may have been handed back after the others
                        // had gone home.
                        if result.is_err() || self.queue.lock().unwrap().is_empty() {
                            break;
                        }
                        let me = self.clone();
                        workers.spawn(async move { me.worker(0).await });
                    }
                    Some(r) => {
                        let r = r.map_err(|e| Error::Disk(e.to_string())).and_then(|r| r);
                        if let Err(e) = r && result.is_ok() {
                            result = Err(e);
                            self.stop.cancel();
                        }
                    }
                },
                _ = every.tick() => {
                    let now = Instant::now();
                    let total = self.fetched.load(Relaxed);
                    seen.push_back((now, total));
                    while seen.len() > 2 && now - seen[0].0 > Duration::from_millis(1500) {
                        seen.pop_front();
                    }
                    let dt = (now - seen[0].0).as_secs_f64().max(0.001);
                    let rate = (total - seen[0].1) as f64 / dt;
                    smooth = if smooth == 0.0 { rate } else { smooth * 0.8 + rate * 0.2 };
                    let silent = self.last_byte.lock().unwrap().elapsed();
                    if self.opts.offline_limit.is_some_and(|l| silent > l) {
                        result = Err(Error::Unreachable("no data for too long".into()));
                        self.stop.cancel();
                    }
                    self.publish(smooth, silent, guess);
                }
            }
        }
        result
    }

    fn publish(&self, speed: f64, silent: Duration, guess: u64) {
        let mut lanes: Vec<Lane> = self.lanes.lock().unwrap().values().cloned().collect();
        lanes.sort_by_key(|l| l.id);
        let moving: u64 = lanes.iter().map(|l| l.at).sum();
        // What the missing pieces will weigh, judging by the others.
        let count = self.items.iter().map(|i| i.strand + 1).max().unwrap_or(1);
        let mut sums = vec![(0u64, 0.0f64, 0.0f64); count];
        let mut cells = [(0u32, 0u32); 64];
        for (n, i) in self.items.iter().enumerate() {
            let size = i.size.load(Relaxed);
            let s = &mut sums[i.strand];
            s.2 += i.seconds;
            if size > 0 {
                s.0 += size;
                s.1 += i.seconds;
            }
            let c = &mut cells[n * 64 / self.items.len()];
            c.0 += (size > 0) as u32;
            c.1 += 1;
        }
        let here: u64 = sums.iter().map(|s| s.0).sum();
        let known: f64 = sums.iter().map(|s| s.1).sum();
        let judged: f64 = sums
            .iter()
            .filter(|s| s.1 > 0.0)
            .map(|s| s.0 as f64 / s.1 * s.2)
            .sum();
        let trust = if guess == 0 {
            1.0
        } else {
            (known / 60.0).min(1.0)
        };
        let size = judged * trust + guess as f64 * (1.0 - trust);
        let received = here + moving;
        let size = (known > 0.0 || guess > 0).then_some((size as u64).max(received));
        let cell = |c: (u32, u32)| match c {
            (_, 0) => None,
            (a, n) => Some((b'0' + (a * 9 / n) as u8) as char),
        };
        let mut last = '0';
        let map: String = cells
            .iter()
            .map(|c| {
                last = cell(*c).unwrap_or(last);
                last
            })
            .collect();
        self.tx.send_modify(|p| {
            p.phase = match silent {
                s if s > Duration::from_secs(4) => Phase::WaitingForInternet,
                _ if self.fetched.load(Relaxed) == 0 => Phase::Connecting,
                _ => Phase::Downloading,
            };
            p.speed = match p.phase {
                Phase::WaitingForInternet => 0.0,
                _ => speed,
            };
            p.received = received;
            p.size = size;
            let left = size.map(|s| (s - received) as f64 / p.speed.max(0.1));
            p.seconds_left = left.filter(|_| p.speed > 1.0).map(|s| s.ceil() as u64);
            p.connections = lanes.len();
            p.sources = vec![SourceInfo {
                host: self.link.host_str().unwrap_or("").into(),
                connections: lanes.len(),
                bytes: received,
                alive: true,
            }];
            p.lanes = lanes;
            p.map = map;
        });
    }

    async fn worker(&self, n: usize) -> Result<()> {
        loop {
            if self.stop.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if n >= self.allowed.load(Relaxed) {
                return Ok(()); // the server wants fewer; the others go on
            }
            let Some(i) = self.queue.lock().unwrap().pop_front() else {
                return Ok(());
            };
            let r = self.piece(n, i).await;
            self.lanes.lock().unwrap().remove(&n);
            r?;
        }
    }

    /// Until this piece is on the disk.
    async fn piece(&self, n: usize, i: usize) -> Result<()> {
        let (mut tries, mut misfits) = (0u32, 0);
        loop {
            let (age, place) = {
                let p = self.places.read().unwrap();
                (p.0, p.1[i].clone())
            };
            let got = tokio::select! {
                _ = self.stop.cancelled() => return Err(Error::Cancelled),
                r = self.bytes(n, &place) => r,
            };
            let pause = match got {
                Ok(b) => {
                    let file = self.items[i].file.clone();
                    let size = b.len() as u64;
                    spawn_blocking(move || {
                        let new = file.with_extension("new");
                        std::fs::write(&new, b)?;
                        std::fs::rename(new, file)
                    })
                    .await
                    .map_err(|e| Error::Disk(e.to_string()))??;
                    self.items[i].size.store(size, Relaxed);
                    self.vain.store(0, Relaxed);
                    return Ok(());
                }
                Err(Trouble::Fatal(Error::BadStream(s))) if misfits < 2 => {
                    misfits += 1; // a key and a piece that do not fit, maybe by chance
                    if misfits == 2 {
                        return Err(Error::BadStream(s));
                    }
                    Duration::from_millis(500)
                }
                Err(Trouble::Fatal(e)) => return Err(e),
                // Its address is too old. A new list has new ones.
                Err(Trouble::Denied(code)) => {
                    self.renew(age, code).await?;
                    continue;
                }
                Err(Trouble::Busy(asked)) => {
                    let few = (self.allowed.load(Relaxed) / 2).max(1);
                    self.allowed.store(few, Relaxed);
                    tries += 1;
                    if tries > 12 {
                        return Err(Error::ServerTrouble(429));
                    }
                    let long = Duration::from_secs(2u64.pow(tries.min(5)));
                    asked.unwrap_or(long).min(Duration::from_secs(120))
                }
                Err(Trouble::Server(code)) => {
                    tries += 1;
                    if tries > 8 {
                        return Err(Error::ServerTrouble(code));
                    }
                    Duration::from_millis(400) * 2u32.pow(tries.min(5))
                }
                // Without internet it simply waits.
                Err(Trouble::Network(_) | Trouble::Cut) => {
                    tries = (tries + 1).min(5);
                    (Duration::from_millis(250) * 2u32.pow(tries)).min(self.opts.longest_pause)
                }
            };
            tokio::select! {
                _ = self.stop.cancelled() => return Err(Error::Cancelled),
                _ = tokio::time::sleep(pause) => {}
            }
            // Somebody with less to do may take it after a server asked for less.
            if n >= self.allowed.load(Relaxed) {
                self.queue.lock().unwrap().push_front(i);
                return Ok(());
            }
        }
    }

    /// Ask for the list again, once for everybody who got a "no".
    async fn renew(&self, age: u32, code: u16) -> Result<()> {
        let _one = self.renewing.lock().await;
        if self.places.read().unwrap().0 != age {
            return Ok(()); // somebody else did it already
        }
        if self.vain.fetch_add(1, Relaxed) >= 2 {
            return Err(match code {
                401 | 407 => Error::LoginRequired,
                404 => Error::BadServer("a piece of the film is missing".into()),
                _ => Error::LinkExpired,
            });
        }
        let l = lists(
            &self.client,
            &self.who,
            &self.link,
            None,
            self.height,
            &self.opts,
            &self.tx,
            &self.stop,
        )
        .await?;
        let (items, places, _) = layout(&l, Path::new(""));
        let same = items.len() == self.items.len()
            && items
                .iter()
                .zip(&self.items)
                .all(|(a, b)| Some(a.file.as_os_str()) == b.file.file_name());
        if !same {
            return Err(Error::FileChanged);
        }
        let mut p = self.places.write().unwrap();
        *p = (age + 1, places);
        Ok(())
    }

    /// The bytes of one piece, ready to use.
    async fn bytes(&self, n: usize, p: &Place) -> std::result::Result<Vec<u8>, Trouble> {
        let range = p.range.map(|(a, b)| (a, Some(b)));
        let host = p.url.host_str().map(str::to_string);
        let lane = |at, to, host| Lane {
            id: n as u64,
            host,
            at,
            to,
            ..Default::default()
        };
        self.lanes.lock().unwrap().insert(n, lane(0, 1, None));
        let mut o = self
            .client
            .get(
                &p.url,
                Some(self.who.for_(&p.url)),
                range,
                None,
                self.opts.answer_timeout,
            )
            .await?;
        // A server that knows no parts sends everything.
        let whole = o.status.as_u16() == 200;
        let (mut skip, want) = match p.range {
            Some((a, b)) => (if whole { a } else { 0 }, Some(b - a)),
            None => (0, o.meta.size.filter(|_| whole)),
        };
        let began = Instant::now();
        let mut b: Vec<u8> = vec![];
        loop {
            let chunk = tokio::time::timeout(self.opts.silence_timeout, o.resp.chunk()).await;
            let Ok(Ok(chunk)) = chunk else {
                return Err(Trouble::Cut);
            };
            let Some(c) = chunk else { break };
            *self.last_byte.lock().unwrap() = Instant::now();
            self.fetched.fetch_add(c.len() as u64, Relaxed);
            let cut = (skip.min(c.len() as u64)) as usize;
            skip -= cut as u64;
            b.extend(&c[cut..]);
            if b.len() > LARGEST_PIECE {
                let s = "a piece without an end";
                return Err(Trouble::Fatal(Error::BadServer(s.into())));
            }
            let at = b.len() as u64;
            let mut l = lane(at, want.unwrap_or(at).max(at), host.clone());
            l.speed = at as f64 / began.elapsed().as_secs_f64().max(0.05);
            self.lanes.lock().unwrap().insert(n, l);
            self.limiter.pay(c.len() as u64).await;
            if p.range.is_some() && want.is_some_and(|w| at >= w) {
                b.truncate(want.unwrap_or(at) as usize);
                break;
            }
        }
        if b.is_empty() || want.is_some_and(|w| w != b.len() as u64) {
            return Err(Trouble::Cut);
        }
        if net::looks_like_html(&b) {
            return Err(Trouble::Denied(403)); // a page that says "no"
        }
        match &p.key {
            Some(k) => self.unlock(b, k).await,
            None => Ok(b),
        }
    }

    /// The list itself hands out this key, to everybody who can watch.
    async fn unlock(&self, mut b: Vec<u8>, k: &Key) -> std::result::Result<Vec<u8>, Trouble> {
        let key = {
            let mut keys = self.keys.lock().await;
            match keys.get(&k.url) {
                Some(k) => *k,
                None => {
                    let who = Some(self.who.for_(&k.url));
                    let wait = self.opts.answer_timeout;
                    let o = self.client.get(&k.url, who, None, None, wait).await;
                    let mut o = o.map_err(|t| match t {
                        // Who may not have the key may not have the film.
                        Trouble::Denied(_) => Trouble::Fatal(t.into_error()),
                        t => t,
                    })?;
                    let mut found = vec![];
                    while let Ok(Ok(Some(c))) = tokio::time::timeout(wait, o.resp.chunk()).await {
                        found.extend(c);
                        if found.len() > 16 {
                            break;
                        }
                    }
                    let found: [u8; 16] = found.try_into().map_err(|_| {
                        Trouble::Fatal(Error::BadStream("its key is not a key".into()))
                    })?;
                    keys.insert(k.url.clone(), found);
                    found
                }
            }
        };
        use aws_lc_rs::cipher::{
            AES_128, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey,
        };
        let iv = DecryptionContext::Iv128(k.iv.into());
        let open = UnboundCipherKey::new(&AES_128, &key)
            .and_then(PaddedBlockDecryptingKey::cbc_pkcs7)
            .and_then(|c| c.decrypt(&mut b, iv).map(|p| p.len()));
        match open {
            Ok(n) => {
                b.truncate(n);
                Ok(b)
            }
            Err(_) => {
                self.keys.lock().await.remove(&k.url);
                let s = "a piece does not fit its key";
                Err(Trouble::Fatal(Error::BadStream(s.into())))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_say_something() {
        let u = |s: &str| Url::parse(s).unwrap();
        let name = |given: Option<&str>, s: &str| name_for(given, &u(s), &u(s));
        let film = "https://cdn.a.com/v/Old%20Film/1080p/index.m3u8?x=1";
        assert_eq!(name(Some("فيلم: قديم"), film), "فيلم_ قديم.mp4");
        assert_eq!(name(Some("Film v1.2"), film), "Film v1.2.mp4");
        assert_eq!(name(Some("Film.mp4"), film), "Film.mp4");
        assert_eq!(name(None, film), "Old Film.mp4");
        assert_eq!(name(None, "https://a.com/lesson-3.m3u8"), "lesson-3.mp4");
        assert_eq!(name(None, "https://a.com/hls/master.m3u8"), "a.com.mp4");
    }

    #[test]
    fn cookies_stay_at_home() {
        let s = Session {
            headers: vec![
                ("Cookie".into(), "secret".into()),
                ("Referer".into(), "https://films.com/watch?user=me".into()),
            ],
            user_agent: Some("Browser".into()),
        };
        let link = Url::parse("https://cdn.a.com/list.m3u8").unwrap();
        let who = Who::new(&link, &s, &site_of(&s));
        let said = |u: &str| format!("{:?}", who.for_(&Url::parse(u).unwrap()));
        assert!(said("https://cdn.a.com/1.ts").contains("secret"));
        let away = said("https://other.net/1.ts");
        assert!(!away.contains("secret") && !away.contains("user=me"));
        assert!(away.contains("https://films.com/") && away.contains("Browser"));
    }
}
