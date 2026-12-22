//! The engine: who works, how many, and what is written down.

use super::*;

pub(super) struct Engine {
    pub(super) client: Client,
    pub(super) opts: Options,
    pub(super) header: Mutex<Header>,
    pub(super) part: PartFile,
    pub(super) pieces: Mutex<Pieces>,
    /// Which sources delivered each piece (bit per source).
    pub(super) masks: Mutex<Vec<u32>>,
    /// Writing a piece and declaring it finished must not overlap.
    pub(super) locks: Vec<tokio::sync::Mutex<()>>,
    pub(super) sources: RwLock<Vec<Arc<Source>>>,
    /// The first answer is already flowing; do not waste it.
    pub(super) first: Mutex<Option<(Opened, Option<Bytes>)>>,
    pub(super) tx: watch::Sender<Progress>,
    pub(super) user_stop: CancellationToken,
    pub(super) stop: CancellationToken,
    pub(super) failure: Mutex<Option<Error>>,
    pub(super) target: PathBuf,
    pub(super) wake: Notify,
    pub(super) fetched: AtomicU64,
    pub(super) last_byte: Mutex<Instant>,
    pub(super) live: AtomicUsize,
    pub(super) wanted: AtomicUsize,
    pub(super) limiter: Arc<Limiter>,
    pub(super) saving: Mutex<Option<mpsc::UnboundedSender<Entry>>>,
    pub(super) mirrors_allowed: AtomicBool,
}

pub(super) enum Outcome {
    /// Nothing more to do with this run.
    Over,
    /// Connection ended; continue from where it stopped.
    Again,
}

pub(super) struct Cursor {
    pub(super) id: RunId,
    pub(super) piece: u32,
    pub(super) off: u64,
    pub(super) hash: blake3::Hasher,
    pub(super) buf: BytesMut,
    /// Sources that delivered bytes of this piece.
    pub(super) mask: u32,
    /// Source of the open connection.
    pub(super) current: u32,
    pub(super) replaced: u8,
}

impl Engine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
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

    pub(super) fn fail(&self, e: Error) {
        self.failure.lock().unwrap().get_or_insert(e);
        self.stop.cancel();
        self.wake.notify_one();
    }

    pub(super) fn fail_disk(&self, e: std::io::Error) {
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

    pub(super) fn note(&self, s: String) {
        self.tx.send_modify(|p| p.note = Some(s));
    }

    pub(super) async fn go(self: Arc<Self>, journal: Journal, used: usize) -> Result<Finished> {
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
    pub(super) fn room(&self) -> usize {
        let all = self.sources.read().unwrap();
        let caps = all
            .iter()
            .map(|s| s.st.lock().unwrap())
            .filter(|s| s.dead.is_none())
            .map(|s| s.cap);
        caps.sum::<usize>().max(1)
    }

    /// Download until every piece is there.
    pub(super) async fn round(self: Arc<Self>, journal: Journal, used: usize) -> Result<Journal> {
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

impl Engine {
    /// After a calm while, try again whether a server takes more connections.
    pub(super) fn regrow_caps(&self) {
        for s in self.sources.read().unwrap().iter() {
            let mut s = s.st.lock().unwrap();
            if s.cap < s.max_cap && s.cap_changed.elapsed() > Duration::from_secs(20) {
                s.cap += 1;
                s.cap_changed = Instant::now();
            }
        }
    }

    pub(super) fn publish_progress(&self, speed: f64, silent: Duration) {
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
