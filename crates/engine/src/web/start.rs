//! Starting a download, or going on with one: asking the servers, and choosing the file.

use super::*;

/// How a server came to be asked, and so how much its word counts.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Trust {
    /// Nobody changed the link: tags and dates must agree.
    SameLink,
    /// The same link handed out a new address.
    Renewed,
    /// A mirror, or a new link: only the data itself is proof.
    Stranger,
}

pub(super) async fn begin(
    job: Job,
    mut opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    if let Some(h) = &mut opts.sha256 {
        *h = h.trim().to_ascii_lowercase();
        if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::BadServer(
                "a SHA-256 has 64 characters, 0-9 and a-f".into(),
            ));
        }
    }
    let job = match job {
        Job::Get(link) if torrent::is_magnet(&link) => Job::Torrent(TorrentJob {
            link,
            ..Default::default()
        }),
        j => j,
    };
    let job = match job {
        // Big futures, and most downloads are not torrents.
        Job::Torrent(t) => return Box::pin(torrent::get(t, opts, tx, stop)).await,
        Job::Share(s) => return Box::pin(torrent::share(s, opts, tx, stop)).await,
        j => j,
    };
    opts.max_connections = opts.max_connections.clamp(1, 64);
    opts.per_server = opts.per_server.clamp(1, 32);
    let client = Client::new(opts.connect_timeout)?;
    match job {
        Job::Resume { file, new_link } => {
            let link = new_link.map(|l| parse_link(&l)).transpose()?;
            let target = target_of(&file);
            if stream::is_stream(&storage::journal_path(&target)) {
                return Box::pin(stream::resume(target, link, opts, client, tx, stop)).await;
            }
            // The page was opened again, and knows a new address of the file.
            if let Some(g) = &opts.given {
                let page = opts.session.headers.iter().find(|h| h.0 == "Referer");
                let page = page.map(|h| h.1.clone()).or(g.files.first().cloned());
                if let Some(page) = page
                    && let Some(f) =
                        stream::plain_file(&client, &parse_link(&page)?, &opts, &stop).await?
                {
                    opts.session = f.session;
                    return resume(target, Some(f.url), opts, client, tx, stop).await;
                }
            }
            resume(target, link, opts, client, tx, stop).await
        }
        Job::Get(link) => {
            let link = parse_link(&link)?;
            std::fs::create_dir_all(&opts.dir)?;
            if opts.given.is_some() {
                return Box::pin(stream::begin_given(link, opts, client, tx, stop)).await;
            }
            if let Some(target) = find_started(&opts.dir, link.as_str()) {
                if !opts.restart {
                    return resume(target, None, opts, client, tx, stop).await;
                }
                let _ = std::fs::remove_file(storage::part_path(&target));
                let _ = std::fs::remove_file(storage::journal_path(&target));
            }
            fresh(link, opts, client, tx, stop).await
        }
        Job::Torrent(_) | Job::Share(_) => unreachable!("handled above"),
    }
}

/// Accept `a.zip`, `a.zip.part` or `a.zip.part.thrust`.
pub fn target_of(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let s = s.strip_suffix(".thrust").unwrap_or(&s);
    PathBuf::from(s.strip_suffix(".part").unwrap_or(s))
}

/// Unfinished downloads in a folder: target, header, finished share.
pub fn unfinished(dir: &Path) -> Vec<(PathBuf, Header, f64)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if !p.to_string_lossy().ends_with(".part.thrust") {
            continue;
        }
        let t = target_of(&p);
        if !storage::part_path(&t).exists() {
            continue;
        }
        if let Ok(l) = Journal::load(&p) {
            let n = l.header.size.div_ceil(l.header.piece);
            out.push((t, l.header, (l.pieces.len() as f64 / n as f64).min(1.0)));
        }
    }
    out
}

pub(super) fn find_started(dir: &Path, link: &str) -> Option<PathBuf> {
    unfinished(dir)
        .into_iter()
        .find(|(_, h, _)| h.url == link)
        .map(|x| x.0)
}

pub(super) fn is_web_page(o: &Opened, first: &Option<Bytes>, name: &str) -> bool {
    if matches!(filename::extension(name).as_str(), "html" | "htm" | "xhtml") && !o.meta.attachment
    {
        // A link that says "page.html" is an honest page.
        let by_url =
            filename::from_url(&o.url).is_some_and(|n| filename::extension(&n).starts_with("htm"));
        if by_url {
            return false;
        }
    }
    let typed = net::is_html_type(&o.meta.content_type) && !o.meta.attachment;
    let ext = filename::extension(name);
    let looks = first.as_deref().is_some_and(net::looks_like_html);
    // Text formats may honestly begin with HTML.
    let text = [
        "", "htm", "html", "txt", "md", "php", "vue", "svelte", "xml", "svg", "tpl", "mhtml",
    ];
    typed || (looks && !text.contains(&ext.as_str()))
}

/// A session may only travel to the site it belongs to, never to the place a
/// link redirected to.
pub(super) fn at_home<'a>(
    session: Option<&'a Session>,
    link: &Url,
    url: &Url,
) -> Option<&'a Session> {
    session.filter(|_| net::origin(link) == net::origin(url))
}

/// Ask until somebody answers. A handful of tries when we have never reached
/// the file; no limit when there is already progress worth waiting for.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn knock(
    client: &Client,
    link: &Url,
    session: Option<&Session>,
    from: u64,
    patient: bool,
    opts: &Options,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> std::result::Result<Opened, Trouble> {
    let mut tries = 0u32;
    let began = Instant::now();
    let mut range = Some((from, None));
    loop {
        let r = tokio::select! {
            _ = stop.cancelled() => return Err(Trouble::Fatal(Error::Cancelled)),
            r = client.get(link, session, range, None, opts.answer_timeout) => r,
        };
        let t = match r {
            Ok(o) => return Ok(o),
            // Some servers dislike ranges, and empty files answer 416.
            Err(Trouble::Denied(400 | 405 | 416)) if range.is_some() && from == 0 => {
                range = None;
                continue;
            }
            Err(t) => t,
        };
        tries += 1;
        let asked = match &t {
            Trouble::Network(_) => {
                let too_long = opts.offline_limit.is_some_and(|l| began.elapsed() > l);
                if too_long || (!patient && tries >= 5) {
                    return Err(t);
                }
                None
            }
            Trouble::Busy(w) if tries < 8 => *w,
            Trouble::Server(_) if tries < 6 => None,
            _ => return Err(t),
        };
        tx.send_modify(|p| p.phase = Phase::WaitingForInternet);
        let pause = asked
            .unwrap_or(Duration::from_millis(500) * 2u32.pow(tries.min(6) - 1))
            .min(if asked.is_some() {
                Duration::from_secs(300)
            } else {
                opts.longest_pause
            });
        tokio::select! {
            _ = stop.cancelled() => return Err(Trouble::Fatal(Error::Cancelled)),
            _ = tokio::time::sleep(pause) => {}
        }
    }
}

pub(crate) async fn fresh(
    link: Url,
    mut opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    // The main link first; if it does not work, the mirrors may.
    let mut links = vec![(link.clone(), Some(opts.session.clone()))];
    for m in &opts.mirrors {
        links.push((parse_link(m)?, None));
    }
    let mut first_error = None;
    let mut opened = None;
    for (i, (l, s)) in links.iter().enumerate() {
        match knock(&client, l, s.as_ref(), 0, false, &opts, &tx, &stop).await {
            Ok(o) => {
                opened = Some((i, o));
                break;
            }
            Err(Trouble::Fatal(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(t) => {
                first_error.get_or_insert(t.into_error());
            }
        }
    }
    let Some((index, mut o)) = opened else {
        return Err(first_error.unwrap());
    };
    let mut first = tokio::select! {
        _ = stop.cancelled() => return Err(Error::Cancelled),
        r = tokio::time::timeout(opts.silence_timeout, o.resp.chunk()) => match r {
            Ok(Ok(c)) => c,
            _ => None,
        }
    };
    // A film in many pieces: what came is only the list of them.
    let listed = |b: &&Bytes| {
        let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
        b.starts_with(b"#EXTM3U") || crate::film::dash::is_list(&head)
    };
    if let Some(b) = first.as_ref().filter(listed) {
        let text = stream::rest_of(&mut o, b.to_vec(), &opts, &stop).await?;
        if stream::is_list(&text) {
            let (link, at) = (links[index].0.clone(), o.url.clone());
            return Box::pin(stream::begin(link, at, text, opts, client, tx, stop)).await;
        }
        // An honest list of songs: from the beginning, as any file.
        let (l, s) = &links[index];
        o = knock(&client, l, s.as_ref(), 0, false, &opts, &tx, &stop)
            .await
            .map_err(Trouble::into_error)?;
        first = None;
    }
    let name = opts
        .name
        .as_deref()
        .and_then(filename::sanitize)
        .or_else(|| o.meta.name.clone())
        .or_else(|| {
            // Where the link led, like browsers do, unless only the link
            // itself has a proper file ending.
            let names = [filename::from_url(&o.url), filename::from_url(&link)];
            let good = names
                .iter()
                .flatten()
                .find(|n| !filename::extension(n).is_empty());
            good.or(names.iter().flatten().next()).cloned()
        })
        .unwrap_or_else(|| "download".into());
    if !opts.allow_html && is_web_page(&o, &first, &name) {
        return Err(Error::GotWebPage);
    }
    let name = filename::with_type(name, o.meta.content_type.as_deref());
    if let Some(e) = &o.meta.encoding
        && !filename::is_compressed(&name)
    {
        return Err(Error::BadServer(format!(
            "it sends the file packed ({e}), which would not be the real file"
        )));
    }
    opts.dir = opts.place(&name);
    std::fs::create_dir_all(&opts.dir)?;
    // The claim ends with the download.
    let (target, _claim) = if opts.overwrite {
        (opts.dir.join(&name), None)
    } else {
        let (target, claim) = storage::claim(&opts.dir, &name);
        (target, Some(claim))
    };
    if let Some(size) = o.meta.size {
        storage::check_space(&opts.dir, size)?;
    }
    // A fingerprint the person gave beats one from the server.
    opts.sha256 = opts.sha256.take().or(o.meta.sha256.clone());

    // "200" although we asked for a part: does this server support parts at all?
    if !o.meta.ranges && o.meta.size.is_some_and(|s| s > pieces::MIN_PIECE) {
        let (l, s) = &links[index];
        let test = client.get(
            &o.url,
            at_home(s.as_ref(), l, &o.url),
            Some((1, Some(2))),
            None,
            opts.answer_timeout,
        );
        if let Ok(t) = test.await {
            o.meta.ranges = t.meta.ranges && t.meta.size == o.meta.size;
        }
    }
    let size = match o.meta.size {
        Some(s) if o.meta.ranges && s > 0 => s,
        _ => {
            let (l, s) = links[index].clone();
            return Simple {
                link: l,
                session: s,
                client,
                opts,
                tx,
                stop,
                target,
                name,
            }
            .run(o, first)
            .await;
        }
    };

    let mut mirrors = opts.mirrors.clone();
    // Mirrors named by the site are used only when the finished file can be
    // checked against a fingerprint; otherwise a bad mirror could go unnoticed.
    if opts.sha256.is_some() {
        mirrors.extend(o.meta.mirrors.iter().cloned());
    }
    let header = Header {
        v: 1,
        url: link.to_string(),
        mirrors,
        size,
        piece: pieces::piece_size_for(size),
        etag: o.meta.etag.clone(),
        last_modified: o.meta.last_modified.clone(),
        sha256: opts.sha256.clone(),
    };
    // Journal first: it carries the lock that keeps a second window away.
    let journal = Journal::create(&storage::journal_path(&target), &header)?;
    let part = match PartFile::create(&storage::part_path(&target), Some(size)) {
        Ok(p) => p,
        Err(e) => {
            drop(journal);
            let _ = std::fs::remove_file(storage::journal_path(&target));
            return Err(e);
        }
    };
    let pieces = Pieces::new(size, header.piece);
    let (l, s) = links[index].clone();
    let src = Source::new(index, l, s, o.url.clone(), &o.meta, opts.per_server);
    let engine = Engine::new(
        client,
        opts,
        header,
        part,
        pieces,
        vec![src],
        vec![],
        tx,
        stop,
        target,
    );
    *engine.first.lock().unwrap() = Some((o, first));
    engine.go(journal, index).await
}

pub(super) async fn resume(
    target: PathBuf,
    new_link: Option<Url>,
    mut opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let loaded = Journal::load(&storage::journal_path(&target))?;
    let (mut journal, mut header) = (loaded.journal, loaded.header);
    let part = PartFile::open(&storage::part_path(&target))
        .map_err(|_| Error::NothingToResume(target.display().to_string()))?;
    opts.sha256 = opts.sha256.take().or(header.sha256.clone());
    header.sha256 = opts.sha256.clone();
    for m in &opts.mirrors {
        parse_link(m)?;
        if !header.mirrors.contains(m) {
            header.mirrors.push(m.clone());
        }
    }
    let mut pieces = Pieces::new(header.size, header.piece);
    let mut masks = vec![0u32; pieces.count() as usize];
    tx.send_modify(|p| p.phase = Phase::Checking);

    // Trust, but verify: re-read some pieces. If one is damaged, re-read all.
    let recorded = loaded.pieces;
    if part.size()? == header.size {
        let (pt, rec, ranges) = (part.clone(), recorded.clone(), {
            let p = &pieces;
            recorded.iter().map(|r| p.range(r.0)).collect::<Vec<_>>()
        });
        let st = stop.clone();
        let good = spawn_blocking(move || {
            let ok = |i: usize| {
                !st.is_cancelled()
                    && pt
                        .hash_range(ranges[i].0, ranges[i].1)
                        .is_ok_and(|h| h.to_hex().as_str() == rec[i].1)
            };
            if worth_checking(&ranges).into_iter().all(ok) {
                vec![true; rec.len()]
            } else {
                (0..rec.len()).map(ok).collect()
            }
        })
        .await
        .map_err(|e| Error::Disk(e.to_string()))?;
        if stop.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut bad = vec![];
        for (r, ok) in recorded.iter().zip(good) {
            if ok {
                pieces.complete(r.0);
                masks[r.0 as usize] |= r.2;
            } else {
                bad.push(Entry::Bad(r.0));
            }
        }
        if !bad.is_empty() {
            journal.append(&bad)?;
        }
    } else {
        // The part file was cut or replaced: nothing in it can be trusted.
        let bad: Vec<_> = recorded.iter().map(|r| Entry::Bad(r.0)).collect();
        journal.append(&bad)?;
        drop(part);
        let part = PartFile::create(&storage::part_path(&target), Some(header.size))?;
        return resume_net(
            target, new_link, opts, client, tx, stop, journal, header, part, pieces, masks,
        )
        .await;
    }
    resume_net(
        target, new_link, opts, client, tx, stop, journal, header, part, pieces, masks,
    )
    .await
}

/// Packed for the way, so its bytes are not those of the file. A .gz is packed by
/// nature, and some servers say so.
pub(super) fn is_packed(m: &Meta, file: &Path) -> bool {
    m.encoding.is_some() && !filename::is_compressed(&file.to_string_lossy())
}

/// Which finished pieces to re-read before a resume: everything up to 1 GB (a
/// second or so), otherwise the newest 16, where a crash does its damage, and
/// 48 spread over the rest, where a failing disk does.
pub(super) fn worth_checking(ranges: &[(u64, u64)]) -> Vec<usize> {
    let n = ranges.len();
    if n <= 64 || ranges.iter().map(|r| r.1 - r.0).sum::<u64>() <= 1 << 30 {
        return (0..n).collect();
    }
    let old = n - 16;
    (0..48).map(|i| i * old / 48).chain(old..n).collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn resume_net(
    target: PathBuf,
    new_link: Option<Url>,
    opts: Options,
    client: Client,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
    mut journal: Journal,
    mut header: Header,
    part: PartFile,
    pieces: Pieces,
    masks: Vec<u32>,
) -> Result<Finished> {
    let link = match &new_link {
        Some(u) => u.clone(),
        None => parse_link(&header.url)?,
    };
    let left = header.size - pieces.done_bytes();
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        storage::check_space(dir, left)?;
    }
    let from = pieces.first_missing().map(|p| pieces.range(p).0);
    let overlap = from.unwrap_or(0).min(OVERLAP);
    let per_server = opts.per_server;
    let session = opts.session.clone();
    let engine = Engine::new(
        client,
        opts,
        header.clone(),
        part,
        pieces,
        vec![],
        masks,
        tx,
        stop,
        target,
    );
    let Some(from) = from else {
        return engine.go(journal, 0).await; // everything is here; only finish it
    };

    let mut links = vec![(link.clone(), Some(session))];
    for m in &header.mirrors {
        links.push((parse_link(m)?, None));
    }
    let mut first_error = None;
    let mut chosen = None;
    let mut retries = 0;
    let mut i = 0;
    while let Some((l, s)) = links.get(i) {
        let tried = knock(
            &engine.client,
            l,
            s.as_ref(),
            from - overlap,
            true,
            &engine.opts,
            &engine.tx,
            &engine.stop,
        );
        let mut o = match tried.await {
            Ok(o) => o,
            Err(Trouble::Fatal(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(t) => {
                first_error.get_or_insert(match t {
                    // It worked before, so the link is what changed.
                    Trouble::Denied(_) => Error::LinkExpired,
                    t => t.into_error(),
                });
                i += 1;
                continue;
            }
        };
        if net::is_html_type(&o.meta.content_type) && !o.meta.ranges {
            first_error.get_or_insert(Error::LinkExpired);
            i += 1;
            continue;
        }
        if !o.meta.ranges || is_packed(&o.meta, &engine.target) {
            first_error.get_or_insert(Error::BadServer("it cannot continue a started file".into()));
            i += 1;
            continue;
        }
        let trust = if i == 0 && new_link.is_none() {
            Trust::SameLink
        } else {
            Trust::Stranger
        };
        let compared = engine.compare_overlap(&mut o, overlap).await;
        let verdict = match &compared {
            Ok(Some(_)) => {
                let home = at_home(s.as_ref(), l, &o.url);
                engine
                    .same_file(&o.meta, &o.url, home, trust, overlap > 0)
                    .await
            }
            Ok(None) => Ok(false),
            Err(t) => Err(t.clone()),
        };
        match verdict {
            Ok(true) => {
                chosen = Some((i, o, compared.ok().flatten()));
                break;
            }
            Ok(false) => {
                first_error.get_or_insert(Error::FileChanged);
            }
            // A hiccup while comparing says nothing about the file.
            Err(Trouble::Network(_) | Trouble::Busy(_) | Trouble::Server(_)) if retries < 8 => {
                retries += 1;
                tokio::select! {
                    _ = engine.stop.cancelled() => return Err(Error::Cancelled),
                    _ = tokio::time::sleep(engine.opts.longest_pause.min(Duration::from_secs(2))) => {}
                }
                continue;
            }
            Err(t) => {
                first_error.get_or_insert(t.into_error());
            }
        }
        i += 1;
    }
    if engine.stop.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let Some((index, o, head)) = chosen else {
        return Err(first_error.unwrap());
    };
    header.url = link.to_string();
    header.etag = o.meta.etag.clone();
    header.last_modified = o.meta.last_modified.clone();
    journal.append(&[Entry::Head(header.clone())])?;
    let (l, s) = links[index].clone();
    let src = Source::new(index, l, s, o.url.clone(), &o.meta, per_server);
    engine.sources.write().unwrap().push(src);
    *engine.header.lock().unwrap() = header;
    *engine.first.lock().unwrap() = Some((o, head));
    engine.go(journal, index).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_rereads_the_right_pieces() {
        let pieces = |n: u64, size: u64| (0..n).map(|i| (i * size, (i + 1) * size)).collect();
        let small: Vec<(u64, u64)> = pieces(500, 1 << 20);
        assert_eq!(worth_checking(&small).len(), 500);
        let big: Vec<(u64, u64)> = pieces(5000, 16 << 20);
        let v = worth_checking(&big);
        assert_eq!((v.len(), v[0], *v.last().unwrap()), (64, 0, 4999));
        assert!(v.windows(2).all(|w| w[0] < w[1]));
        assert!(worth_checking(&[]).is_empty());
    }
}
