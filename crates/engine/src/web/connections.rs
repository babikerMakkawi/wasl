//! One connection: asking for a piece, taking the bytes, writing them.

use super::*;

impl Engine {
    /// Saves finished pieces in small groups. The data is forced to disk before
    /// the journal says it is there, so the journal never promises too much.
    pub(super) async fn keep_journal(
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

    pub(super) async fn worker(self: Arc<Self>, over: CancellationToken) {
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
    pub(super) async fn acquire(
        &self,
        avoid: Option<usize>,
        over: &CancellationToken,
    ) -> Option<Permit> {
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

    pub(super) async fn ask(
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

    pub(super) fn set_run(&self, id: RunId, f: impl FnOnce(&mut pieces::Run)) {
        if let Some(r) = self.pieces.lock().unwrap().run_mut(id) {
            f(r);
        }
    }

    /// A short reconnect is normal. Only after two seconds without data may
    /// other connections take this one's work away.
    pub(super) async fn patiently<T>(&self, id: RunId, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);
        match tokio::time::timeout(Duration::from_secs(2), &mut work).await {
            Ok(v) => v,
            Err(_) => {
                self.set_run(id, |r| r.stalled = true);
                work.await
            }
        }
    }

    pub(super) async fn do_run(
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
    pub(super) async fn accept(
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
    pub(super) async fn pour(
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
    pub(super) async fn keep(&self, c: &mut Cursor) -> Outcome {
        match self.flush(c).await {
            Ok(true) => Outcome::Again,
            _ => Outcome::Over,
        }
    }

    /// Ok(true): want more. Ok(false): run over. Err: continue with a new request.
    pub(super) async fn take(&self, c: &mut Cursor, mut b: Bytes) -> std::result::Result<bool, ()> {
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

    pub(super) fn finish_piece(&self, piece: u32, hash: &blake3::Hash, mask: u32) {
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
    pub(super) async fn flush(&self, c: &mut Cursor) -> std::result::Result<bool, ()> {
        if c.buf.is_empty() {
            return Ok(true);
        }
        let (data, at) = self.unsaved(c);
        self.write(c.piece, data, at, None).await
    }

    /// The last bytes of a piece, and the piece with them.
    pub(super) async fn flush_last(
        &self,
        c: &mut Cursor,
        hash: &blake3::Hash,
    ) -> std::result::Result<bool, ()> {
        let (data, at) = self.unsaved(c);
        self.write(c.piece, data, at, Some((hash, c.mask))).await
    }

    pub(super) fn unsaved(&self, c: &mut Cursor) -> (Bytes, u64) {
        let data = std::mem::replace(&mut c.buf, BytesMut::with_capacity(BLOCK)).freeze();
        let at = self.pieces.lock().unwrap().range(c.piece).0 + c.off - data.len() as u64;
        (data, at)
    }

    /// With `done`, the piece is also declared finished before its lock opens.
    /// Otherwise a racer could write in between, and the fingerprint and the
    /// source on record would belong to bytes that are no longer there.
    pub(super) async fn write(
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
    pub(super) async fn do_race(&self, victim: RunId, piece: u32, over: &CancellationToken) {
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
}
