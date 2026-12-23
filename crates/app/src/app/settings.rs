//! Settings, looks, and what happens when all is done.

use super::*;

impl App {
    /// Work the colours out again after a change.
    pub fn restyle(&mut self) {
        self.pal = self.settings.looks.palette(self.system_dark);
        self.theme = self.pal.theme();
    }

    pub fn on_go(&mut self, p: Page) -> Task<Msg> {
        self.page = p;
        self.editing = None;
        if p == Page::Search {
            let focus = iced::widget::operation::focus(SEARCH_BOX);
            return Task::batch([focus, self.fill_shelves()]);
        }
        Task::none()
    }

    pub fn on_typed_color(&mut self, s: String) -> Task<Msg> {
        if let Some((f, _)) = self.editing
            && let Some(c) = look::parse(&s)
        {
            self.editing = Some((f, c.into()));
            self.settings.looks.set_own(f, Some(c));
            self.restyle();
        }
        self.typed_color = s;
        Task::none()
    }

    pub fn on_picked_color(&mut self, c: Hsva) -> Task<Msg> {
        if let Some((f, _)) = self.editing {
            self.editing = Some((f, c));
            self.typed_color = look::hex(c.into());
            self.settings.looks.set_own(f, Some(c.into()));
            self.restyle();
        }
        Task::none()
    }

    pub fn on_pasted_look(&mut self, text: Option<String>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        let text = text.unwrap_or_default();
        // Any JSON object would do for serde; a look names its template.
        let looks = text
            .contains("\"template\"")
            .then(|| serde_json::from_str(&text));
        let Some(Ok(looks)) = looks else {
            return self.say(t.no_look);
        };
        let looks: Looks = looks;
        self.settings.looks = looks.sane();
        self.editing = None;
        self.restyle();
        self.save()
    }

    pub fn on_take_magnets(&mut self) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        self.magnets = bridge::take_magnets().is_ok();
        self.say(if self.magnets {
            t.magnets_ours
        } else {
            t.not_saved
        })
    }

    pub fn on_pick_folder(&mut self) -> Task<Msg> {
        let from = self.settings.dir.clone();
        Task::future(async move {
            let picked = rfd::AsyncFileDialog::new()
                .set_directory(from)
                .pick_folder()
                .await;
            Msg::FolderPicked(picked.map(|f| f.path().to_path_buf()))
        })
    }

    pub fn on_second(&mut self) -> Task<Msg> {
        let busy = self.list.running() + self.list.waiting() > 0;
        match self.countdown {
            None => {}
            Some(_) if busy || self.closing => self.countdown = None,
            Some(_) if keep::busy(&self.home) => (self.countdown, self.not_yet) = (None, true),
            Some(0) => {
                self.countdown = None;
                let what = std::mem::take(&mut self.after);
                let saved = self.save();
                what.act();
                return saved;
            }
            Some(n) => {
                self.countdown = Some(n - 1);
                return second();
            }
        }
        Task::none()
    }
}

pub fn setup(s: &Settings) -> Setup {
    Setup {
        open_port: s.open_port,
        upload: s.upload.map(|kb| kb << 10),
        // For tests by hand: no strangers, only addresses in the link.
        alone: std::env::var_os("THRUST_ALONE").is_some(),
    }
}
