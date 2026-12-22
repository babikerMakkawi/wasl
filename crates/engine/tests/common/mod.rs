//! A web server that misbehaves on purpose.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed * 2 + 1;
    let mut v = Vec::with_capacity(n + 8);
    while v.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(n);
    v
}

#[derive(Clone)]
pub struct Rules {
    pub data: Arc<Vec<u8>>,
    pub ranges: bool,
    pub send_length: bool,
    pub etag: Option<String>,
    /// Like a server farm: every request gets another tag.
    pub rotating_etag: bool,
    pub modified: Option<String>,
    pub type_: String,
    pub headers: Vec<(String, String)>,
    /// Cut every connection after this many body bytes.
    pub cut_after: Option<usize>,
    /// Bytes per second for each connection.
    pub rate: Option<usize>,
    /// Bytes per second for single requests, by request number.
    pub slow: HashMap<u64, usize>,
    /// Request numbers that go silent after 10 KB.
    pub hang: Vec<u64>,
    /// (limit, status) when too many connections are open.
    pub max_open: Option<(usize, u16)>,
    /// `/link` redirects to `/file?t=N`. Each N works for this many requests.
    pub uses_per_token: Option<u64>,
    /// `/link` stops handing out tokens.
    pub link_dead: bool,
    /// Answer 200 with a web page.
    pub web_page: bool,
    /// Serve wrong bytes for requests longer than this.
    pub lie_above: Option<usize>,
    pub redirect: Option<String>,
    pub fail_every: Option<(u64, u16)>,
}

impl Rules {
    pub fn new(data: Vec<u8>) -> Self {
        Rules {
            data: Arc::new(data),
            ranges: true,
            send_length: true,
            etag: Some("\"v1\"".into()),
            rotating_etag: false,
            modified: Some("Tue, 01 Dec 2026 10:00:00 GMT".into()),
            type_: "application/octet-stream".into(),
            headers: vec![],
            cut_after: None,
            rate: None,
            slow: HashMap::new(),
            hang: vec![],
            max_open: None,
            uses_per_token: None,
            link_dead: false,
            web_page: false,
            lie_above: None,
            redirect: None,
            fail_every: None,
        }
    }
}

pub struct Server {
    pub port: u16,
    pub rules: Arc<Mutex<Rules>>,
    /// Like pulling the cable.
    pub down: Arc<AtomicBool>,
    pub sent: Arc<AtomicU64>,
    pub requests: Arc<AtomicU64>,
    pub open: Arc<AtomicUsize>,
    pub peak: Arc<AtomicUsize>,
    pub heads: Arc<Mutex<Vec<String>>>,
    tokens: Arc<Mutex<(u64, HashMap<u64, u64>)>>,
}

impl Server {
    pub async fn start(rules: Rules) -> Arc<Server> {
        Self::start_on(rules, 0).await
    }
    pub async fn start_on(rules: Rules, port: u16) -> Arc<Server> {
        let l = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let s = Arc::new(Server {
            port: l.local_addr().unwrap().port(),
            rules: Arc::new(Mutex::new(rules)),
            down: Default::default(),
            sent: Default::default(),
            requests: Default::default(),
            open: Default::default(),
            peak: Default::default(),
            heads: Default::default(),
            tokens: Default::default(),
        });
        let me = s.clone();
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let me = me.clone();
                if me.down.load(SeqCst) {
                    drop(c);
                    continue;
                }
                tokio::spawn(async move {
                    let _ = me.serve(c).await;
                });
            }
        });
        s
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/{path}", self.port)
    }
    pub fn sent(&self) -> u64 {
        self.sent.load(SeqCst)
    }
    pub fn set(&self, f: impl FnOnce(&mut Rules)) {
        f(&mut self.rules.lock().unwrap())
    }

    async fn serve(&self, mut c: TcpStream) -> std::io::Result<()> {
        c.set_nodelay(true)?;
        loop {
            let mut head = Vec::new();
            let mut b = [0u8; 2048];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = c.read(&mut b).await?;
                if n == 0 {
                    return Ok(());
                }
                head.extend_from_slice(&b[..n]);
            }
            if self.down.load(SeqCst) {
                return Ok(());
            }
            let open = self.open.fetch_add(1, SeqCst) + 1;
            self.peak.fetch_max(open, SeqCst);
            let r = self
                .answer(&mut c, &String::from_utf8_lossy(&head), open)
                .await;
            self.open.fetch_sub(1, SeqCst);
            if !r? {
                return Ok(());
            }
        }
    }

    /// True: the connection can be used again.
    async fn answer(&self, c: &mut TcpStream, head: &str, open: usize) -> std::io::Result<bool> {
        let no = self.requests.fetch_add(1, SeqCst) + 1;
        self.heads.lock().unwrap().push(head.to_string());
        let r = self.rules.lock().unwrap().clone();
        let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
        let get = |k: &str| {
            head.lines().find_map(|l| {
                let (a, b) = l.split_once(':')?;
                a.eq_ignore_ascii_case(k).then(|| b.trim().to_string())
            })
        };
        let simple = |code: u16, extra: &str, body: &str| {
            format!(
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                body.len()
            )
        };
        if let Some(to) = &r.redirect {
            c.write_all(simple(302, &format!("Location: {to}\r\n"), "").as_bytes())
                .await?;
            return Ok(true);
        }
        if let Some((n, code)) = r.fail_every
            && no.is_multiple_of(n)
        {
            c.write_all(simple(code, "", "oops").as_bytes()).await?;
            return Ok(true);
        }
        if let Some((max, code)) = r.max_open
            && open > max
        {
            c.write_all(simple(code, "", "too many").as_bytes()).await?;
            return Ok(true);
        }
        if path.starts_with("/link") {
            if r.link_dead {
                c.write_all(simple(403, "", "expired").as_bytes()).await?;
                return Ok(true);
            }
            let t = {
                let mut t = self.tokens.lock().unwrap();
                t.0 += 1;
                let n = t.0;
                t.1.insert(n, r.uses_per_token.unwrap_or(u64::MAX));
                n
            };
            c.write_all(simple(302, &format!("Location: /file.bin?t={t}\r\n"), "").as_bytes())
                .await?;
            return Ok(true);
        }
        if let Some(t) = path.split("?t=").nth(1) {
            let ok = {
                let mut all = self.tokens.lock().unwrap();
                match all.1.get_mut(&t.parse().unwrap_or(0)) {
                    Some(left) if *left > 0 => {
                        *left -= 1;
                        true
                    }
                    _ => false,
                }
            };
            if !ok {
                c.write_all(simple(403, "", "expired").as_bytes()).await?;
                return Ok(true);
            }
        }
        if r.web_page {
            let page = "<!DOCTYPE html><html>Please sign in</html>";
            c.write_all(simple(200, "Content-Type: text/html; charset=utf-8\r\n", page).as_bytes())
                .await?;
            return Ok(true);
        }
        let total = r.data.len();
        let tag = if r.rotating_etag {
            Some(format!("\"node{no}\""))
        } else {
            r.etag.clone()
        };
        let mut range = get("range").filter(|_| r.ranges).and_then(|v| {
            let (a, b) = v.strip_prefix("bytes=")?.split_once('-')?;
            Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()))
        });
        if let Some(i) = get("if-range")
            && Some(&i) != tag.as_ref()
        {
            range = None;
        }
        let (status, a, b) = match range {
            Some((a, _)) if a >= total => {
                c.write_all(
                    simple(416, &format!("Content-Range: bytes */{total}\r\n"), "").as_bytes(),
                )
                .await?;
                return Ok(true);
            }
            Some((a, b)) => (206, a, b.map_or(total, |b| (b + 1).min(total))),
            None => (200, 0, total),
        };
        let mut h = format!("HTTP/1.1 {status} X\r\nContent-Type: {}\r\n", r.type_);
        if r.send_length {
            h += &format!("Content-Length: {}\r\n", b - a);
        } else {
            h += "Connection: close\r\n";
        }
        if status == 206 {
            h += &format!("Content-Range: bytes {a}-{}/{total}\r\n", b - 1);
        }
        if let Some(t) = tag {
            h += &format!("ETag: {t}\r\n");
        }
        if let Some(t) = &r.modified {
            h += &format!("Last-Modified: {t}\r\n");
        }
        for (k, v) in &r.headers {
            h += &format!("{k}: {v}\r\n");
        }
        c.write_all(format!("{h}\r\n").as_bytes()).await?;
        let lie = r.lie_above.is_some_and(|n| b - a > n);
        let mut at = a;
        while at < b {
            let rate = r.slow.get(&no).copied().or(r.rate);
            let mut step = rate.map_or(64 * 1024, |r| (r / 20).max(1)).min(b - at);
            if let Some(n) = r.cut_after {
                let left = (a + n).saturating_sub(at);
                if left == 0 {
                    return Ok(false);
                }
                step = step.min(left);
            }
            if r.hang.contains(&no) && at - a > 10_000 {
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
            if self.down.load(SeqCst) {
                return Ok(false);
            }
            if lie {
                let bad: Vec<u8> = r.data[at..at + step].iter().map(|b| !b).collect();
                c.write_all(&bad).await?;
            } else {
                c.write_all(&r.data[at..at + step]).await?;
            }
            self.sent.fetch_add(step as u64, SeqCst);
            at += step;
            if rate.is_some() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        Ok(r.send_length)
    }
}
