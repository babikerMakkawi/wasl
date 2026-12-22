//! Playing films and songs.

use super::*;

impl App {
    pub fn play(&mut self, id: u64, file: Option<usize>) -> Task<Msg> {
        self.stop_playing();
        let Some(i) = self.list.get(id) else {
            return Task::none();
        };
        let all = player::media(i);
        // The one that was asked for, or the longest: a film, not its trailer.
        let pick = match file {
            Some(f) => all.into_iter().find(|m| m.0 == f),
            None => all.into_iter().max_by_key(|m| m.2),
        };
        let Some((file, name, size)) = pick else {
            return Task::none();
        };
        let p = Player::new(i, file, name, size);
        // A paused one goes on; otherwise there would be nothing to see.
        if matches!(i.status, Status::Paused | Status::Queued) {
            self.list.start_now(id);
        }
        self.begin(p)
    }

    /// Any film or song of this computer. It does not go into the list.
    pub fn play_file(&mut self, path: PathBuf) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        if size == 0 || !path.is_file() {
            return self.say(t.file_missing);
        }
        self.stop_playing();
        let old = self.settings.stopped.iter().find(|s| s.0 == path);
        let from = old.map(|s| s.1 as f64);
        self.begin(Player::of_file(player::Own::new(&path), size, from))
    }

    pub fn begin(&mut self, mut p: Player) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let from = player::bytes(self, &p, p.file);
        let mut tasks = vec![];
        if self.theatre.is_none() {
            let Ok(th) = Theatre::new() else {
                return self.say(t.cannot_play);
            };
            let th = Arc::new(th);
            self.theatre = Some(th.clone());
            tasks.push(Task::future(async move { th.serve().await }).discard());
        }
        let theatre = self.theatre.clone().expect("made above");
        p.url = theatre.open(&p.key(), &p.name, p.size, from);
        if !cfg!(test) {
            match cinema::Screen::open(&p.url) {
                Ok(s) => {
                    s.volume(self.settings.volume as f64 / 100.0);
                    p.screen = Some(s);
                }
                Err(_) => p.alone = true,
            }
        }
        self.player = Some(p);
        self.page = Page::Player;
        // Arabic subtitles for somebody who reads this window in Arabic.
        let mine = |t: &&(usize, String, u64)| {
            let n = player::language(&t.1).to_lowercase();
            matches!(n.as_str(), "ar" | "ara" | "arabic" | "عربي")
        };
        let mine = self
            .player
            .as_ref()
            .and_then(|p| p.tracks.iter().find(mine));
        if let Some(n) = mine.map(|t| t.0).filter(|_| self.rtl()) {
            tasks.push(self.handle(Msg::Subtitle(Some(n))));
        }
        tasks.push(self.captions_first());
        tasks.push(self.changed());
        Task::batch(tasks)
    }

    /// Another one of the same series: the same window, and the same look.
    pub fn play_also(&mut self, n: usize) -> Task<Msg> {
        let Some(p) = &self.player else {
            return Task::none();
        };
        let old = Some((p.full, p.out, p.tune, p.look));
        let page = self.page;
        let go = match p.own.as_ref().map(|o| o.all.get(n).cloned()) {
            Some(Some(path)) => self.play_file(path),
            Some(None) => return Task::none(),
            None => self.play(p.item, Some(n)),
        };
        if let (Some(p), Some(o)) = (&mut self.player, old) {
            (p.full, p.out, p.tune, p.look) = o;
            if p.out {
                self.page = page; // nobody has asked for the page of the player
            }
        }
        go
    }

    pub fn stop_playing(&mut self) {
        self.remember_place();
        let Some(p) = self.player.take() else { return };
        if let Some(t) = &self.theatre {
            t.close(&p.key());
            for (n, _, _) in &p.tracks {
                t.close(&format!("{}-{n}", p.item));
            }
        }
        if self.page == Page::Player && p.own.is_none() {
            self.page = Page::Downloads;
        }
    }

    /// Next time it goes on from here. Not from the first or the last moments.
    pub fn remember_place(&mut self) {
        let Some(p) = self.player.as_ref().filter(|p| p.now.ready) else {
            return;
        };
        let (at, length) = (p.now.at, p.now.length);
        let (id, file) = (p.item, p.file);
        let half = at > 30.0 && at < length - 60.0;
        if let Some(own) = &p.own {
            let path = own.path().to_path_buf();
            let all = &mut self.settings.stopped;
            all.retain(|s| s.0 != path);
            if half {
                all.push((path, at as u32));
            }
            let many = all.len().saturating_sub(200);
            all.drain(..many);
        } else if let Some(i) = self.list.get_mut(id) {
            if half {
                i.watched.insert(file, at as u32);
            } else {
                i.watched.remove(&file);
            }
        }
    }

    /// Tell the player where its bytes are now.
    pub fn feed_player(&mut self) {
        let Some(p) = &self.player else { return };
        if p.own.is_none() {
            let Some(i) = self.list.get(p.item) else {
                self.stop_playing(); // it was deleted
                return;
            };
            if let Some(t) = &self.theatre {
                t.change(&p.key(), player::source(self, i, p.file));
                for (n, _, _) in &p.tracks {
                    t.change(&format!("{}-{n}", p.item), player::source(self, i, *n));
                }
            }
        }
        let Some(p) = &self.player else { return };
        if !self.watching()
            && let Some(s) = &p.screen
        {
            s.frames.hide(); // the sound goes on
        }
    }

    pub fn beat(&mut self) -> Task<Msg> {
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        let Some(now) = p.screen.as_ref().map(|s| s.now()) else {
            return Task::none();
        };
        p.hear(now);
        let Some(s) = &p.screen else {
            return Task::none();
        };
        if p.now.ready
            && let Some(at) = p.from.take()
        {
            s.seek(at);
        }
        if !p.now.ended {
            return Task::none();
        }
        // The next one of the series by itself, then back to the list.
        let own = self.player.as_ref().and_then(|p| p.own.as_ref());
        match self.neighbour(1) {
            Some(n) if own.is_none_or(|o| o.goes_on()) => self.play_also(n),
            _ => Task::none(),
        }
    }

    pub fn neighbour(&self, step: i32) -> Option<usize> {
        let p = self.player.as_ref()?;
        let (all, here) = player::series(self, p);
        let n = usize::try_from(here? as i32 + step).ok()?;
        all.get(n).copied()
    }

    pub fn full_screen(&mut self, on: bool) -> Task<Msg> {
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        p.full = on;
        p.stirred = std::time::Instant::now();
        let mode = match on {
            true => window::Mode::Fullscreen,
            false => window::Mode::Windowed,
        };
        self.window
            .map_or(Task::none(), |w| window::set_mode(w, mode))
    }

    pub fn on_pick_film(&mut self) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        Task::future(async move {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter(t.films_and_songs, &player::MEDIA)
                .add_filter(t.any_file, &["*"])
                .pick_file()
                .await;
            Msg::FilmPicked(picked.map(|f| f.path().to_path_buf()))
        })
    }

    pub fn on_play_link(&mut self) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let link = self.film_link.trim().trim_matches('"').to_string();
        let file = PathBuf::from(&link);
        if file.is_absolute() && file.is_file() {
            self.film_link.clear();
            return self.play_file(file);
        }
        if list::only_links(&link).is_empty() {
            return self.say(t.not_a_link);
        }
        self.film_link.clear();
        self.open_these(vec!["--play".into(), link])
    }

    pub fn on_play_pause(&mut self) -> Task<Msg> {
        if self.watching()
            && let Some(p) = &mut self.player
            && let Some(s) = &p.screen
        {
            p.stirred = std::time::Instant::now();
            if p.now.ended {
                s.seek(0.0);
            }
            s.play(!p.now.playing);
            p.hear(s.now());
        }
        Task::none()
    }

    pub fn on_let(&mut self) -> Task<Msg> {
        if let Some(p) = &mut self.player
            && let (Some(v), Some(s)) = (p.held.take(), &p.screen)
        {
            s.seek(v);
            p.now.at = v;
        }
        Task::none()
    }

    pub fn on_skip(&mut self, by: f64) -> Task<Msg> {
        if self.watching()
            && let Some(p) = &mut self.player
            && let Some(s) = &p.screen
        {
            let to = (p.now.at + by).clamp(0.0, p.now.length.max(0.0));
            s.seek(to);
            p.now.at = to;
            p.stirred = std::time::Instant::now();
        }
        Task::none()
    }

    pub fn on_full_screen(&mut self) -> Task<Msg> {
        if self.page == Page::Player
            && let Some(p) = self.player.as_ref().filter(|p| !p.out)
        {
            let on = !p.full;
            return self.full_screen(on);
        }
        Task::none()
    }

    pub fn on_stop_playing(&mut self) -> Task<Msg> {
        let full = self.player.as_ref().is_some_and(|p| p.full);
        let back = if full {
            self.full_screen(false)
        } else {
            Task::none()
        };
        self.stop_playing();
        Task::batch([back, self.save()])
    }

    pub fn on_subtitle(&mut self, track: Option<usize>) -> Task<Msg> {
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        (p.track, p.captions.on) = (track, None);
        p.lines.clear();
        let Some((n, name, size)) = track.and_then(|n| p.tracks.iter().find(|t| t.0 == n).cloned())
        else {
            return Task::none();
        };
        let (id, key) = (p.item, format!("{}-{n}", p.item));
        let (Some(th), Some(i)) = (self.theatre.clone(), self.list.get(id)) else {
            return Task::none();
        };
        th.open(&key, &name, size, player::source(self, i, n));
        Task::future(async move {
            let bytes = th.whole(&key, 8 << 20).await.unwrap_or_default();
            let lines = tokio::task::spawn_blocking(move || player::read_subtitles(&bytes));
            Msg::GotSubtitle(n, lines.await.unwrap_or_default())
        })
    }

    pub fn on_elsewhere(&mut self) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let Some(p) = &self.player else {
            return Task::none();
        };
        if let Some(s) = &p.screen {
            s.play(false);
        }
        if !cinema::elsewhere(&p.url) {
            return self.say(t.no_player);
        }
        Task::none()
    }
}
