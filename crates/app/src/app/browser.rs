//! What browsers hand over, and what they hear back.

use super::*;

/// The name the browser would like, made fit for a file.
fn title_of(name: &str) -> Option<String> {
    let some = !name.trim().is_empty();
    // A title, not a path: "Part 1/2" is one name.
    thrust::filename::sanitize(&name.replace(['/', '\\'], "-")).filter(|_| some)
}

/// The folder for things that belong together. Short, as names come behind it.
fn folder_of(name: &str) -> Option<String> {
    title_of(&name.chars().take(80).collect::<String>())
}

/// The number that "007 - The sea.jpg" begins with.
fn number_of(name: &str) -> Option<usize> {
    let (n, _) = name.split_once(" - ")?;
    (n.len() >= 3).then(|| n.parse().ok()).flatten()
}

impl App {
    /// The next free number in a folder of things that belong together.
    fn next_number(&self, dir: &std::path::Path) -> usize {
        let there = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let there = there.filter_map(|f| number_of(&f.file_name().to_string_lossy()));
        let coming = self.list.items.iter().filter(|i| i.dir == dir);
        let coming = coming.filter_map(|i| number_of(i.title.as_deref()?));
        there.chain(coming).max().unwrap_or(0) + 1
    }

    /// A browser offers a download. It starts right away, and the browser hears
    /// "accepted" only when the site really gives us the file.
    pub fn add_from_browser(&mut self, o: bridge::Offer, reply: Reply) -> Task<Msg> {
        let links = list::only_links(&o.url);
        let [link] = links.as_slice() else {
            reply.send(Answer::refused("invalid_url"));
            return Task::none();
        };
        if self.closing {
            reply.send(Answer::refused("closing"));
            return Task::none();
        }
        let mut film = o.film.clone();
        if let Some(k) = &mut film.kept {
            // Where it lies is our business, not the browser's.
            match keep::folder(&self.home, &k.id) {
                Some(dir) => k.folder = dir,
                None => {
                    reply.send(Answer::refused("unclear"));
                    return Task::none();
                }
            }
        }
        // All of it is on this disk, and nowhere else: ours from now on.
        let here = film.kept.is_some();
        // One name, so it cannot lead out of the folder for downloads.
        let folder = folder_of(&o.folder).filter(|_| here);
        let dir = match &folder {
            Some(f) => self.settings.dir.join(f),
            None => self.settings.dir.clone(),
        };
        let (id, new) = match self.list.with_link(link) {
            Some(i) if matches!(i.status, Status::Running | Status::Queued) => {
                reply.send(Answer::Accepted); // it is already on its way
                let id = i.id;
                self.watch_this(id);
                return Task::none();
            }
            // The browser may have what was missing, a sign-in for example.
            Some(i) => (i.id, false),
            None => match self.list.add(link, &dir) {
                Some(id) => (id, true),
                None => return Task::none(),
            },
        };
        let quality = self.settings.quality;
        if let Some(i) = self.list.get_mut(id) {
            i.session = o.session();
            i.title = title_of(&o.name).or(i.title.take());
            i.quality = o.quality.or(i.quality).or(quality);
            if !film.is_empty() {
                i.film = Some(film);
            }
            // The kind of a file does not move it out of the folder of its list.
            i.exact |= folder.is_some();
        }
        if folder.is_some() {
            reply.send(Answer::Accepted);
            self.list.start_now(id);
            return self.changed();
        }
        if new && self.asks_for(true) {
            self.ask_about(id);
        }
        self.list.start_now(id);
        self.holds.insert(id, (reply, new));
        if here {
            self.let_go(id);
        }
        self.offer.retain(|o| o != link);
        self.filter = Filter::All;
        let late = Task::future(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            Msg::HoldOver(id)
        });
        Task::batch([late, self.changed()])
    }

    /// Links chosen from a page. There is no browser download behind them, so
    /// they take their turn in the list.
    pub fn add_many(&mut self, all: Vec<bridge::Offer>, reply: Reply) -> Task<Msg> {
        if self.closing {
            reply.send(Answer::refused("closing"));
            return Task::none();
        }
        let mut count = 0;
        let mut numbers = std::collections::HashMap::new();
        for o in all {
            let links = list::only_links(&o.url);
            // Several that were chosen together: one folder, in the order of the page.
            let folder = folder_of(&o.folder).map(|f| self.settings.dir.join(f));
            let dir = folder.clone().unwrap_or_else(|| self.settings.dir.clone());
            if let [link] = links.as_slice()
                && let Some(id) = self.list.add(link, &dir)
            {
                count += 1;
                let number = folder.map(|f| {
                    let next = numbers.entry(f).or_insert_with_key(|f| self.next_number(f));
                    *next += 1;
                    *next - 1
                });
                let quality = self.settings.quality;
                if let Some(i) = self.list.get_mut(id) {
                    i.session = o.session();
                    i.title = title_of(&o.name);
                    if let Some(n) = number {
                        let name = i.title.take().unwrap_or_else(|| i.name.clone());
                        i.title = Some(format!("{n:03} - {name}"));
                        i.exact = true;
                    }
                    // The videos of a post have no links of their own. What was kept
                    // while it played never comes this way.
                    if !o.film.is_empty() && o.film.kept.is_none() {
                        i.quality = o.quality.or(quality);
                        i.film = Some(o.film.clone());
                    }
                }
                self.offer.retain(|o| o != link);
            }
        }
        reply.send(Answer::Added { count });
        if count == 0 {
            return Task::none();
        }
        let told = self.say(i18n::added(self.settings.lang, count));
        Task::batch([told, self.changed()])
    }

    /// The browser may forget its own: we have it, or nobody wants it.
    pub fn let_go(&mut self, id: u64) {
        let Some((reply, _)) = self.holds.remove(&id) else {
            return;
        };
        reply.send(Answer::Accepted);
        if self.list.get(id).is_some_and(|i| !i.asking) {
            self.watch_this(id);
        }
    }

    /// Give the download back to the browser.
    pub fn refuse(&mut self, id: u64, code: &str) {
        if let Some((reply, new)) = self.holds.remove(&id) {
            reply.send(Answer::refused(code));
            if new {
                self.list.remove(id);
            }
        }
    }

    pub fn on_bridge(&mut self, ask: Ask, reply: Reply) -> Task<Msg> {
        match ask {
            Ask::Hello => reply.send(Answer::ok()),
            // The messenger does these itself.
            Ask::Keep { .. } | Ask::Check { .. } | Ask::Forget { .. } => {
                reply.send(Answer::refused("unclear"))
            }
            Ask::Leave if self.list.items.iter().any(|i| i.loses_everything()) => {
                reply.send(Answer::refused("busy"))
            }
            Ask::Leave => {
                reply.send(Answer::ok());
                return self.close();
            }
            Ask::Show => {
                reply.send(Answer::ok());
                if let Some(w) = self.window {
                    return Task::batch([window::minimize(w, false), window::gain_focus(w)]);
                }
            }
            Ask::Add(o) => return self.add_from_browser(o, reply),
            Ask::Sizes(o) => return sizes_of(o, reply),
            Ask::AddMany { items } => return self.add_many(items, reply),
            Ask::Open { what } => {
                let front = self.handle(Msg::Bridge(Ask::Show, reply));
                return Task::batch([front, self.open_these(what)]);
            }
        }
        Task::none()
    }
}

/// A browser asks before it offers a film. Not being able to say is no trouble:
/// then it simply offers it.
pub fn sizes_of(o: bridge::Offer, reply: Reply) -> Task<Msg> {
    let opts = Options {
        session: o.session(),
        given: (!o.film.is_empty()).then_some(o.film),
        ..Default::default()
    };
    Task::future(async move {
        let look = thrust::sizes(&o.url, &opts);
        let all = tokio::time::timeout(Duration::from_secs(10), look).await;
        reply.send(match all {
            Ok(Ok(all)) => Answer::Sizes { all },
            _ => Answer::refused("no_sizes"),
        });
    })
    .discard()
}
