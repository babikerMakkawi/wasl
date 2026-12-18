//! Web seeds: torrents whose pieces also lie on an ordinary web server. The
//! Internet Archive works only this way; it does not share its torrents itself.
//!
//! `librqbit` knows only people. So this is a small "person" on 127.0.0.1 that
//! claims to have everything, fetches what it is asked for from the web server,
//! compares it with the fingerprint and passes it on.

use crate::net::{self, Client, Trouble};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, tcp::OwnedReadHalf};
use tokio::sync::{OnceCell, Semaphore, mpsc};
use tokio::task::JoinHandle;
use url::Url;

/// Helpers side by side; each works on other pieces.
const HELPERS: usize = 4;
/// Connections to the web server, never more than for a normal download.
const CONNECTIONS: usize = 6;
/// Servers that only give whole files are fine for small files.
const SMALL: u64 = 32 << 20;
const ANSWER: Duration = Duration::from_secs(30);
/// Pieces one helper keeps ready.
const READY: usize = 6;

#[derive(Clone, Debug)]
pub(crate) struct WebFile {
    /// As in the torrent, not made safe for the disk.
    pub path: Vec<String>,
    pub size: u64,
    pub pad: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub hash: [u8; 20],
    pub name: String,
    pub single: bool,
    pub files: Vec<WebFile>,
    pub piece: u64,
    /// 20 bytes for each piece.
    pub sums: Vec<u8>,
    pub servers: Vec<String>,
}

/// Runs until it is dropped.
pub(crate) struct Webseed {
    pub peers: Vec<SocketAddr>,
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Webseed {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl Webseed {
    /// None: there is no usable web server.
    pub async fn start(s: Arc<Source>) -> Option<Self> {
        let web = |u: &String| u.starts_with("http://") || u.starts_with("https://");
        if !s.servers.iter().any(web) {
            return None;
        }
        let shared = Arc::new(Shared::new(s)?);
        let (mut peers, mut tasks) = (vec![], vec![]);
        for _ in 0..HELPERS {
            let l = TcpListener::bind("127.0.0.1:0").await.ok()?;
            peers.push(l.local_addr().ok()?);
            tasks.push(tokio::spawn(listen(l, shared.clone())));
        }
        Some(Webseed {
            peers,
            shared,
            tasks,
        })
    }

    /// Helpers that are connected right now.
    pub fn busy(&self) -> usize {
        self.shared.connected.load(Relaxed)
    }

    /// Files that cannot be completed from the web server: changed or gone, or
    /// with a piece that reaches into such a file.
    pub fn lost(&self) -> Vec<usize> {
        let s = &self.shared;
        let bad = s.bad.lock().unwrap();
        if bad.is_empty() {
            return vec![];
        }
        let hurt = |i: &usize| s.range(*i).is_some_and(|mut r| r.any(|p| bad.contains(&p)));
        (0..s.s.files.len()).filter(hurt).collect()
    }
}

async fn listen(l: TcpListener, shared: Arc<Shared>) {
    // One at a time is enough: only our own library knows the address.
    loop {
        let Ok((c, from)) = l.accept().await else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        if from.ip().is_loopback() {
            let _ = c.set_nodelay(true);
            let _ = talk(c, shared.clone()).await;
        }
    }
}

type Piece = Arc<OnceCell<Option<Arc<Vec<u8>>>>>;

struct Shared {
    s: Arc<Source>,
    /// Where each file begins, counted over all files.
    starts: Vec<u64>,
    total: u64,
    client: Client,
    connections: Semaphore,
    connected: AtomicUsize,
    /// Pieces nobody should ask for again.
    bad: Mutex<HashSet<u32>>,
    /// Where a file was found after following redirects.
    found: Mutex<HashMap<usize, Url>>,
    /// Small files from servers that only give whole files.
    whole: Mutex<VecDeque<(usize, Arc<Vec<u8>>)>>,
}

enum Miss {
    /// Worth another try.
    Later,
    /// Not there, or not what it was.
    Gone,
}

impl Shared {
    fn new(s: Arc<Source>) -> Option<Self> {
        let mut total = 0;
        let starts = s.files.iter().map(|f| {
            let at = total;
            total += f.size;
            at
        });
        let starts = starts.collect();
        if s.piece == 0 || s.sums.len() as u64 / 20 != total.div_ceil(s.piece) {
            return None;
        }
        Some(Shared {
            starts,
            total,
            client: Client::new(Duration::from_secs(15)).ok()?,
            connections: Semaphore::new(CONNECTIONS),
            connected: AtomicUsize::new(0),
            bad: Default::default(),
            found: Default::default(),
            whole: Default::default(),
            s,
        })
    }

    fn pieces(&self) -> u32 {
        (self.s.sums.len() / 20) as u32
    }

    /// The parts of files that a piece is made of: file, from, length.
    fn parts(&self, piece: u32) -> Vec<(usize, u64, u64)> {
        let from = piece as u64 * self.s.piece;
        let to = (from + self.s.piece).min(self.total);
        let mut out = vec![];
        // The first file that ends after `from`.
        let first = self.starts.partition_point(|s| *s <= from).max(1) - 1;
        for i in first..self.s.files.len() {
            let (a, b) = (self.starts[i], self.starts[i] + self.s.files[i].size);
            if a >= to {
                break;
            }
            let (x, y) = (from.max(a), to.min(b));
            if x < y {
                out.push((i, x - a, y - x));
            }
        }
        out
    }

    /// The pieces a file is in. None: it is empty.
    fn range(&self, file: usize) -> Option<std::ops::RangeInclusive<u32>> {
        let (from, size) = (self.starts[file], self.s.files[file].size);
        let last = from + size.checked_sub(1)?;
        Some((from / self.s.piece) as u32..=(last / self.s.piece) as u32)
    }

    fn lose(&self, file: usize) {
        if let Some(r) = self.range(file) {
            self.bad.lock().unwrap().extend(r);
        }
    }

    fn is_bad(&self, piece: u32) -> bool {
        self.bad.lock().unwrap().contains(&piece)
    }

    /// None: this piece cannot be had here.
    async fn fetch(&self, piece: u32) -> Option<Arc<Vec<u8>>> {
        let want = &self.s.sums[piece as usize * 20..][..20];
        let parts = self.parts(piece);
        let mut wrong = 0;
        let mut nap = 1;
        loop {
            let mut data = Vec::with_capacity(self.s.piece as usize);
            let mut later = false;
            for &(file, from, len) in &parts {
                if self.s.files[file].pad {
                    data.resize(data.len() + len as usize, 0);
                    continue;
                }
                let _turn = self.connections.acquire().await.ok()?;
                match self.part(file, from, len, wrong).await {
                    Ok(d) => data.extend_from_slice(&d),
                    Err(Miss::Gone) => {
                        self.lose(file);
                        return None;
                    }
                    Err(Miss::Later) => {
                        later = true;
                        break;
                    }
                }
            }
            if later {
                tokio::time::sleep(Duration::from_secs(nap)).await;
                nap = (nap * 2).min(60);
                continue;
            }
            if sha1(&data) == *want {
                return Some(Arc::new(data));
            }
            wrong += 1;
            if wrong > self.s.servers.len().min(2) {
                // The same wrong bytes again: the file was changed.
                let mut real = parts.iter().filter(|p| !self.s.files[p.0].pad);
                match (real.next(), real.next()) {
                    (Some(p), None) => self.lose(p.0),
                    // Nobody knows which of them it was.
                    _ => drop(self.bad.lock().unwrap().insert(piece)),
                }
                return None;
            }
            // Perhaps another server has the right one.
            self.found.lock().unwrap().clear();
        }
    }

    async fn part(&self, file: usize, from: u64, len: u64, skip: usize) -> Result<Vec<u8>, Miss> {
        let cached = |w: &VecDeque<(usize, Arc<Vec<u8>>)>| {
            w.iter().find(|(f, _)| *f == file).map(|(_, d)| d.clone())
        };
        if let Some(d) = cached(&self.whole.lock().unwrap()) {
            return Ok(d[from as usize..(from + len) as usize].to_vec());
        }
        let found = self.found.lock().unwrap().get(&file).cloned();
        let n = self.s.servers.len();
        let servers = (0..n).map(|i| &self.s.servers[(i + skip) % n]);
        let all = servers.filter_map(|s| self.address(s, file));
        let mut answer = Miss::Gone;
        for url in found.into_iter().chain(all) {
            match self.part_from(&url, file, from, len).await {
                Ok(d) => return Ok(d),
                Err(Miss::Later) => answer = Miss::Later,
                Err(Miss::Gone) => {}
            }
            self.found.lock().unwrap().remove(&file);
        }
        Err(answer)
    }

    async fn part_from(
        &self,
        url: &Url,
        file: usize,
        from: u64,
        len: u64,
    ) -> Result<Vec<u8>, Miss> {
        let size = self.s.files[file].size;
        let range = Some((from, Some(from + len)));
        let a = self.client.get(url, None, range, None, ANSWER).await;
        let mut a = a.map_err(|t| match t {
            Trouble::Denied(_) | Trouble::Fatal(_) => Miss::Gone,
            _ => Miss::Later,
        })?;
        if a.meta.encoding.is_some() || a.meta.size.is_some_and(|s| s != size) {
            return Err(Miss::Gone); // a page that says "not found", or a new file
        }
        let whole = a.status != reqwest::StatusCode::PARTIAL_CONTENT;
        if whole && size > SMALL {
            return Err(Miss::Gone);
        }
        let need = if whole { size } else { len } as usize;
        let mut data = Vec::with_capacity(need);
        while data.len() < need {
            match tokio::time::timeout(ANSWER, a.resp.chunk()).await {
                Ok(Ok(Some(b))) => data.extend_from_slice(&b),
                Ok(Ok(None)) => break,
                _ => return Err(Miss::Later),
            }
        }
        if data.len() < need {
            return Err(Miss::Later);
        }
        data.truncate(need);
        self.found.lock().unwrap().insert(file, a.url.clone());
        if !whole {
            return Ok(data);
        }
        let part = data[from as usize..(from + len) as usize].to_vec();
        let mut w = self.whole.lock().unwrap();
        w.push_back((file, Arc::new(data)));
        while w.iter().map(|(_, d)| d.len() as u64).sum::<u64>() > 2 * SMALL {
            w.pop_front();
        }
        Ok(part)
    }

    /// Where a file lies on a web server (BEP 19).
    fn address(&self, server: &str, file: usize) -> Option<Url> {
        use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
        const KEEP: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'.')
            .remove(b'_')
            .remove(b'~');
        let enc = |s: &str| utf8_percent_encode(s, KEEP).to_string();
        let mut u = server.to_string();
        if !self.s.single {
            if !u.ends_with('/') {
                u.push('/');
            }
            u += &enc(&self.s.name);
            for p in &self.s.files[file].path {
                u.push('/');
                u += &enc(p);
            }
        } else if u.ends_with('/') {
            u += &enc(&self.s.name);
        }
        let u = Url::parse(&u).ok()?;
        matches!(u.scheme(), "http" | "https").then_some(u)
    }
}

fn sha1(data: &[u8]) -> [u8; 20] {
    use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
    let d = digest(&SHA1_FOR_LEGACY_USE_ONLY, data);
    d.as_ref().try_into().expect("SHA-1 has 20 bytes")
}

// ------------------------------------------- the language of the torrents

const HELLO: &[u8; 20] = b"\x13BitTorrent protocol";
const UNCHOKE: u8 = 1;
const BITFIELD: u8 = 5;
const REQUEST: u8 = 6;
const PIECE: u8 = 7;

/// Counts a connection as long as it lives.
struct Here(Arc<Shared>);
impl Drop for Here {
    fn drop(&mut self) {
        self.0.connected.fetch_sub(1, Relaxed);
    }
}

async fn talk(c: TcpStream, shared: Arc<Shared>) -> std::io::Result<()> {
    let wrong = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let (mut r, mut w) = c.into_split();
    let mut hello = [0u8; 68];
    tokio::time::timeout(Duration::from_secs(10), r.read_exact(&mut hello)).await??;
    if &hello[..20] != HELLO || hello[28..48] != shared.s.hash {
        return Err(wrong());
    }
    // No extras (the eight zeros), and a name of our own.
    let mut mine = Vec::with_capacity(68);
    mine.extend_from_slice(HELLO);
    mine.extend_from_slice(&[0; 8]);
    mine.extend_from_slice(&shared.s.hash);
    mine.extend_from_slice(b"-WASLWEB-");
    mine.extend_from_slice(&[b'0'; 11]);
    let n = shared.pieces();
    let mut have = vec![0u8; n.div_ceil(8) as usize];
    for p in (0..n).filter(|p| !shared.is_bad(*p)) {
        have[p as usize / 8] |= 0x80 >> (p % 8);
    }
    mine.extend_from_slice(&(have.len() as u32 + 1).to_be_bytes());
    mine.push(BITFIELD);
    mine.extend_from_slice(&have);
    mine.extend_from_slice(&[0, 0, 0, 1, UNCHOKE]);
    w.write_all(&mine).await?;

    shared.connected.fetch_add(1, Relaxed);
    let _here = Here(shared.clone());
    let (tx, mut asked) = mpsc::channel::<(u32, u32, u32, Piece)>(1024);
    let reader = listen_to(r, shared.clone(), tx);
    let writer = async {
        let mut alive = tokio::time::interval(Duration::from_secs(4));
        while let Some((index, begin, len, piece)) = asked.recv().await {
            // A slow web server is no reason to hang up.
            let data = loop {
                tokio::select! {
                    d = piece.get_or_init(|| shared.fetch(index)) => break d.clone(),
                    _ = alive.tick() => w.write_all(&[0; 4]).await?,
                }
            };
            let data = data.ok_or_else(wrong)?;
            let part = (begin as usize..begin as usize + len as usize).clone();
            let part = data.get(part).ok_or_else(wrong)?;
            let mut head = [0u8; 13];
            head[..4].copy_from_slice(&(len + 9).to_be_bytes());
            head[4] = PIECE;
            head[5..9].copy_from_slice(&index.to_be_bytes());
            head[9..].copy_from_slice(&begin.to_be_bytes());
            w.write_all(&head).await?;
            w.write_all(part).await?;
        }
        Ok(())
    };
    tokio::select! {
        r = reader => r,
        r = writer => r,
    }
}

/// Read what is asked for, and begin to fetch it before it is its turn.
async fn listen_to(
    mut r: OwnedReadHalf,
    shared: Arc<Shared>,
    tx: mpsc::Sender<(u32, u32, u32, Piece)>,
) -> std::io::Result<()> {
    let wrong = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let mut ready: VecDeque<(u32, Piece)> = VecDeque::new();
    // Fetches end together with the connection.
    let mut early = tokio::task::JoinSet::new();
    let mut body = vec![];
    loop {
        let len = r.read_u32().await? as usize;
        if len > 1 << 20 {
            return Err(wrong());
        }
        body.resize(len, 0);
        r.read_exact(&mut body).await?;
        if len != 13 || body[0] != REQUEST {
            continue; // "I am interested", "I have this now", ...
        }
        let num = |i: usize| u32::from_be_bytes(body[i..i + 4].try_into().expect("four bytes"));
        let (index, begin, size) = (num(1), num(5), num(9));
        if index >= shared.pieces() || size > 1 << 17 || shared.is_bad(index) {
            return Err(wrong());
        }
        let known = ready.iter().find(|(i, _)| *i == index);
        let piece = match known.map(|(_, p)| p.clone()) {
            Some(p) => p,
            None => {
                let p = Piece::default();
                let (s, q) = (shared.clone(), p.clone());
                early.spawn(async move {
                    q.get_or_init(|| s.fetch(index)).await;
                });
                ready.push_back((index, p.clone()));
                if ready.len() > READY {
                    ready.pop_front();
                }
                p
            }
        };
        while early.try_join_next().is_some() {}
        if tx.send((index, begin, size, piece)).await.is_err() {
            return Ok(());
        }
    }
}

/// A small file from the web, whole. For torrent files and lists.
pub(crate) async fn small_file(client: &Client, url: &Url, most: u64) -> crate::Result<Vec<u8>> {
    let a = client.get(url, None, None, None, Duration::from_secs(20));
    let mut a = a.await.map_err(net::Trouble::into_error)?;
    let cut = || crate::Error::Unreachable("the connection was cut".into());
    let mut data = vec![];
    loop {
        let next = tokio::time::timeout(Duration::from_secs(20), a.resp.chunk());
        match next.await {
            Ok(Ok(Some(b))) => data.extend_from_slice(&b),
            Ok(Ok(None)) => break,
            _ => return Err(cut()),
        }
        if data.len() as u64 > most {
            return Err(crate::Error::BadServer("the answer is far too long".into()));
        }
    }
    if a.meta.size.is_some_and(|s| s != data.len() as u64) {
        return Err(cut());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(single: bool, files: &[(&[&str], u64, bool)], piece: u64, server: &str) -> Shared {
        let files: Vec<_> = files
            .iter()
            .map(|(p, size, pad)| WebFile {
                path: p.iter().map(|s| s.to_string()).collect(),
                size: *size,
                pad: *pad,
            })
            .collect();
        let total: u64 = files.iter().map(|f| f.size).sum();
        Shared::new(Arc::new(Source {
            hash: [0; 20],
            name: "My film".into(),
            single,
            files,
            piece,
            sums: vec![0; total.div_ceil(piece) as usize * 20],
            servers: vec![server.into()],
        }))
        .unwrap()
    }

    #[test]
    fn addresses() {
        let at = |single, server: &str| {
            let s = shared(single, &[(&["a b", "ü#?.mp4"], 5, false)], 4, server);
            s.address(server, 0).map(|u| u.to_string())
        };
        let full = "http://x.org/d/My%20film/a%20b/%C3%BC%23%3F.mp4";
        assert_eq!(at(false, "http://x.org/d/").unwrap(), full);
        assert_eq!(at(false, "http://x.org/d").unwrap(), full);
        assert_eq!(
            at(true, "http://x.org/d/").unwrap(),
            "http://x.org/d/My%20film"
        );
        assert_eq!(
            at(true, "http://x.org/f.iso").unwrap(),
            "http://x.org/f.iso"
        );
        assert_eq!(at(true, "ftp://x.org/f.iso"), None);
        assert_eq!(
            at(false, "https://x.org/w.php?p=/").unwrap(),
            "https://x.org/w.php?p=/My%20film/a%20b/%C3%BC%23%3F.mp4"
        );
    }

    #[test]
    fn pieces_and_files() {
        let files: [(&[&str], u64, bool); 5] = [
            (&["a"], 5, false),
            (&["pad"], 3, true),
            (&["empty"], 0, false),
            (&["b"], 9, false),
            (&["c"], 1, false),
        ];
        let s = shared(false, &files, 4, "http://x/");
        let all: Vec<_> = (0..s.pieces()).map(|p| s.parts(p)).collect();
        assert_eq!(
            all,
            [
                vec![(0, 0, 4)],
                vec![(0, 4, 1), (1, 0, 3)],
                vec![(3, 0, 4)],
                vec![(3, 4, 4)],
                vec![(3, 8, 1), (4, 0, 1)],
            ]
        );
        s.lose(3);
        assert_eq!(
            (0..5).filter(|p| s.is_bad(*p)).collect::<Vec<_>>(),
            [2, 3, 4]
        );
    }
}
