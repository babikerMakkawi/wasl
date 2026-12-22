//! Searching, and the shelves of the search page.

use super::*;

impl App {
    /// Ask for the shelves of the search page that are not there yet.
    pub fn fill_shelves(&mut self) -> Task<Msg> {
        let new = self.look.missing(&self.settings.search);
        Task::batch(new.into_iter().map(|s| {
            let finder = self.finder.clone();
            Task::future(async move { Msg::OnShelf(s, finder.shelf(s).await) })
        }))
    }

    /// Find out what these addresses are.
    pub fn look_at(&mut self, all: Vec<Own>) -> Task<Msg> {
        if self.look.checking > 0 {
            return Task::none();
        }
        let all = all.into_iter().filter(|o| !o.url.trim().is_empty());
        let all: Vec<_> = all.collect();
        self.look.wrong.clear();
        self.look.checking = all.len();
        Task::batch(all.into_iter().map(|mut own| {
            own.url = own.url.trim().to_string();
            let finder = self.finder.clone();
            Task::future(async move {
                let r = finder.detect(&own).await;
                Msg::OwnChecked(own.url, r)
            })
        }))
    }

    pub fn on_look(&mut self) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if self.look.text.trim().is_empty() {
            return Task::none();
        }
        let places = self.look.begin(&self.settings.search);
        if places.is_empty() {
            return self.say(t.no_sources);
        }
        let round = self.look.round;
        let ask = |(n, place)| {
            let (finder, text) = (self.finder.clone(), self.look.text.clone());
            Task::future(async move { Msg::Found(round, n, finder.ask(&place, &text).await) })
        };
        Task::batch(places.into_iter().map(ask))
    }

    pub fn on_film_at(&mut self, hit: Box<Hit>, watch: bool, link: String) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let Some(id) = self.list.add(&link, &self.settings.dir) else {
            return self.say(t.already);
        };
        let quality = self.settings.quality;
        if let Some(i) = self.list.get_mut(id) {
            let at = url::Url::parse(&link).ok();
            let end = at.map(|u| thrust::filename::extension(u.path()));
            // A stream gets its ending when it is joined.
            let end = end.filter(|e| !e.is_empty() && e != "m3u8");
            let end = end.map(|e| format!(".{e}")).unwrap_or_default();
            i.title = thrust::filename::sanitize(&format!("{}{end}", hit.title));
            i.quality = i.quality.or(quality);
        }
        self.watch_soon = watch.then_some(id).or(self.watch_soon);
        Task::batch([self.say(t.taken), self.changed()])
    }

    pub fn on_want_picture(&mut self, url: String) -> Task<Msg> {
        let all = &mut self.look.pictures;
        if all.contains_key(&url) {
            return Task::none();
        }
        // What scrolled away long ago can be fetched again.
        if all.len() >= 400 {
            all.clear();
        }
        all.insert(url.clone(), search::Pic::Asked);
        let finder = self.finder.clone();
        Task::future(async move {
            // A few at a time: they all come from the same place.
            static FEW: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
            let _one = FEW.acquire().await;
            let bytes = finder.picture(&url).await.unwrap_or_default();
            let small = tokio::task::spawn_blocking(move || search::small_picture(&bytes));
            Msg::Picture(url, small.await.ok().flatten())
        })
    }

    pub fn on_take(&mut self, hit: Box<Hit>, watch: bool) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let Some(id) = self.list.add(&hit.link, &self.settings.dir) else {
            return self.say(t.already);
        };
        self.watch_soon = watch.then_some(id).or(self.watch_soon);
        // Its files can be chosen right away on the first page.
        self.many.files = Some(id);
        Task::batch([self.say(t.taken), self.changed()])
    }

    pub fn on_pasted_own(&mut self, text: Option<String>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let text = text.unwrap_or_default();
        let all = text.lines().map(str::trim);
        let all = all.filter(|l| !l.contains(' ') && (l.contains('.') || l.contains(':')));
        let all = all.take(30).map(|l| Own {
            url: l.to_string(),
            ..Own::default()
        });
        let all: Vec<_> = all.collect();
        if all.is_empty() {
            return self.say(t.own_paste_about);
        }
        self.look_at(all)
    }

    pub fn on_own_checked(&mut self, typed: String, r: Result<Own, Error>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        self.look.checking = self.look.checking.saturating_sub(1);
        let own = match r {
            Ok(own) => own,
            Err(e) => {
                let (why, _) = i18n::source_problem(self.settings.lang, &e);
                self.look.wrong.push((typed, why));
                return Task::none();
            }
        };
        if self.look.own.url.trim() == typed {
            self.look.own = Own::default();
        }
        self.settings.search.own.retain(|o| o.url != own.url);
        self.settings.search.own.push(own);
        Task::batch([self.say(t.own_added), self.save()])
    }
}
