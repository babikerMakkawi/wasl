//! When a server fails or changes its mind: waiting, new links, and whether it is still the same file.

use super::*;

impl Engine {
    pub(super) fn kill(&self, src: &Source, e: Error) {
        let was = src.st.lock().unwrap().dead.replace(e.clone());
        if was.is_none() && self.sources.read().unwrap().iter().any(|s| s.alive()) {
            self.note(format!(
                "Stopped using {}: {e}. Continuing with the other sources.",
                src.host()
            ));
        }
    }

    pub(super) async fn trouble(
        &self,
        src: &Source,
        generation: u32,
        t: Trouble,
        over: &CancellationToken,
    ) {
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
    pub(super) async fn renew(&self, src: &Source, generation: u32) {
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

    pub(super) async fn same_file(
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
    pub(super) async fn compare_overlap(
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
    pub(super) async fn samples_match(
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
    pub(super) async fn slice(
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
    pub(super) async fn invite(self: Arc<Self>, index: usize, link: Url) {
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
}
