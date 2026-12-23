//! Windows, keys, time, and the way out.

use super::*;

impl App {
    /// Keep the computer awake and the taskbar up to date. Windows is only
    /// asked when something changed.
    pub fn tell_system(&mut self) {
        self.tell_tray();
        let Some(window) = self.raw_window else {
            return;
        };
        let zoom = self.settings.looks.zoom as f32 / 100.0;
        cinema::set_scale(system::scale(window) * zoom);
        let live = || self.list.items.iter().filter_map(|i| i.live.as_ref());
        let offline = |l: &list::Live| l.progress.phase == thrust::Phase::WaitingForInternet;
        let moving = live().any(|l| !offline(l));
        // Without internet there is nothing to stay awake for.
        let watching = self.player.as_ref().is_some_and(|p| p.now.playing);
        let awake = (self.settings.keep_awake && moving) || watching;
        let bar = match self.list.total().0 {
            _ if live().next().is_none() => system::Bar::Off,
            None => system::Bar::Busy,
            Some(s) if moving => system::Bar::Share((s * 1000.0) as u16),
            Some(s) => system::Bar::Waiting((s * 1000.0) as u16),
        };
        if awake != self.awake {
            self.awake = awake;
            system::keep_awake(awake);
        }
        if bar != self.bar {
            self.bar = bar;
            system::taskbar(window, bar);
        }
    }

    /// Our icon beside the clock is there for those who want it, and says how far everything is.
    fn tell_tray(&mut self) {
        if !tray::HERE {
            return;
        }
        let wanted = self.settings.on_close == OnClose::Tray && !self.closing;
        let now = wanted.then(|| {
            let t = i18n::t(self.settings.lang);
            let mut menu = vec![(tray::Press::Open, t.open_thrust)];
            let any = |s: &[Status]| self.list.items.iter().any(|i| s.contains(&i.status));
            if any(&[Status::Running, Status::Queued]) {
                menu.push((tray::Press::PauseAll, t.pause_all));
            }
            if any(&[Status::Paused]) {
                menu.push((tray::Press::ResumeAll, t.resume_all));
            }
            menu.push((tray::Press::Quit, t.quit));
            tray::State {
                tip: self.title(),
                menu,
                rtl: self.rtl(),
            }
        });
        if let (Some(now), Some((old, since))) = (&now, &self.tray) {
            // The speed changes all the time, and nobody reads that fast.
            let only_tip = now.menu == old.menu && now.rtl == old.rtl;
            if now == old || (only_tip && since.elapsed() < Duration::from_secs(2)) {
                return;
            }
        } else if now.is_none() && self.tray.is_none() {
            return;
        }
        self.tray = now.clone().map(|n| (n, std::time::Instant::now()));
        tray::show(now);
    }

    pub fn on_tray(&mut self, press: tray::Press) -> Task<Msg> {
        match press {
            tray::Press::Open => self.come_forward(),
            tray::Press::PauseAll => self.handle(Msg::PauseAll),
            tray::Press::ResumeAll => self.handle(Msg::ResumeAll),
            tray::Press::Quit => self.quit(),
        }
    }

    /// Away from the screen and the taskbar. Downloads go on, and so do songs.
    fn hide(&mut self) -> Task<Msg> {
        (self.hidden, self.focused) = (true, false);
        (self.ask_tray, self.ask_close) = (false, false);
        let mut all = vec![];
        if let Some(p) = &mut self.player {
            p.full = false;
            if p.now.playing && p.now.picture.is_some() && !p.out {
                all.push(self.on_play_pause());
            }
        }
        if let Some(w) = self.window {
            all.push(window::set_mode(w, window::Mode::Hidden));
        }
        Task::batch(all)
    }

    /// The main window in front of all others, wherever it was.
    pub fn come_forward(&mut self) -> Task<Msg> {
        let was_hidden = std::mem::take(&mut self.hidden);
        let Some(w) = self.window else {
            return Task::none();
        };
        let front = window::minimize(w, false).chain(window::gain_focus(w));
        if !was_hidden {
            return front;
        }
        self.bar = system::Bar::Off; // its button in the taskbar is a new one
        window::set_mode(w, window::Mode::Windowed).chain(front)
    }

    pub fn on_close_chosen(&mut self, what: OnClose) -> Task<Msg> {
        self.settings.on_close = what;
        let saved = self.save();
        let next = match what {
            OnClose::Tray => self.hide(),
            _ => self.quit(),
        };
        Task::batch([saved, next])
    }

    /// Stop everything safely, then leave.
    pub fn close(&mut self) -> Task<Msg> {
        self.closing = true;
        (self.ask_close, self.ask_tray) = (false, false);
        self.stop_playing();
        if self.list.running() == 0 {
            return Task::done(Msg::Quit);
        }
        self.list.stop_all();
        // The journal survives a hard end, so never wait for long.
        Task::future(async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Msg::Quit
        })
    }

    pub fn title(&self) -> String {
        let name = "Thrust";
        let (share, speed) = self.list.total();
        if self.list.running() == 0 {
            return name.into();
        }
        match share {
            Some(s) => format!(
                "{}% · {}/s - {name}",
                (s * 100.0) as u32,
                view::size(speed as u64)
            ),
            None => format!("{}/s - {name}", view::size(speed as u64)),
        }
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            event::listen_with(on_event),
            iced::system::theme_changes().map(Msg::SystemLook),
            Subscription::run(bridge::serve),
            Subscription::run(ticks),
            Subscription::run(tray::presses),
            match &self.player {
                Some(_) => iced::time::every(Duration::from_millis(250)).map(|_| Msg::Beat),
                None => Subscription::none(),
            },
        ])
    }

    pub fn on_escape(&mut self) -> Task<Msg> {
        if self.page == Page::Player {
            if self.player.as_ref().is_some_and(|p| p.full) {
                return self.full_screen(false);
            }
            self.page = Page::Downloads;
        } else if self.editing.is_some() {
            self.editing = None;
        } else if self.ask_close || self.ask_tray {
            (self.ask_close, self.ask_tray) = (false, false);
        } else if self.more.is_some() {
            self.more = None;
        } else if !self.many.doomed.is_empty() {
            self.many.doomed.clear();
        } else if self.many.renaming.is_some() {
            self.many.renaming = None;
        } else if self.many.files.is_some() {
            self.many.files = None;
        } else if self.page == Page::Downloads && !self.marked().is_empty() {
            return self.many(many::Do::Nothing);
        } else if self.page != Page::Downloads {
            self.page = Page::Downloads;
        } else {
            self.offer.clear();
        }
        Task::none()
    }

    pub fn on_tick(&mut self) -> Task<Msg> {
        let timed = self.list.items.iter().any(|i| i.at.is_some());
        if self.settings.hours.is_some() || timed {
            if !self.open_hours() {
                self.list.hours_over();
            }
            return self.changed();
        }
        // Numbers for the next start; the journals know the pieces.
        if self.list.running() > 0 {
            return self.save();
        }
        Task::none()
    }

    pub fn on_ask_close(&mut self) -> Task<Msg> {
        if self.closing {
            return Task::none();
        }
        match self.settings.on_close {
            _ if !tray::HERE => self.quit(),
            OnClose::Tray => self.hide(),
            // Whoever presses a second time wants it to be gone.
            OnClose::Ask if !self.ask_tray && !self.ask_close => {
                self.ask_tray = true;
                self.where_questions_are()
            }
            _ => self.quit(),
        }
    }

    /// Leave, but not without a word if a download would be lost.
    fn quit(&mut self) -> Task<Msg> {
        if self.closing {
            return Task::none();
        }
        if !self.ask_close && self.list.items.iter().any(|i| i.loses_everything()) {
            (self.ask_close, self.ask_tray) = (true, false);
            let page = self.where_questions_are();
            return Task::batch([page, self.come_forward()]);
        }
        self.close()
    }

    /// They stand above the list, and a film may cover it.
    fn where_questions_are(&mut self) -> Task<Msg> {
        self.page = Page::Downloads;
        match self.player.as_ref().is_some_and(|p| p.full) {
            true => self.full_screen(false),
            false => Task::none(),
        }
    }
}

pub fn to_top() -> Task<Msg> {
    iced::widget::operation::snap_to(view::CARDS, scrollable::RelativeOffset::START)
}

pub fn main_window() -> window::Settings {
    window::Settings {
        size: iced::Size::new(1000.0, 700.0 + bar::HEIGHT),
        min_size: Some(iced::Size::new(740.0, 480.0 + bar::HEIGHT)),
        ..any_window()
    }
}

/// What all our windows have in common.
pub fn any_window() -> window::Settings {
    window::Settings {
        icon: window::icon::from_rgba(LOGO.to_vec(), 64, 64).ok(),
        exit_on_close_request: false,
        decorations: !bar::OURS,
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Each window shows what it is for.
pub fn view_of(app: &App, id: window::Id) -> view::El<'_> {
    small::window(app, id)
        .or_else(|| float::window(app, id))
        .unwrap_or_else(|| frame::window(app))
}

pub fn on_event(e: Event, status: event::Status, id: window::Id) -> Option<Msg> {
    happened(e, status, id).map(|m| Msg::In(id, Box::new(m)))
}

pub fn happened(e: Event, status: event::Status, id: window::Id) -> Option<Msg> {
    match e {
        Event::Window(window::Event::Opened { .. }) => Some(Msg::Opened(id)),
        Event::Window(window::Event::Focused) => Some(Msg::Focused),
        Event::Window(window::Event::Unfocused) => Some(Msg::Unfocused),
        Event::Window(window::Event::FileDropped(p)) => Some(Msg::Dropped(p)),
        Event::Window(window::Event::Resized(s)) => Some(Msg::Resized(s)),
        Event::Window(window::Event::Moved(at)) => Some(Msg::Placed(at)),
        Event::Window(window::Event::CloseRequested) => Some(Msg::AskClose),
        Event::Keyboard(keyboard::Event::ModifiersChanged(k)) => Some(Msg::Many(many::Do::Keys(k))),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        }) => {
            if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                return Some(Msg::Escape);
            }
            if status == event::Status::Ignored && modifiers.is_empty() {
                use keyboard::key::Named;
                let m = match key {
                    keyboard::Key::Named(Named::Space) => Some(Msg::PlayPause),
                    keyboard::Key::Named(Named::ArrowLeft) => Some(Msg::Skip(-10.0)),
                    keyboard::Key::Named(Named::ArrowRight) => Some(Msg::Skip(10.0)),
                    keyboard::Key::Named(Named::ArrowUp) => Some(Msg::Louder(5)),
                    keyboard::Key::Named(Named::ArrowDown) => Some(Msg::Louder(-5)),
                    keyboard::Key::Named(Named::F11) => Some(Msg::FullScreen),
                    keyboard::Key::Named(Named::Enter) => Some(Msg::Enter),
                    keyboard::Key::Named(Named::Delete) => {
                        Some(Msg::Many(many::Do::Act(Act::Delete, None)))
                    }
                    _ => None,
                };
                if m.is_some() {
                    return m;
                }
                if key
                    .to_latin(physical_key)
                    .is_some_and(|c| c.eq_ignore_ascii_case(&'p'))
                {
                    return Some(Msg::Float(float::Do::Swap));
                }
            }
            if !modifiers.command() || modifiers.alt() {
                return None;
            }
            // By place on the keyboard, so it works in the Arabic layout too.
            match key.to_latin(physical_key)?.to_ascii_lowercase() {
                'v' if status == event::Status::Ignored => Some(Msg::Paste),
                'a' if status == event::Status::Ignored => Some(Msg::Many(many::Do::All)),
                'f' => Some(Msg::FindKey),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn ticks() -> impl futures::Stream<Item = Msg> {
    let every = tokio::time::interval(Duration::from_secs(20));
    futures::stream::unfold(every, |mut every| async move {
        every.tick().await;
        Some((Msg::Tick, every))
    })
    .skip(1)
}

/// What Windows wants us to open: a magnet link or a torrent file.
pub fn given() -> Vec<String> {
    let full = |a: String| match std::path::absolute(&a) {
        Ok(p) if p.is_file() => p.to_string_lossy().into_owned(),
        _ => a,
    };
    let all = std::env::args().skip(1);
    all.filter(|a| a != bridge::QUIET).map(full).collect()
}

pub fn second() -> Task<Msg> {
    Task::future(async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        Msg::Second
    })
}
