//! One torrent: getting it, and sharing it.

use super::*;

#[derive(Clone, Debug, Default)]
pub struct TorrentJob {
    /// The magnet link. A torrent file becomes one with `Torrents::adopt`.
    pub link: String,
    /// Where it was being saved before. None: choose a free name.
    pub target: Option<PathBuf>,
    /// The chosen files, by number. None: all.
    pub only: Option<Vec<usize>>,
    /// It was finished, and now more files are wanted.
    pub more: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ShareJob {
    pub link: String,
    /// The finished file or folder. It is only ever read.
    pub path: PathBuf,
    pub only: Option<Vec<usize>>,
    /// Stop after giving this much. None: go on until told to stop.
    pub until: Option<u64>,
}

pub(crate) async fn get(
    job: TorrentJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts.torrents.clone();
    let r = get_now(job, opts, tx, stop).await;
    if let Some(all) = all {
        all.settle().await;
    }
    r
}

pub(super) async fn get_now(
    job: TorrentJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts
        .torrents
        .clone()
        .ok_or_else(|| Error::BadTorrent("torrents are switched off".into()))?;
    let m = Magnet::parse(&job.link)?;
    let _turn = all.turn(&m.hash)?;
    tx.send_modify(|p| {
        p.phase = Phase::Searching;
        p.name = m.name.clone().unwrap_or_else(|| m.hash.clone());
        p.can_resume = true;
    });
    let begin = async {
        let s = all.session().await?;
        let (bytes, plan) = all.plan(&s, &m).await?;
        Ok::<_, Error>((s, bytes, plan))
    };
    let (s, bytes, plan) = tokio::select! {
        biased;
        _ = stop.cancelled() => return Err(Error::Cancelled),
        r = begin => r?,
    };

    // The name is ours until the end, also while there is no file yet.
    let (target, _claim) = place(&all, &job, &opts, &plan)?;
    let part = storage::part_path(&target);
    if job.more && !part.exists() && target.exists() {
        std::fs::rename(&target, &part)?;
    }
    let want = plan.chosen(&job.only);
    let old = all.kept.lock().unwrap().get(&plan.hash).cloned();
    let id = TorrentIdOrHash::parse(&plan.hash).map_err(|e| trouble(&e))?;
    // Paused a moment ago: no need to read everything again.
    let again = s.get(id).zip(old).filter(|(h, k)| {
        let rests = h.with_state(|s| matches!(s, ManagedTorrentState::Paused(_)));
        rests && k.store.root == part && part.exists()
    });
    let (handle, kept) = match again {
        Some((h, k)) => {
            *k.want.lock().unwrap() = want;
            (h, k)
        }
        None => {
            all.drop_from(&s, &plan.hash).await;
            let rest = all.file(&plan.hash, "rest");
            let store = Arc::new(Store::new(&plan, part.clone(), rest, false));
            store.choose(&want)?;
            let mut web = plan.web.clone();
            let servers = &mut Arc::make_mut(&mut web).servers;
            servers.extend(m.servers.clone());
            if !m.is_from_near() {
                // A torrent from the web must not make us ask a router for something.
                servers.retain(|s| url::Url::parse(s).is_ok_and(|u| net::is_public(&u)));
            }
            let seed = Webseed::start(web).await.map(Arc::new);
            let h = all.add(&s, bytes, &m, &store, &want, seed.as_deref());
            let h = h.await?;
            let k = Kept {
                store,
                want: Arc::new(Mutex::new(want)),
                seed,
            };
            all.kept
                .lock()
                .unwrap()
                .insert(plan.hash.clone(), k.clone());
            (h, k)
        }
    };

    let web = Limiter::of(&opts);
    tx.send_modify(|p| {
        p.name = name_of(&target);
        p.path = Some(target.clone());
        p.files = plan.files.clone();
        p.phase = Phase::Checking;
    });
    let r = watch_over(&all, &s, &handle, &kept, &plan, &web, &tx, &stop).await;
    let fetched = match r {
        Ok(n) => n,
        Err(e) => {
            let rests = e == Error::Cancelled && s.pause(&handle).await.is_ok() && {
                handle.with_state(|s| matches!(s, ManagedTorrentState::Paused(_)))
            };
            if rests {
                let store = kept.store.clone();
                let _ = spawn_blocking(move || store.close(None)).await;
            } else {
                all.drop_from(&s, &plan.hash).await;
            }
            return Err(e);
        }
    };

    // Complete, and every piece fits its fingerprint. Now the real name.
    tx.send_modify(|p| p.phase = Phase::Checking);
    all.drop_from(&s, &plan.hash).await;
    let (store, single) = (kept.store.clone(), plan.single);
    let origin = m.origin();
    let (path, size) = spawn_blocking(move || {
        store.finish()?;
        // The mark moves along, so no finished file is ever without it.
        let mut size = 0;
        for (i, f) in store.files.iter().enumerate().filter(|(_, f)| !f.pad) {
            if store.slots[i].read().unwrap().wanted {
                size += f.size;
                storage::mark_from_internet(&store.main(i), &origin);
            }
        }
        let path = if single {
            storage::publish(&part, &target, false)?
        } else {
            storage::publish_folder(&part, &target)?
        };
        Ok::<_, Error>((path, size))
    })
    .await
    .map_err(|e| Error::Disk(e.to_string()))??;
    let _ = std::fs::remove_file(all.file(&plan.hash, "place"));
    tx.send_modify(|p| p.phase = Phase::Done);
    Ok(Finished {
        path,
        size,
        fetched,
        verified: true,
    })
}

pub(super) fn name_of(p: &Path) -> String {
    let n = p.file_name().unwrap_or_default();
    n.to_string_lossy().into_owned()
}

/// Where it goes: where it was before, or a name nobody uses. Two torrents can have
/// the same name; in one folder each would overwrite what the other has checked.
pub(super) fn place(
    all: &Torrents,
    job: &TorrentJob,
    opts: &Options,
    plan: &Plan,
) -> Result<(PathBuf, Claim)> {
    let note = all.file(&plan.hash, "place");
    let others = all.places_but(&plan.hash);
    let noted = std::fs::read_to_string(&note).ok().map(PathBuf::from);
    let before = job.target.clone().or_else(|| noted.clone());
    let (target, claim) = 'found: {
        if let Some(t) = before {
            // Ours is what our own note names. With a journal beside it, it belongs to a
            // download from the web.
            let ours = job.more || noted.is_some_and(|n| storage::key(&n) == storage::key(&t));
            let begun = storage::part_path(&t).exists() && !storage::journal_path(&t).exists();
            let begun = begun && ours;
            if (begun || (job.more && t.exists()))
                && !others.contains(&storage::key(&t))
                && let Some(claim) = storage::claim_again(&t)
            {
                break 'found (t, claim);
            }
        }
        let (dir, name) = match &job.target {
            Some(t) => (t.parent().unwrap_or(Path::new(".")).into(), name_of(t)),
            None => (opts.place(plan.biggest()), plan.name.clone()),
        };
        let dir = std::path::absolute(dir)?;
        std::fs::create_dir_all(&dir)?;
        storage::claim_beside(&dir, &name, &others)
    };
    std::fs::write(note, target.to_string_lossy().as_bytes())?;
    Ok((target, claim))
}

/// Until every chosen piece is here. Gives the number of bytes fetched.
#[allow(clippy::too_many_arguments)]
pub(super) async fn watch_over(
    all: &Torrents,
    s: &Arc<Session>,
    handle: &Arc<ManagedTorrent>,
    kept: &Kept,
    plan: &Plan,
    web: &Limiter,
    tx: &watch::Sender<Progress>,
    stop: &CancellationToken,
) -> Result<u64> {
    let api = Api::new(s.clone(), None);
    let (mut started, mut fetched, mut ticks) = (false, 0, 0u32);
    let mut applied: Option<BTreeSet<usize>> = None;
    loop {
        let stats = handle.stats();
        let checking = matches!(stats.state, TorrentStatsState::Initializing { .. });
        if matches!(stats.state, TorrentStatsState::Error) {
            return Err(handle.with_state(|s| match s {
                ManagedTorrentState::Error(e) => trouble(e),
                _ => Error::BadTorrent(stats.error.unwrap_or_default()),
            }));
        }
        if !checking {
            let want = kept.want.lock().unwrap().clone();
            if applied.as_ref() != Some(&want) {
                let (store, w) = (kept.store.clone(), want.clone());
                spawn_blocking(move || store.choose(&w))
                    .await
                    .map_err(|e| Error::Disk(e.to_string()))??;
                let set = want.iter().copied().collect();
                s.update_only_files(handle, &set)
                    .await
                    .map_err(|e| trouble(&e))?;
                applied = Some(want);
                let now = handle.stats();
                let dir = kept.store.root.parent().unwrap_or(Path::new("."));
                storage::check_space(dir, now.total_bytes.saturating_sub(now.progress_bytes))?;
                continue;
            }
            if stats.finished {
                return Ok(fetched);
            }
            if !started {
                started = true;
                all.limits(s, web);
                s.unpause(handle).await.map_err(|e| trouble(&e))?;
                continue;
            }
        }
        all.limits(s, web);
        let map = (!checking && ticks.is_multiple_of(4))
            .then(|| api.api_dump_haves(handle.info_hash().into()).ok())
            .flatten()
            .map(|(have, n)| map_of(n as usize, |i| have[i]));
        let mut p = tx.borrow().clone();
        let want: u64 = match &applied {
            Some(w) => w.iter().map(|i| plan.files[*i].size).sum(),
            None => stats.total_bytes,
        };
        // The library counts whole pieces, with fillers and bits of other files.
        let share = stats.progress_bytes as f64 / stats.total_bytes.max(1) as f64;
        p.size = Some(want);
        p.received = ((want as f64 * share) as u64).min(want);
        if ticks == 0 && !checking {
            p.resumed_from = p.received;
        }
        if let (Some(s), Some(w)) = (&kept.seed, &applied) {
            let lost = s.lost().into_iter().filter(|i| {
                let here = stats.file_progress.get(*i).copied().unwrap_or(0);
                w.contains(i) && here < plan.files[*i].size
            });
            let lost: Vec<_> = lost.collect();
            if *p.lost != lost {
                p.lost = Arc::new(lost);
            }
        }
        p.files_done = Arc::new(stats.file_progress);
        p.map = map.unwrap_or(p.map);
        p.phase = Phase::Checking;
        (p.speed, p.up_speed, p.connections) = (0.0, 0.0, 0);
        if let Some(l) = &stats.live {
            let people = &l.snapshot.peer_stats;
            web.charge(l.snapshot.fetched_bytes.saturating_sub(fetched));
            fetched = l.snapshot.fetched_bytes;
            let helpers = kept.seed.as_ref().map_or(0, |s| s.busy());
            p.web = helpers > 0;
            p.connections = (people.live as usize).saturating_sub(helpers);
            p.phase = match people.live {
                0 => Phase::Searching,
                _ => Phase::Downloading,
            };
            p.speed = l.download_speed.mbps * 1048576.0;
            p.up_speed = l.upload_speed.mbps * 1048576.0;
            p.uploaded = stats.uploaded_bytes;
        }
        let left = p.size.unwrap_or(0).saturating_sub(p.received) as f64;
        p.seconds_left = (p.speed > 1.0).then(|| (left / p.speed) as u64);
        tx.send_replace(p);
        if !checking {
            ticks += 1;
        }
        tokio::select! {
            _ = stop.cancelled() => return Err(Error::Cancelled),
            _ = tokio::time::sleep(TICK) => {}
        }
    }
}

/// 64 cells, each 0 (empty) to 9 (complete), like the downloads from the web.
pub(super) fn map_of(n: usize, have: impl Fn(usize) -> bool) -> String {
    if n == 0 {
        return String::new();
    }
    let cell = |c: usize| {
        let from = c * n / 64;
        let to = ((c + 1) * n / 64).max(from + 1).min(n);
        let got = (from..to).filter(|i| have(*i)).count();
        let d = match got {
            0 => 0,
            g if g == to - from => 9,
            g => (g * 9 / (to - from)).clamp(1, 8),
        };
        char::from(b'0' + d as u8)
    };
    (0..64).map(cell).collect()
}

/// Give a finished torrent to others. The files are only read; if they were
/// changed, nothing is shared.
pub(crate) async fn share(
    job: ShareJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts.torrents.clone();
    let r = share_now(job, opts, tx, stop).await;
    if let Some(all) = all {
        all.settle().await;
    }
    r
}

pub(super) async fn share_now(
    job: ShareJob,
    opts: Options,
    tx: watch::Sender<Progress>,
    stop: CancellationToken,
) -> Result<Finished> {
    let all = opts
        .torrents
        .clone()
        .ok_or_else(|| Error::BadTorrent("torrents are switched off".into()))?;
    let m = Magnet::parse(&job.link)?;
    let _turn = all.turn(&m.hash)?;
    let (bytes, plan) = all
        .known(&m.hash)
        .ok_or_else(|| Error::NothingToResume(name_of(&job.path)))?;
    tx.send_modify(|p| {
        p.phase = Phase::Checking;
        p.name = name_of(&job.path);
        p.path = Some(job.path.clone());
    });
    let s = all.session().await?;
    all.drop_from(&s, &plan.hash).await;
    let want = plan.chosen(&job.only);
    let rest = all.file(&plan.hash, "rest");
    let store = Arc::new(Store::new(&plan, job.path.clone(), rest, true));
    store.choose(&want)?;
    let web = Limiter::of(&opts);
    let handle = all.add(&s, bytes, &m, &store, &want, None).await?;
    let mut started = false;
    let r = loop {
        let stats = handle.stats();
        match stats.state {
            TorrentStatsState::Error => break Err(Error::FileChanged),
            TorrentStatsState::Paused if !stats.finished => break Err(Error::FileChanged),
            TorrentStatsState::Paused if !started => {
                started = true;
                if let Err(e) = s.unpause(&handle).await {
                    break Err(trouble(&e));
                }
            }
            _ => {}
        }
        all.limits(&s, &web);
        tx.send_modify(|p| {
            if let Some(l) = &stats.live {
                p.phase = Phase::Sharing;
                p.uploaded = stats.uploaded_bytes;
                p.up_speed = l.upload_speed.mbps * 1048576.0;
                p.connections = l.snapshot.peer_stats.live as usize;
            }
        });
        if job.until.is_some_and(|u| stats.uploaded_bytes >= u) {
            break Ok(());
        }
        tokio::select! {
            _ = stop.cancelled() => break Err(Error::Cancelled),
            _ = tokio::time::sleep(TICK) => {}
        }
    };
    all.drop_from(&s, &plan.hash).await;
    store.close(None);
    r.map(|()| Finished {
        path: job.path,
        size: want.iter().map(|i| plan.files[*i].size).sum(),
        fetched: 0,
        verified: true,
    })
}
