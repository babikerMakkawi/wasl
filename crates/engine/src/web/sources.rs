//! The servers we can ask, how well each one behaves, and how hard we may push.

use crate::error::Error;
use crate::web::net::{Meta, Session, origin};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

pub struct Source {
    pub index: usize,
    /// The link the person gave. Asking it again can produce a fresh address.
    pub link: Url,
    pub session: Option<Session>,
    pub st: Mutex<State>,
    /// Only one connection renews the link; the others wait for the result.
    pub renewing: tokio::sync::Mutex<()>,
}

pub struct State {
    /// Where the link finally led.
    pub url: Url,
    /// Grows with each renewal, so late failures of the old address are ignored.
    pub generation: u32,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub tags_seen: Vec<String>,
    pub active: usize,
    pub cap: usize,
    pub max_cap: usize,
    pub cap_changed: Instant,
    pub not_before: Instant,
    pub fails: u32,
    pub renewals: u32,
    pub last_byte: Option<Instant>,
    pub dead: Option<Error>,
    /// Typical bytes per second of one connection.
    pub speed: f64,
    pub bytes: u64,
}

pub struct Permit(pub Arc<Source>);

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.st.lock().unwrap().active -= 1;
    }
}

impl Source {
    pub fn new(
        index: usize,
        link: Url,
        session: Option<Session>,
        url: Url,
        meta: &Meta,
        cap: usize,
    ) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Source {
            index,
            link,
            session,
            st: Mutex::new(State {
                url,
                generation: 0,
                etag: meta.etag.clone(),
                last_modified: meta.last_modified.clone(),
                tags_seen: meta.etag.iter().cloned().collect(),
                active: 0,
                cap,
                max_cap: cap,
                cap_changed: now,
                not_before: now,
                fails: 0,
                renewals: 0,
                last_byte: None,
                dead: None,
                speed: 0.0,
                bytes: 0,
            }),
            renewing: Default::default(),
        })
    }

    pub fn host(&self) -> String {
        self.link.host_str().unwrap_or("?").to_string()
    }
    pub fn origin(&self) -> String {
        origin(&self.link)
    }
    pub fn alive(&self) -> bool {
        self.st.lock().unwrap().dead.is_none()
    }

    /// Remember a tag; true once three different ones were seen.
    pub fn tags_vary(&self, tag: &Option<String>) -> bool {
        let mut s = self.st.lock().unwrap();
        if let Some(t) = tag
            && s.tags_seen.len() < 3
            && !s.tags_seen.contains(t)
        {
            s.tags_seen.push(t.clone());
        }
        s.tags_seen.len() >= 3
    }

    pub fn on_bytes(&self, n: u64) {
        let mut s = self.st.lock().unwrap();
        s.fails = 0;
        s.renewals = 0;
        s.last_byte = Some(Instant::now());
        s.bytes += n;
    }

    pub fn on_speed(&self, v: f64) {
        let mut s = self.st.lock().unwrap();
        s.speed = if s.speed == 0.0 {
            v
        } else {
            s.speed * 0.8 + v * 0.2
        };
    }
}

impl State {
    /// Other connections to this server are receiving data right now, so the
    /// server works and simply does not want more of them.
    pub fn others_receiving(&self) -> bool {
        self.active > 1
            && self
                .last_byte
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }

    pub fn lower_cap(&mut self, to: usize) {
        self.cap = to.clamp(1, self.cap);
        self.cap_changed = Instant::now();
    }

    /// Wait before the next request. Many connections failing at once count
    /// as a single failure, otherwise the pause would explode.
    pub fn back_off(&mut self, asked: Option<Duration>, max: Duration) {
        let now = Instant::now();
        if now < self.not_before && asked.is_none() {
            return;
        }
        self.fails += 1;
        let base = Duration::from_millis(500) * 2u32.pow(self.fails.min(8) - 1);
        let wait = asked.map_or(base.min(max), |a| a.min(Duration::from_secs(300)));
        self.not_before = self
            .not_before
            .max(now + wait.mul_f64(0.8 + jitter() * 0.4));
    }
}

/// 0.0..1.0. Only used to spread retries, so the clock is random enough.
pub fn jitter() -> f64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    (n.map_or(0, |d| d.subsec_nanos()) / 100 % 1000) as f64 / 1000.0
}

/// Fastest first; untested ones are tried early. `avoid` is used for races,
/// where asking the same slow server again would be pointless.
pub fn pick(all: &[Arc<Source>], avoid: Option<usize>) -> Option<Permit> {
    let now = Instant::now();
    let best = all
        .iter()
        .filter_map(|s| {
            let st = s.st.lock().unwrap();
            let ok = st.dead.is_none() && st.active < st.cap && now >= st.not_before;
            ok.then(|| {
                let speed = if st.speed == 0.0 && st.active == 0 {
                    f64::MAX
                } else {
                    st.speed
                };
                (Some(s.index) != avoid, speed, s)
            })
        })
        .max_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then(b.2.index.cmp(&a.2.index))
        })?
        .2;
    best.st.lock().unwrap().active += 1;
    Some(Permit(best.clone()))
}
