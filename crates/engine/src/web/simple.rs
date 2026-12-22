//! Servers that cannot go on in the middle.

use super::*;

/// One plain stream. If it breaks, it has to start over; that is the
/// server's limit, and the person is told so.
pub(super) struct Simple {
    pub(super) link: Url,
    pub(super) session: Option<Session>,
    pub(super) client: Client,
    pub(super) opts: Options,
    pub(super) tx: watch::Sender<Progress>,
    pub(super) stop: CancellationToken,
    pub(super) target: PathBuf,
    pub(super) name: String,
}

impl Simple {
    pub(super) async fn run(self, opened: Opened, first: Option<Bytes>) -> Result<Finished> {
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

    pub(super) async fn attempts(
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

    pub(super) async fn stream(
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
