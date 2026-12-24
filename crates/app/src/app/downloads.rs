//! Downloads: adding them, running them, and what one can do with one of them.

use super::*;

impl App {
    /// Open a finished file, or say that it is gone.
    pub fn with_file(&mut self, id: u64, f: impl Fn(&std::path::Path) -> bool) -> Task<Msg> {
        let path = self.list.get(id).and_then(|i| i.path.clone());
        if path.is_some_and(|p| p.exists() && f(&p)) {
            return Task::none();
        }
        let told = self.say(i18n::t(self.settings.lang).file_missing);
        Task::batch([told, self.look_for_files()])
    }

    /// From the beginning. Some films have no link: only their page can hand them over again.
    pub fn again(&mut self, mut ids: Vec<u64>) -> Task<Msg> {
        let list = &self.list;
        let page = |id: &u64| list.get(*id).filter(|i| i.only_from_its_page());
        let page = ids.iter().find_map(page).map(|i| i.link.clone());
        ids.retain(|id| !self.list.get(*id).is_some_and(|i| i.only_from_its_page()));
        for id in ids {
            self.list.restart(id, false);
        }
        let told = match page {
            Some(p) => {
                if !cfg!(test) {
                    let _ = open::that_detached(p);
                }
                self.say(i18n::t(self.settings.lang).on_its_page)
            }
            None => Task::none(),
        };
        Task::batch([told, self.changed()])
    }

    /// Files are also deleted and moved outside of Thrust. Watching the disk for that would
    /// keep it awake, so this is asked when the window comes forward, one question at a time.
    pub fn look_for_files(&mut self) -> Task<Msg> {
        let all = self.list.to_find();
        if self.looking || all.is_empty() {
            return Task::none();
        }
        self.looking = true;
        Task::future(async move {
            let go = move || {
                let one = |(id, p): (u64, PathBuf)| {
                    let found = list::find(&p);
                    (id, p, found)
                };
                all.into_iter().map(one).collect()
            };
            let found = tokio::task::spawn_blocking(go).await;
            Msg::Looked(found.unwrap_or_default())
        })
    }

    /// Torrent files become magnet links; links stay what they are.
    pub fn open_these(&mut self, mut all: Vec<String>) -> Task<Msg> {
        let watch = all.first().is_some_and(|a| a == "--play");
        if watch {
            all.remove(0);
        }
        // One film of this computer: "Open with", or a drop.
        if let [one] = all.as_slice()
            && player::is_media(one)
            && std::path::Path::new(one).is_file()
        {
            return self.play_file(PathBuf::from(one));
        }
        let mut links = vec![];
        for one in &all {
            if !list::only_links(one).is_empty() {
                links.push(one.clone());
            } else {
                match self.read_torrent(std::path::Path::new(one), None) {
                    Some(l) => links.push(l),
                    None => return self.say(i18n::t(self.settings.lang).bad_torrent),
                }
            }
        }
        let done = self.add_from(&links, !watch);
        if let Some(l) = links.first().filter(|_| watch) {
            self.watch_soon = self.list.with_link(l).map(|i| i.id);
        }
        done
    }

    /// A small file that really is a torrent. `from`: the link it came from.
    pub fn read_torrent(&self, p: &std::path::Path, from: Option<&str>) -> Option<String> {
        let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= torrent::LARGEST_FILE);
        let named = thrust::filename::extension(&p.to_string_lossy()) == "torrent";
        let bytes = (small && named).then(|| std::fs::read(p).ok()).flatten()?;
        // A link with a question in it may hold a personal key.
        let from = from.filter(|l| !l.contains('?'));
        self.torrents.adopt(&bytes, from).ok()
    }

    pub fn add(&mut self, links: &[String]) -> Task<Msg> {
        self.add_from(links, false)
    }

    /// Let it begin, and ask as soon as there is something to say about it.
    pub fn ask_about(&mut self, id: u64) {
        self.list.start_now(id);
        if let Some(i) = self.list.get_mut(id) {
            i.asking = true;
        }
    }

    /// `outside`: another program gave us the links.
    pub fn add_from(&mut self, links: &[String], outside: bool) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if links.is_empty() {
            return self.say(t.not_a_link);
        }
        // Only the site's own page knows what is in such a list; our extension shows it there.
        if let [link] = links
            && let Some(page) = list::playlist_page(link)
        {
            self.offer.retain(|o| o != link);
            return self.say(if system::browse(&page) {
                t.list_opened
            } else {
                t.no_browser
            });
        }
        let new = links.iter().filter_map(|l| {
            let id = self.list.add(l, &self.settings.dir)?;
            Some((id, l.clone()))
        });
        let (ids, new): (Vec<u64>, Vec<String>) = new.unzip();
        let n = ids.len();
        if let Some(name) = crate::group::name_for(&new) {
            let g = self.list.group_named(&name);
            for id in ids {
                self.list.join(id, g);
            }
        }
        for i in self.list.items.iter_mut().rev().take(n) {
            i.quality = self.settings.quality;
        }
        self.offer.retain(|o| !links.contains(o));
        let told = match n {
            0 => return self.say(t.already),
            1 => Task::none(),
            n => self.say(i18n::added(self.settings.lang, n)),
        };
        // Many at once are not asked about one by one.
        if let [link] = links
            && self.asks_for(outside)
            && let Some(id) = self.list.with_link(link).map(|i| i.id)
        {
            self.ask_about(id);
        }
        // Show what was just added.
        self.page = Page::Downloads;
        self.kind = None;
        self.filter = Filter::All;
        self.search.clear();
        Task::batch([
            told,
            self.changed(),
            iced::widget::operation::snap_to(view::CARDS, scrollable::RelativeOffset::START),
        ])
    }

    /// Compare a finished file with the fingerprint the person gave.
    pub fn compare(&mut self, id: u64) -> Task<Msg> {
        let Some(path) = self.list.get(id).and_then(|i| i.path.clone()) else {
            return Task::none();
        };
        self.checking.insert(id);
        Task::future(async move {
            let sum = tokio::task::spawn_blocking(move || thrust::storage::sha256_file(&path));
            Msg::Compared(id, sum.await.ok().and_then(|r| r.ok()))
        })
    }

    /// The last download is over: tell the person, and do what they chose.
    pub fn all_done(&mut self) -> Task<Msg> {
        let mut tasks = vec![];
        if !self.focused
            && let Some(w) = self.window
        {
            // The taskbar button lights up. No sound, no pop-up.
            let calm = Some(window::UserAttention::Informational);
            tasks.push(window::request_user_attention(w, calm));
        }
        // The next video of a playlist is not in the list before it is whole.
        self.not_yet = self.after != After::Nothing && keep::busy(&self.home);
        if self.after != After::Nothing && !self.not_yet && self.countdown.is_none() {
            self.countdown = Some(60);
            if self.hidden {
                tasks.push(self.come_forward()); // the way to stop it is in the window
            }
            tasks.push(second());
        }
        Task::batch(tasks)
    }

    pub fn apply_limit(&self) {
        self.limiter.set(self.settings.limit.map(|mb| mb << 20));
        self.torrents.set(setup(&self.settings));
    }

    /// May the queue run at this hour?
    pub fn open_hours(&self) -> bool {
        let h = self.settings.hours;
        h.is_none_or(|h| system::open_at(h, system::hour()))
    }

    /// Fill the free places from the queue.
    pub fn start_ready(&mut self) -> Task<Msg> {
        let mut tasks = vec![];
        let open = self.open_hours();
        while !self.closing
            && let Some((id, job, stop)) = self.list.start_next(self.settings.at_once, open)
        {
            let Some(item) = self.list.get(id) else {
                continue;
            };
            let kb = item.limit.map(|kb| kb << 10);
            let own = Arc::new(Limiter::below(self.limiter.clone(), kb));
            let mut opts = Options {
                dir: item.dir.clone(),
                name: item.title.clone(),
                quality: item.quality,
                given: item.film.clone(),
                allow_html: item.allow_html,
                sha256: item.sha256.clone(),
                session: item.session.clone(),
                folder_for: (self.settings.sort && !item.exact).then_some(list::folder_for as _),
                homes: Homes {
                    kind: (!item.exact).then_some(list::folder_for as _),
                    at: self.settings.homes.clone().into_iter().collect(),
                },
                limiter: Some(own.clone()),
                torrents: Some(self.torrents.clone()),
                ..Default::default()
            };
            self.own_limits.insert(id, own);
            if let Some(n) = self.settings.connections {
                opts.max_connections = n;
                opts.per_server = n;
            }
            tasks.push(engine(id, job, opts, stop));
        }
        while !self.closing
            && let Some((id, job, stop)) = self.list.share_next(self.settings.share)
        {
            let opts = Options {
                limiter: Some(self.limiter.clone()),
                torrents: Some(self.torrents.clone()),
                ..Default::default()
            };
            tasks.push(engine(id, Job::Share(job), opts, stop));
        }
        Task::batch(tasks)
    }

    pub fn save(&mut self) -> Task<Msg> {
        match store::save(&self.home, &self.settings, &self.list) {
            Ok(()) => Task::none(),
            Err(_) => self.say(i18n::t(self.settings.lang).not_saved),
        }
    }

    /// After anything that changed the list.
    pub fn changed(&mut self) -> Task<Msg> {
        if !self.list.fresh.is_empty() {
            self.history.append(&mut self.list.fresh);
            let _ = store::save_history(&self.home, &mut self.history);
        }
        self.list.tidy_groups();
        let list = &self.list;
        let runs = |id: &u64| list.get(*id).is_some_and(|i| i.live.is_some());
        self.own_limits.retain(|id, _| runs(id));
        let mut all = vec![];
        while !self.closing
            && let Some((id, from, to)) = self.list.move_next()
        {
            all.push(Task::future(async move {
                let go = move || thrust::storage::relocate(&from, &to).ok();
                let to = tokio::task::spawn_blocking(go).await;
                Msg::Moved(id, to.ok().flatten())
            }));
        }
        for hash in std::mem::take(&mut self.list.gone) {
            let torrents = self.torrents.clone();
            let forget = async move { torrents.forget(&hash).await };
            all.push(Task::future(forget).discard());
        }
        all.push(self.start_ready());
        all.push(self.save());
        Task::batch(all)
    }

    pub fn on_submit(&mut self) -> Task<Msg> {
        if self.paste.trim().is_empty() {
            // The button works with a copied link too.
            return self.handle(Msg::Paste);
        }
        let links = list::typed_links(&self.paste);
        if !links.is_empty() {
            self.paste.clear();
        }
        self.add(&links)
    }

    pub fn on_pasted(&mut self, text: Option<String>, in_box: bool) -> Task<Msg> {
        let text = text.unwrap_or_default();
        let links = list::links_in(&text);
        if in_box {
            if links.is_empty() {
                return Task::none(); // keep it in the box to be edited
            }
            self.paste.clear();
        }
        self.last_clip = text;
        self.add(&links)
    }

    pub fn on_clip_seen(&mut self, text: Option<String>) -> Task<Msg> {
        let text = text.unwrap_or_default();
        if text != self.last_clip {
            self.offer = list::only_links(&text);
            self.offer.retain(|l| !self.list.has(l));
            self.last_clip = text;
        }
        Task::none()
    }

    pub fn on_progress(&mut self, id: u64, p: Progress) -> Task<Msg> {
        // A path means: the site answered with the real file.
        if p.path.is_some() {
            self.let_go(id);
        }
        if self.list.progress(id, p) {
            return self.save();
        }
        Task::none()
    }

    pub fn on_ended(&mut self, id: u64, r: Result<Finished, Error>) -> Task<Msg> {
        let magnet = matches!(r, Err(Error::IsMagnet(_)));
        match &r {
            _ if magnet => {}
            Err(e) if *e != Error::Cancelled && self.holds.contains_key(&id) => {
                self.list.ended(id, r.clone());
                self.refuse(id, e.code());
                return self.changed();
            }
            _ => self.let_go(id),
        }
        // A link to a torrent file: go on with what it stands for.
        if let Err(Error::IsMagnet(link)) = &r {
            self.let_go(id);
            self.list.becomes_torrent(id, link);
            return self.changed();
        }
        if let Ok(f) = &r
            && let Some(i) = self.list.get(id).filter(|i| i.torrent.is_none())
            && let from = i.session.headers.is_empty().then_some(i.link.as_str())
            && let Some(link) = self.read_torrent(&f.path, from)
        {
            let _ = std::fs::remove_file(&f.path); // we have our own copy
            self.list.becomes_torrent(id, &link);
            return self.changed();
        }
        self.list.ended(id, r);
        if self.closing {
            self.history.append(&mut self.list.fresh);
            let _ = store::save_history(&self.home, &mut self.history);
            if self.list.running() == 0 {
                return Task::done(Msg::Quit);
            }
            return Task::none();
        }
        if self.list.get(id).is_none_or(|i| i.finished()) && self.more == Some(id) {
            self.more = None;
        }
        let mut next = vec![self.changed()];
        let i = self.list.get(id);
        if i.is_some_and(|i| i.finished() && !i.verified && i.sha256.is_some()) {
            next.push(self.compare(id));
        }
        // One that still asks is not the end of the day.
        let over = |i: &list::Item| i.finished() && !i.asking;
        let over = self.list.get(id).is_some_and(over);
        if over && self.list.running() + self.list.waiting() == 0 {
            next.push(self.all_done());
        }
        Task::batch(next)
    }

    pub fn on_moved(&mut self, id: u64, to: Option<PathBuf>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let told = match &to {
            Some(_) => Task::none(),
            None => self.say(t.not_moved),
        };
        let old = self.list.get(id).and_then(|i| i.path.clone());
        self.list.moved(id, to);
        // The last one takes the empty folder of its group along.
        if let Some(was) = old.as_ref().and_then(|p| p.parent())
            && let Some(g) = self.list.get(id).and_then(|i| i.group)
            && let Some(now) = self.list.group(g).and_then(|g| g.dir.as_deref())
            && now != was
            && now.file_name() == was.file_name()
        {
            let _ = std::fs::remove_dir(was); // refuses if there is anything in it
        }
        if let (Some(old), Some(i)) = (old, self.list.get(id))
            && let Some(p) = self.history.iter_mut().rev().find(|p| p.path == old)
            && let Some(new) = &i.path
        {
            (p.path, p.name) = (new.clone(), i.name.clone());
            let _ = store::save_history(&self.home, &mut self.history);
        }
        Task::batch([told, self.changed()])
    }

    pub fn on_share_ended(&mut self, id: u64, r: Result<Finished, Error>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let told = match self.list.share_ended(id, &r) {
            true => Task::none(),
            false => self.say(t.share_stopped),
        };
        match self.closing {
            true => told,
            false => Task::batch([told, self.changed()]),
        }
    }

    pub fn on_file(&mut self, id: u64, file: Option<usize>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if !self.list.tick(id, file) {
            let done = self.list.get(id).is_some_and(|i| i.finished());
            return self.say(if done { t.file_is_here } else { t.one_file });
        }
        if let Some(s) = self.list.get(id).and_then(|i| i.torrent.as_ref()) {
            self.torrents.choose(&s.hash, &s.chosen());
        }
        self.changed()
    }

    pub fn on_resume(&mut self, id: u64) -> Task<Msg> {
        if self.open_hours() {
            self.list.resume(id);
        } else {
            self.list.start_now(id); // asked for by hand
        }
        self.changed()
    }

    pub fn on_check_print(&mut self, id: u64) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let typed = self.prints.get(&id).map_or("", |s| s);
        let Some(print) = list::fingerprint_in(typed) else {
            return self.say(t.not_a_print);
        };
        let Some(i) = self.list.get_mut(id) else {
            return Task::none();
        };
        i.sha256 = Some(print);
        let finished = i.finished();
        self.prints.remove(&id);
        let next = if finished {
            self.compare(id)
        } else {
            self.say(t.print_kept)
        };
        Task::batch([next, self.save()])
    }

    pub fn on_compared(&mut self, id: u64, sum: Option<String>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        self.checking.remove(&id);
        let Some(sum) = sum else {
            return self.say(t.file_missing);
        };
        let want = self.list.get(id).and_then(|i| i.sha256.clone());
        self.list.checked(id, want.as_deref() == Some(sum.as_str()));
        self.save()
    }

    pub fn on_use_new_link(&mut self, id: u64) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let links = list::typed_links(self.new_links.get(&id).map_or("", |s| s));
        let Some(link) = links.first() else {
            return self.say(t.not_a_link);
        };
        self.new_links.remove(&id);
        self.offer.retain(|o| o != link);
        self.list.resume_with(id, link);
        self.changed()
    }

    pub fn on_leave_out(&mut self, id: u64) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if !self.list.leave_out(id) {
            return self.say(t.one_file);
        }
        if let Some(s) = self.list.get(id).and_then(|i| i.torrent.as_ref()) {
            self.torrents.choose(&s.hash, &s.chosen());
        }
        self.save()
    }

    pub fn on_pick_torrent(&mut self) -> Task<Msg> {
        Task::future(async move {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Torrent", &["torrent"])
                .pick_files()
                .await;
            let name = |f: rfd::FileHandle| f.path().to_string_lossy().into_owned();
            Msg::OpenThese(picked.into_iter().flatten().map(name).collect())
        })
    }

    pub fn on_dropped(&mut self, p: PathBuf) -> Task<Msg> {
        if caption::is_one(&p) && self.page == Page::Player && self.player.is_some() {
            return self.captions(caption::Do::Files(vec![p]));
        }
        let name = p.to_string_lossy().into_owned();
        if thrust::filename::extension(&name) == "torrent" || player::is_media(&name) {
            // Several at once come one by one; the first of them plays.
            let just = self
                .dropped
                .is_some_and(|d| d.elapsed() < Duration::from_secs(1));
            if just && player::is_media(&name) {
                return Task::none();
            }
            self.dropped = player::is_media(&name).then(std::time::Instant::now);
            return self.open_these(vec![name]);
        }
        // A text file with links, or a Windows "internet shortcut".
        let small = std::fs::metadata(&p).is_ok_and(|m| m.len() <= 1 << 20);
        let text = small.then(|| std::fs::read(&p).ok()).flatten();
        let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
        self.add(&list::links_in(&text.replace("URL=", " ")))
    }
}

/// Run one download and report everything that happens to it.
pub fn engine(id: u64, job: Job, opts: Options, stop: CancellationToken) -> Task<Msg> {
    let share = matches!(job, Job::Share(_));
    Task::stream(iced::stream::channel(
        16,
        async move |mut out: futures::channel::mpsc::Sender<Msg>| {
            let handle = thrust::download(job, opts);
            let mut progress = handle.progress.clone();
            let stopper = handle.stopper();
            let mut end = std::pin::pin!(handle.wait());
            let (mut told, mut open) = (false, true);
            let result = loop {
                tokio::select! {
                    r = &mut end => break r,
                    _ = stop.cancelled(), if !told => {
                        told = true;
                        stopper.cancel();
                    }
                    c = progress.changed(), if open => {
                        if c.is_err() {
                            open = false;
                            continue;
                        }
                        let p = progress.borrow_and_update().clone();
                        let m = if share { Msg::Shared } else { Msg::Progress };
                        let _ = out.send(m(id, p)).await;
                    }
                }
            };
            let m = if share { Msg::ShareEnded } else { Msg::Ended };
            let _ = out.send(m(id, result)).await;
        },
    ))
}

/// Show a file in its folder, selected.
pub fn reveal(p: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A Windows path cannot contain quotes, so this is safe to build.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", p.display()))
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(p).spawn().is_ok()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        p.parent().is_some_and(|d| open::that_detached(d).is_ok())
    }
}
