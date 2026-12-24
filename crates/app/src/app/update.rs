//! What can happen, and who takes care of it.

use super::*;

impl App {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        let mut next = self.handle(msg);
        let ready = |id: &u64| self.list.get(*id).is_some_and(player::can_play);
        if let Some(id) = self
            .watch_soon
            .filter(ready)
            .filter(|_| self.raw_window.is_some())
        {
            self.watch_soon = None;
            next = Task::batch([next, self.play(id, None)]);
        }
        self.feed_player();
        self.tell_system();
        let next = Task::batch([next, self.tend_small(), self.tend_float()]);
        if self.focused || next.units() == 0 {
            return next;
        }
        // iced looks at an answer that is ready at once only when the next event comes. A window
        // that is drawn has one right away; a hidden one waited up to 20 seconds, to quit for
        // example. What was not ready at once wakes it by itself.
        let a_moment = Task::future(tokio::task::yield_now());
        a_moment.discard().chain(next)
    }

    pub fn handle(&mut self, msg: Msg) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        match msg {
            Msg::Typed(s) => self.paste = s,
            Msg::Submit => return self.on_submit(),
            Msg::PastedInBox(s) => {
                self.paste = s;
                // The box drops line breaks, so read the original text.
                return iced::clipboard::read().map(|text| Msg::Pasted { text, in_box: true });
            }
            Msg::Paste => {
                return iced::clipboard::read().map(|text| Msg::Pasted {
                    text,
                    in_box: false,
                });
            }
            Msg::Pasted { text, in_box } => return self.on_pasted(text, in_box),
            Msg::ClipSeen(text) => return self.on_clip_seen(text),
            Msg::TakeOffer => {
                let links = std::mem::take(&mut self.offer);
                return self.add(&links);
            }
            Msg::DropOffer => self.offer.clear(),

            Msg::Progress(id, p) => return self.on_progress(id, p),
            Msg::Ended(id, r) => return self.on_ended(id, r),

            Msg::Small(what) => return self.small(what),
            Msg::Many(what) => return self.many(what),
            Msg::Bar(of, press) => return self.pressed(of, press),
            Msg::Maximized(on) => self.maximized = on,
            Msg::Settled => {
                self.settled = true;
                system::tidy_memory();
            }
            Msg::Moved(id, to) => return self.on_moved(id, to),
            Msg::In(id, m) if self.small.ask.id == Some(id) => {
                return match *m {
                    Msg::AskClose | Msg::Escape => self.small(Do::No),
                    Msg::Enter => self.small(Do::Yes),
                    _ => Task::none(),
                };
            }
            Msg::In(id, m) if self.small.mini.id == Some(id) => {
                return match *m {
                    Msg::AskClose | Msg::Escape => self.small(Do::Shut),
                    _ => Task::none(),
                };
            }
            Msg::In(id, m) if self.float.id == Some(id) => return self.in_float(*m),
            // A small window may say a last word after it has closed.
            Msg::In(id, m) if self.window == Some(id) => return self.handle(*m),
            Msg::In(..) | Msg::Enter | Msg::Placed(_) => {}
            Msg::Float(what) => return self.float(what),
            Msg::Tune(what) => return self.tune(what),
            Msg::Captions(what) => return self.captions(what),

            Msg::Shared(id, p) => self.list.shared(id, p),
            Msg::ShareEnded(id, r) => return self.on_share_ended(id, r),
            Msg::Share(id, on) => {
                if let Some(s) = self.list.get_mut(id).and_then(|i| i.torrent.as_mut()) {
                    s.share = Some(on);
                }
                return self.changed();
            }
            Msg::File(id, file) => return self.on_file(id, file),

            Msg::Pause(id) => {
                if !self.list.pause(id) {
                    return self.say(t.no_resume);
                }
                return self.changed();
            }
            Msg::Resume(id) => return self.on_resume(id),
            Msg::StartNow(id) => {
                self.list.start_now(id);
                return self.changed();
            }
            Msg::Print(id, s) => {
                self.prints.insert(id, s);
            }
            Msg::CheckPrint(id) => return self.on_check_print(id),
            Msg::Compared(id, sum) => return self.on_compared(id, sum),
            Msg::Restart(id) => {
                self.more = None;
                return self.again(vec![id]);
            }
            Msg::SavePage(id) => {
                self.list.restart(id, true);
                return self.changed();
            }
            Msg::Remove(id) => {
                self.more = None;
                self.new_links.remove(&id);
                self.list.remove(id);
                return self.changed();
            }
            Msg::Open(id) => return self.with_file(id, |p| open::that_detached(p).is_ok()),
            Msg::Reveal(id) => return self.with_file(id, downloads::reveal),
            Msg::CopyLink(id) => {
                if let Some(i) = self.list.get(id) {
                    let link = i.link.clone();
                    self.last_clip = link.clone(); // do not offer it back
                    return Task::batch([iced::clipboard::write(link), self.say(t.link_copied)]);
                }
            }
            Msg::Browse(id) => {
                // Only web links get into the list, so this opens the browser.
                if let Some(i) = self.list.get(id) {
                    let _ = open::that_detached(&i.link);
                }
            }
            Msg::More(id) => {
                self.more = Some(id);
                self.menu_at = self.pointer.get();
                self.chosen = Some(id); // the side panel follows
            }
            Msg::MenuOver => self.more = None,
            Msg::Picked(m) => {
                self.more = None;
                return self.handle(*m);
            }
            Msg::NewLink(id, s) => {
                self.new_links.insert(id, s);
            }
            Msg::UseNewLink(id) => return self.on_use_new_link(id),

            Msg::Show(f) => self.filter = f,
            Msg::Search(s) => self.search = s,
            Msg::PauseAll => {
                self.list.pause_all();
                return self.changed();
            }
            Msg::ResumeAll => {
                self.list.resume_all();
                return self.changed();
            }
            Msg::ClearFinished => {
                self.list.clear_finished();
                return self.changed();
            }
            Msg::LookForFiles => return self.look_for_files(),
            Msg::Looked(all) => {
                self.looking = false;
                self.list.found(all);
                self.gone_seen = self.gone_seen.min(self.list.gone_ones());
            }
            Msg::LeaveGone => self.gone_seen = self.list.gone_ones(),
            Msg::ClearGone => {
                self.list.clear_gone();
                return self.changed();
            }

            Msg::Go(p) => return self.on_go(p),
            Msg::Kind(k) => {
                let same = self.kind == Some(k) && self.page == Page::Downloads;
                self.kind = (!same).then_some(k);
                self.page = Page::Downloads;
            }
            Msg::Choose(id) => self.chosen = Some(id),
            Msg::Pref(p) => {
                self.pref = p;
                self.editing = None;
            }
            Msg::Try(s) => {
                self.settings = s;
                self.settings.looks = self.settings.looks.clone().sane();
                self.apply_limit();
                self.restyle();
            }
            Msg::Set(s) => {
                let _ = self.handle(Msg::Try(s));
                return self.changed();
            }
            Msg::Save => return self.save(),
            Msg::EditColor(f) => {
                self.editing = f.map(|f| {
                    let c = self.settings.looks.color(f, self.system_dark);
                    self.typed_color = look::hex(c);
                    (f, c.into())
                });
            }
            Msg::TypedColor(s) => return self.on_typed_color(s),
            Msg::PickedColor(c) => return self.on_picked_color(c),
            Msg::ResetColor(f) => {
                self.settings.looks.set_own(f, None);
                self.restyle();
                let _ = self.handle(Msg::EditColor(Some(f)));
                return self.save();
            }
            Msg::CopyText(s) => {
                self.last_clip = s.clone();
                return Task::batch([iced::clipboard::write(s), self.say(t.copied)]);
            }
            Msg::CopyLook => {
                let text = serde_json::to_string(&self.settings.looks).unwrap_or_default();
                return Task::batch([iced::clipboard::write(text), self.say(t.look_copied)]);
            }
            Msg::PasteLook => return iced::clipboard::read().map(Msg::PastedLook),
            Msg::PastedLook(text) => return self.on_pasted_look(text),
            Msg::ResetLook => {
                self.settings.looks = Looks::default();
                self.editing = None;
                self.restyle();
                return self.save();
            }
            Msg::HistorySearch(s) => self.history_search = s,
            Msg::OpenPast(p) => {
                if !(p.exists() && open::that_detached(&p).is_ok()) {
                    return self.say(t.file_missing);
                }
            }
            Msg::Again(link) => {
                self.page = Page::Downloads;
                return self.add(&[link]);
            }
            Msg::ClearHistory => {
                self.history.clear();
                let _ = store::save_history(&self.home, &mut self.history);
                // What was watched is history too.
                self.settings.stopped.clear();
                return self.save();
            }
            Msg::LookFor(s) => self.look.text = s,
            Msg::Look => return self.on_look(),
            Msg::Found(round, place, r) => self.look.answer(round, place, r),
            Msg::HitKind(k) => self.look.kind = k,
            Msg::Order(o) => self.look.order = o,
            Msg::Take(hit, watch) if hit.film => {
                let (finder, page) = (self.finder.clone(), hit.link.clone());
                self.look.taken.insert(page.clone());
                return Task::future(async move {
                    let at = finder.film(&page).await;
                    Msg::FilmAt(hit, watch, at)
                });
            }
            Msg::FilmAt(hit, _, Err(e)) => {
                self.look.taken.remove(&hit.link);
                return self.say(i18n::source_problem(self.settings.lang, &e).0);
            }
            Msg::FilmAt(hit, watch, Ok(link)) => return self.on_film_at(&hit, watch, link),
            Msg::OnShelf(s, r) => {
                if let Some(x) = self.look.shelves.iter_mut().find(|x| x.0 == s) {
                    x.1 = Some(r);
                }
            }
            Msg::OpenShelf(s) => {
                self.look.open = Some(s);
                return to_top();
            }
            Msg::Peek(h) => {
                self.look.peek = Some(*h);
                return to_top();
            }
            Msg::LookBack => {
                self.look.back();
                return Task::batch([to_top(), self.fill_shelves()]);
            }
            Msg::WantPicture(url) => return self.on_want_picture(url),
            Msg::Picture(url, p) => {
                let p = p.map_or(search::Pic::None, search::Pic::Here);
                self.look.pictures.insert(url, p);
            }
            Msg::AddPlace => {
                self.look.adding = !self.look.adding;
                self.look.wrong.clear();
                if self.look.adding {
                    return iced::widget::operation::focus(search::OWN_URL);
                }
            }
            Msg::Take(hit, watch) => return self.on_take(&hit, watch),
            Msg::OpenPage(p) => {
                // Only web addresses get here; see `thrust::search`.
                let _ = open::that_detached(p);
            }
            Msg::OwnUrl(s) => self.look.own.url = s,
            Msg::OwnKey(s) => self.look.own.key = s,
            Msg::AddOwn => {
                let own = self.look.own.clone();
                return self.look_at(vec![own]);
            }
            Msg::PasteOwn => return iced::clipboard::read().map(Msg::PastedOwn),
            Msg::PastedOwn(text) => return self.on_pasted_own(text),
            Msg::OwnChecked(typed, r) => return self.on_own_checked(typed, r),
            Msg::DropOwn(i) => {
                if i < self.settings.search.own.len() {
                    self.settings.search.own.remove(i);
                }
                return self.save();
            }
            Msg::LeaveOut(id) => return self.on_leave_out(id),

            Msg::Play(id, file) => return self.play(id, file),
            Msg::PickFilm => return self.on_pick_film(),
            Msg::FilmPicked(None) => {}
            Msg::FilmPicked(Some(p)) => return self.play_file(p),
            Msg::FilmLink(s) => self.film_link = s,
            Msg::PlayLink => return self.on_play_link(),
            Msg::Other(step) => {
                if let Some(n) = self.neighbour(step) {
                    return self.play_also(n);
                }
            }
            Msg::Beat => {
                let next = self.beat();
                return Task::batch([next, self.fit_float()]);
            }
            Msg::PlayPause => return self.on_play_pause(),
            Msg::Hold(v) => {
                if let Some(p) = &mut self.player {
                    p.held = Some(v);
                }
            }
            Msg::Let => return self.on_let(),
            Msg::Skip(by) => return self.on_skip(by),
            Msg::Louder(by) => {
                if self.watching() {
                    let v = self.settings.volume as i32 + by as i32;
                    return self.handle(Msg::Volume(v.clamp(0, 100) as u8));
                }
            }
            Msg::Volume(v) => {
                self.settings.volume = v;
                if let Some(s) = self.player.as_ref().and_then(|p| p.screen.as_ref()) {
                    s.volume(v as f64 / 100.0);
                }
            }
            Msg::FullScreen => return self.on_full_screen(),
            Msg::Stir => {
                if let Some(p) = &mut self.player {
                    p.stirred = std::time::Instant::now();
                }
            }
            Msg::StopPlaying => return self.on_stop_playing(),
            Msg::Subtitle(track) => return self.on_subtitle(track),
            Msg::GotSubtitle(n, lines) => {
                if let Some(p) = self.player.as_mut().filter(|p| p.track == Some(n)) {
                    p.lines = lines;
                }
            }
            Msg::Elsewhere => return self.on_elsewhere(),

            Msg::PickTorrent => return self.on_pick_torrent(),
            Msg::OpenThese(all) if all.is_empty() => {}
            Msg::OpenThese(all) => return self.open_these(all),
            Msg::TakeMagnets => return self.on_take_magnets(),
            Msg::PickFolder => return self.on_pick_folder(),
            Msg::FolderPicked(Some(dir)) => {
                self.settings.dir = dir;
                return self.save();
            }
            Msg::FolderPicked(None) => {}
            Msg::SystemLook(m) => {
                self.system_dark = m == iced::theme::Mode::Dark;
                self.restyle();
            }

            Msg::Connect => match bridge::connect(&self.home) {
                Ok(()) => self.connected = true,
                Err(_) => return self.say(t.connect_failed),
            },
            Msg::ShowExtension => {
                let _ = open::that_detached(bridge::extension_folder(&self.home));
            }
            Msg::SetAfter(a) => {
                self.after = a;
                self.countdown = None;
            }
            Msg::Second => return self.on_second(),
            Msg::StopCountdown => {
                self.countdown = None;
                self.after = After::Nothing;
            }

            Msg::Bridge(ask, reply) => return self.on_bridge(ask, reply),
            Msg::HoldOver(id) => {
                if self.holds.contains_key(&id) {
                    self.refuse(id, "too_slow");
                    return self.changed();
                }
            }

            Msg::Opened(id) => {
                self.window = Some(id);
                return window::raw_id::<Msg>(id).map(Msg::Handle);
            }
            Msg::Handle(h) => self.raw_window = Some(h),
            Msg::Unfocused => {
                self.focused = false;
                // In the background without work it should not be noticed at all.
                if self.settled && self.list.running() == 0 && self.player.is_none() {
                    system::tidy_memory();
                }
            }
            Msg::Dropped(p) => return self.on_dropped(p),
            Msg::Focused => {
                self.focused = true;
                let look = self.look_for_files();
                if self.settings.watch_clipboard {
                    let clip = iced::clipboard::read().map(Msg::ClipSeen);
                    return Task::batch([look, clip]);
                }
                return look;
            }
            Msg::Resized(s) => {
                (self.width, self.height) = (s.width, s.height);
                if let Some(w) = self.window {
                    return window::is_maximized(w).map(Msg::Maximized);
                }
            }
            Msg::Escape => return self.on_escape(),
            Msg::FindKey => return iced::widget::operation::focus(SEARCH_BOX),
            Msg::Tick => return self.on_tick(),
            Msg::NoticeOver(n) => {
                if self.notice.as_ref().is_some_and(|x| x.0 == n) {
                    self.notice = None;
                }
            }

            Msg::AskClose => return self.on_ask_close(),
            Msg::CloseAnyway => return self.close(),
            Msg::KeepOpen => self.ask_close = false,
            Msg::Tray(press) => return self.on_tray(press),
            Msg::OnClose(what) => return self.on_close_chosen(what),
            Msg::Quit => {
                let _ = store::save(&self.home, &self.settings, &self.list);
                tray::gone();
                return iced::exit();
            }
        }
        Task::none()
    }
}
