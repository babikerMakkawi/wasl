//! Playing a file while it downloads. Players can read from a web address, so
//! this is a small web server on 127.0.0.1. It gives out only what was opened
//! for playing, under an address nobody can guess, and waits with the answer
//! until the bytes are really here. What a player waits for is fetched first.

use crate::engine::Peek;
use crate::torrent::Torrents;
use std::collections::HashMap;
use std::io::{Error as IoError, ErrorKind, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, tcp::OwnedReadHalf};
use tokio_util::sync::CancellationToken;

const CHUNK: usize = 256 * 1024;

/// Where the bytes come from right now. It changes when a download finishes.
#[derive(Clone)]
pub enum From {
    File(PathBuf),
    /// A download from the web that is running.
    Web(Peek),
    /// A file of a torrent that is running.
    Torrent(Arc<Torrents>, String, usize),
    /// Paused, or between two steps. Wait for something better.
    Nowhere,
}

struct Show {
    name: String,
    size: u64,
    from: Mutex<From>,
    closed: CancellationToken,
}

pub struct Theatre {
    listener: Mutex<Option<std::net::TcpListener>>,
    host: String,
    secret: String,
    shows: Mutex<HashMap<String, Arc<Show>>>,
    readers: AtomicU64,
}

impl Theatre {
    pub fn new() -> std::io::Result<Self> {
        let l = std::net::TcpListener::bind("127.0.0.1:0")?;
        l.set_nonblocking(true)?;
        let mut secret = [0u8; 16];
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| IoError::other("no random numbers"))?;
        Ok(Theatre {
            host: l.local_addr()?.to_string(),
            listener: Mutex::new(Some(l)),
            secret: crate::storage::hex(&secret),
            shows: Default::default(),
            readers: AtomicU64::new(1),
        })
    }

    /// Let players read this. `key`: any short name without special signs.
    /// Gives the address, which ends like the file's name.
    pub fn open(&self, key: &str, name: &str, size: u64, from: From) -> String {
        let show = Show {
            name: name.to_string(),
            size,
            from: Mutex::new(from),
            closed: CancellationToken::new(),
        };
        let old = self.shows.lock().unwrap().insert(key.into(), show.into());
        if let Some(o) = old {
            o.closed.cancel();
        }
        use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
        // Players look at the ending to know what it is.
        let ending = crate::filename::extension(name);
        let stem = name.strip_suffix(&format!(".{ending}")).unwrap_or(name);
        let stem = utf8_percent_encode(stem, NON_ALPHANUMERIC);
        format!("http://{}/{}/{key}/{stem}.{ending}", self.host, self.secret)
    }

    /// The bytes are somewhere else now. The player notices nothing.
    pub fn change(&self, key: &str, from: From) {
        if let Some(s) = self.shows.lock().unwrap().get(key) {
            *s.from.lock().unwrap() = from;
        }
    }

    pub fn close(&self, key: &str) {
        if let Some(s) = self.shows.lock().unwrap().remove(key) {
            s.closed.cancel();
        }
    }

    /// Answer players until the program ends. The second call returns at once.
    pub async fn serve(self: Arc<Self>) {
        let Some(l) = self.listener.lock().unwrap().take() else {
            return;
        };
        let Ok(l) = TcpListener::from_std(l) else {
            return;
        };
        loop {
            match l.accept().await {
                Ok((c, _)) => {
                    let me = self.clone();
                    tokio::spawn(async move {
                        let _ = me.answer(c).await;
                    });
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }

    /// A small file whole, for subtitles. Waits until it is here.
    pub async fn whole(&self, key: &str, most: u64) -> std::io::Result<Vec<u8>> {
        let show = self.shows.lock().unwrap().get(key).cloned();
        let show = show.filter(|s| s.size <= most).ok_or(ErrorKind::NotFound)?;
        let mut r = self.reader(show.clone());
        let mut all = vec![];
        while (all.len() as u64) < show.size {
            all.extend(r.next(all.len() as u64, CHUNK).await);
        }
        Ok(all)
    }

    /// Some bytes of it, as soon as they are here. They are fetched first.
    pub async fn part(&self, key: &str, at: u64, size: u64) -> std::io::Result<Vec<u8>> {
        let show = self.shows.lock().unwrap().get(key).cloned();
        let show = show
            .filter(|s| at + size <= s.size)
            .ok_or(ErrorKind::NotFound)?;
        let closed = show.closed.clone();
        let mut r = self.reader(show);
        let mut all: Vec<u8> = vec![];
        while (all.len() as u64) < size {
            let rest = (size - all.len() as u64).min(CHUNK as u64) as usize;
            let more = tokio::select! {
                _ = closed.cancelled() => return Err(ErrorKind::NotFound.into()),
                b = r.next(at + all.len() as u64, rest) => b,
            };
            all.extend(more);
        }
        all.truncate(size as usize);
        Ok(all)
    }

    fn reader(&self, show: Arc<Show>) -> Reader {
        Reader {
            show,
            key: self.readers.fetch_add(1, Relaxed),
            torrent: None,
            web: None,
        }
    }

    async fn answer(&self, c: TcpStream) -> std::io::Result<()> {
        let _ = c.set_nodelay(true);
        let (r, mut w) = c.into_split();
        let mut r = BufReader::new(r);
        loop {
            let ask = tokio::time::timeout(Duration::from_secs(60), question(&mut r)).await;
            let Ok(Ok(Some(q))) = ask else {
                return Ok(());
            };
            // Another web site cannot get here by renaming itself to 127.0.0.1.
            let show = q.host.eq(&self.host).then(|| self.find(&q.path)).flatten();
            let Some(show) = show else {
                let no = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                return w.write_all(no.as_bytes()).await;
            };
            let size = show.size;
            let range = q.range.map(|r| within(r, size));
            let (from, to) = match range {
                Some(None) => {
                    let no = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\n\
                         Content-Length: 0\r\n\r\n"
                    );
                    w.write_all(no.as_bytes()).await?;
                    continue;
                }
                Some(Some(r)) => r,
                None => (0, size),
            };
            let head = match q.range {
                Some(_) => format!(
                    "206 Partial Content\r\nContent-Range: bytes {from}-{}/{size}",
                    to - 1
                ),
                None => "200 OK".into(),
            };
            let head = format!(
                "HTTP/1.1 {head}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
                 Accept-Ranges: bytes\r\nCache-Control: no-store\r\n\r\n",
                media_type(&show.name),
                to - from
            );
            w.write_all(head.as_bytes()).await?;
            if q.head {
                continue;
            }
            let mut reader = self.reader(show.clone());
            let mut at = from;
            while at < to {
                let most = CHUNK.min((to - at) as usize);
                let data = tokio::select! {
                    d = reader.next(at, most) => d,
                    _ = gone(r.get_mut()) => return Ok(()),
                    _ = show.closed.cancelled() => return Ok(()),
                };
                tokio::select! {
                    r = w.write_all(&data) => r?,
                    _ = show.closed.cancelled() => return Ok(()),
                }
                at += data.len() as u64;
            }
        }
    }

    fn find(&self, path: &str) -> Option<Arc<Show>> {
        let mut p = path.strip_prefix('/')?.splitn(3, '/');
        let (secret, key) = (p.next()?, p.next()?);
        // Equally long for every wrong guess.
        let wrong = secret.bytes().zip(self.secret.bytes());
        let wrong = wrong.fold(0, |a, (x, y)| a | (x ^ y));
        if wrong != 0 || secret.len() != self.secret.len() {
            return None;
        }
        self.shows.lock().unwrap().get(key).cloned()
    }
}

struct Question {
    path: String,
    host: String,
    head: bool,
    range: Option<(Option<u64>, Option<u64>)>,
}

async fn question(r: &mut BufReader<OwnedReadHalf>) -> std::io::Result<Option<Question>> {
    let bad = || IoError::from(ErrorKind::InvalidData);
    let mut text = vec![];
    while !text.ends_with(b"\r\n\r\n") {
        if text.len() > 16 * 1024 {
            return Err(bad());
        }
        match r.read_u8().await {
            Ok(b) => text.push(b),
            Err(_) if text.is_empty() => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    let text = String::from_utf8(text).map_err(|_| bad())?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    if !matches!(method, "GET" | "HEAD") {
        return Err(bad());
    }
    let mut q = Question {
        path: path.into(),
        host: String::new(),
        head: method == "HEAD",
        range: None,
    };
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "host" => q.host = v.into(),
            "range" => {
                let part = v.strip_prefix("bytes=").and_then(|v| v.split_once('-'));
                q.range = part.map(|(a, b)| (a.parse().ok(), b.parse().ok()));
            }
            _ => {}
        }
    }
    Ok(Some(q))
}

/// The bytes a range means, [from, to). None: outside of the file.
fn within(r: (Option<u64>, Option<u64>), size: u64) -> Option<(u64, u64)> {
    let (a, b) = match r {
        (Some(a), Some(b)) => (a, b.saturating_add(1).min(size)),
        (Some(a), None) => (a, size),
        (None, Some(last)) => (size.saturating_sub(last), size),
        (None, None) => return None,
    };
    (a < b).then_some((a, b))
}

/// Ends when the player hangs up.
async fn gone(r: &mut OwnedReadHalf) {
    loop {
        // Looks without taking: the next question may be there already.
        let mut one = [0u8; 1];
        match r.peek(&mut one).await {
            Ok(0) | Err(_) => return,
            Ok(_) => tokio::time::sleep(Duration::from_millis(300)).await,
        }
    }
}

fn media_type(name: &str) -> &'static str {
    match crate::filename::extension(name).as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/avi",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" => "video/mpeg",
        "ts" => "video/mp2t",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "wma" => "audio/x-ms-wma",
        _ => "application/octet-stream",
    }
}

/// One place somebody reads from. Going away takes its wish with it.
struct Reader {
    show: Arc<Show>,
    key: u64,
    torrent: Option<(crate::torrent::Stream, u64)>,
    web: Option<Peek>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(p) = &self.web {
            p.unwish(self.key);
        }
    }
}

impl Reader {
    /// Some bytes from this place; waits as long as it takes.
    async fn next(&mut self, at: u64, most: usize) -> Vec<u8> {
        loop {
            let from = self.show.from.lock().unwrap().clone();
            let (data, nap) = match from {
                From::File(p) => (read_file(p, at, most).await, 200),
                From::Web(p) => {
                    p.wish(self.key, at);
                    let d = p.read(at, most).await;
                    self.web = Some(p);
                    (d, 60)
                }
                From::Torrent(t, hash, file) => {
                    (self.read_torrent(&t, &hash, file, at, most).await, 100)
                }
                From::Nowhere => (None, 200),
            };
            match data {
                Some(d) if !d.is_empty() => return d,
                _ => tokio::time::sleep(Duration::from_millis(nap)).await,
            }
        }
    }

    async fn read_torrent(
        &mut self,
        t: &Torrents,
        hash: &str,
        file: usize,
        at: u64,
        most: usize,
    ) -> Option<Vec<u8>> {
        if self.torrent.is_none() {
            self.torrent = Some((t.reader(hash, file).await?, u64::MAX));
        }
        let (s, pos) = self.torrent.as_mut()?;
        let mut buf = vec![0; most];
        let read = async {
            if *pos != at {
                s.seek(SeekFrom::Start(at)).await?;
                *pos = at;
            }
            s.read(&mut buf).await
        };
        // The torrent may be paused or finished meanwhile; then look again.
        match tokio::time::timeout(Duration::from_secs(2), read).await {
            Ok(Ok(n)) if n > 0 => {
                *pos += n as u64;
                buf.truncate(n);
                Some(buf)
            }
            Err(_) => None, // keeps its place in the queue
            _ => {
                self.torrent = None;
                None
            }
        }
    }
}

async fn read_file(p: PathBuf, at: u64, most: usize) -> Option<Vec<u8>> {
    let r = tokio::task::spawn_blocking(move || {
        // Open only for a moment, so the file can be moved or deleted.
        let mut f = std::fs::File::open(p)?;
        f.seek(SeekFrom::Start(at))?;
        let mut buf = vec![0; most];
        let n = f.read(&mut buf)?;
        buf.truncate(n);
        Ok::<_, IoError>(buf)
    });
    r.await.ok()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(within((Some(2), Some(4)), 10), Some((2, 5)));
        assert_eq!(within((Some(2), None), 10), Some((2, 10)));
        assert_eq!(within((None, Some(3)), 10), Some((7, 10)));
        assert_eq!(within((Some(2), Some(99)), 10), Some((2, 10)));
        for no in [
            (Some(10), None),
            (Some(5), Some(4)),
            (None, None),
            (None, Some(0)),
        ] {
            assert_eq!(within(no, 10), None);
        }
    }

    async fn get(addr: &str, ask: &str) -> String {
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(ask.as_bytes()).await.unwrap();
        let mut all = vec![];
        let read = c.read_to_end(&mut all);
        let _ = tokio::time::timeout(Duration::from_millis(400), read).await;
        String::from_utf8_lossy(&all).into_owned()
    }

    #[tokio::test]
    async fn only_who_knows_the_address() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.mp4");
        std::fs::write(&file, "0123456789").unwrap();
        let t = Arc::new(Theatre::new().unwrap());
        tokio::spawn(t.clone().serve());
        let url = t.open("1-0", "فيلم a.mp4", 10, From::File(file));
        assert!(url.ends_with(".mp4") && url.is_ascii(), "{url}");
        let host = t.host.clone();
        let path = url.strip_prefix(&format!("http://{host}")).unwrap();
        let ask = |path: &str, host: &str, more: &str| {
            format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{more}\r\n")
        };
        let r = get(&host, &ask(path, &host, "Range: bytes=3-5\r\n")).await;
        assert!(
            r.starts_with("HTTP/1.1 206") && r.ends_with("\r\n\r\n345"),
            "{r}"
        );
        assert!(r.contains("Content-Range: bytes 3-5/10") && r.contains("video/mp4"));
        let r = get(&host, &ask(path, &host, "")).await;
        assert!(r.starts_with("HTTP/1.1 200") && r.ends_with("0123456789"));
        let r = get(&host, &ask(path, &host, "Range: bytes=50-\r\n")).await;
        assert!(r.starts_with("HTTP/1.1 416"));
        // Another name for this computer, a wrong secret, something not open.
        let wrong = path.replace(&t.secret, &"0".repeat(32));
        for (p, h) in [(path, "evil.example"), (&wrong, &host), ("/", &host)] {
            assert!(
                get(&host, &ask(p, h, "")).await.starts_with("HTTP/1.1 404"),
                "{p}"
            );
        }
        t.close("1-0");
        assert!(
            get(&host, &ask(path, &host, ""))
                .await
                .starts_with("HTTP/1.1 404")
        );
    }
}
