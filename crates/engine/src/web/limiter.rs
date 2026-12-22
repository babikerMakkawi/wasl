//! The speed limit.

use super::*;

/// Keeps the total speed under a limit. It can be shared by many downloads and
/// changed while they run.
#[derive(Debug)]
pub struct Limiter {
    /// Bytes per second. 0: no limit.
    pub(super) rate: AtomicU64,
    pub(super) next: Mutex<Instant>,
    /// When a download from the web last used it.
    pub(super) web: Mutex<Option<Instant>>,
    /// The limit of everything together, which holds as well.
    pub(super) over: Option<Arc<Limiter>>,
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
    pub(super) fn is_busy(&self) -> bool {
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

    pub(super) async fn pay_here(&self, n: u64) {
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
