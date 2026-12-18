//! Clicks and types in the real view, without a window and without a network.
//! WASL_PICTURES=<folder> also saves a picture of every state in both languages.

use super::*;
use crate::list::Item;
use iced::keyboard::key::Named;
use iced_test::Simulator;
use wasl::Phase;

const SIZE: (f32, f32) = (1000.0, 900.0);

struct Desk {
    app: App,
    dir: tempfile::TempDir,
}

impl Desk {
    fn new(lang: Lang) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::open(dir.path().join("home")).0;
        app.settings = Settings {
            dir: dir.path().to_path_buf(),
            look: Look::Light,
            lang,
            ..Default::default()
        };
        Desk { app, dir }
    }

    fn say(&mut self, m: Msg) {
        let _ = self.app.update(m); // the tasks are never run here
    }

    fn screen(&self) -> Simulator<'_, Msg> {
        let fonts = [
            include_bytes!("../assets/IBMPlexSansArabic-Regular.ttf").as_slice(),
            include_bytes!("../assets/IBMPlexSansArabic-Medium.ttf").as_slice(),
            include_bytes!("../assets/IBMPlexSansArabic-SemiBold.ttf").as_slice(),
            include_bytes!("../assets/icons.ttf").as_slice(),
        ];
        let settings = iced::Settings {
            fonts: fonts.map(Into::into).to_vec(),
            default_font: style::FONT,
            ..Default::default()
        };
        Simulator::with_size(settings, SIZE, view::window(&self.app))
    }

    fn shows(&self, text: &str) -> bool {
        self.screen().find(text).is_ok()
    }

    /// Click on a word, like a person would.
    fn click(&mut self, text: &str) {
        let mut s = self.screen();
        s.click(text)
            .unwrap_or_else(|e| panic!("cannot click \"{text}\": {e}"));
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(!all.is_empty(), "\"{text}\" does nothing");
        for m in all {
            self.say(m);
        }
    }

    fn type_in(&mut self, id: String, text: &str) {
        let mut s = self.screen();
        s.click(iced::widget::Id::from(id)).unwrap();
        s.typewrite(text);
        // One message per letter; each holds the whole text so far.
        for m in s.into_messages().collect::<Vec<_>>() {
            self.say(m);
        }
    }

    fn enter(&mut self, id: String) {
        let mut s = self.screen();
        s.click(iced::widget::Id::from(id)).unwrap();
        s.tap_key(Named::Enter);
        for m in s.into_messages().collect::<Vec<_>>() {
            self.say(m);
        }
    }

    fn add(&mut self, name: &str) -> u64 {
        self.say(Msg::Pasted {
            text: Some(format!("https://example.com/{name}")),
            in_box: false,
        });
        self.app.list.items.last().unwrap().id
    }

    fn item(&self, id: u64) -> &Item {
        self.app.list.get(id).unwrap()
    }

    fn moves(&mut self, id: u64, phase: Phase, can_resume: bool) {
        let p = Progress {
            phase,
            name: self.item(id).name.clone(),
            path: Some(self.dir.path().join(&self.item(id).name)),
            size: Some(6 << 30),
            received: 2_600_000_000,
            speed: 25_000_000.0,
            seconds_left: Some(155),
            connections: 8,
            can_resume,
            map: "9999990099997000999999900009999000099999000099970009999000099300".into(),
            ..Default::default()
        };
        self.say(Msg::Progress(id, p));
    }

    fn ends(&mut self, id: u64, e: Error) {
        self.say(Msg::Ended(id, Err(e)));
    }

    fn finishes(&mut self, id: u64) {
        let f = Finished {
            path: self.dir.path().join(&self.item(id).name),
            size: 9 << 20,
            fetched: 9 << 20,
            verified: true,
        };
        self.say(Msg::Ended(id, Ok(f)));
    }

    fn picture(&self, name: &str) {
        let Some(to) = std::env::var_os("WASL_PICTURES") else {
            return;
        };
        let file = format!("{name}-{:?}", self.app.settings.lang);
        let path = PathBuf::from(to).join(file);
        let _ = self
            .screen()
            .snapshot(&self.app.theme())
            .unwrap()
            .matches_image(path);
    }
}

/// Everything a person can read must work in both languages.
fn both(f: impl Fn(Desk, &'static i18n::T)) {
    for lang in [Lang::En, Lang::Ar] {
        f(Desk::new(lang), i18n::t(lang));
    }
}

#[test]
fn a_typed_link_starts() {
    both(|mut d, t| {
        assert!(d.shows(t.empty_title));
        d.picture("empty");
        d.type_in(PASTE_BOX.into(), "https://example.com/film.mkv");
        assert_eq!(d.app.paste, "https://example.com/film.mkv");
        d.enter(PASTE_BOX.into());
        assert!(d.app.paste.is_empty());
        assert_eq!(d.app.list.items[0].status, Status::Running);
        assert!(d.shows("film.mkv") && d.shows(t.connecting));
        // The same link again is refused, kindly.
        d.say(Msg::Typed("https://example.com/film.mkv".into()));
        d.click(t.download);
        assert_eq!(d.app.list.items.len(), 1);
        assert!(d.shows(t.already));
        // Nonsense stays in the box to be corrected.
        d.say(Msg::Typed("hello".into()));
        d.click(t.download);
        assert!(d.shows(t.not_a_link) && d.app.paste == "hello");
    });
}

#[test]
fn pause_resume_and_delete() {
    both(|mut d, t| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, true);
        d.click(t.pause);
        assert!(d.item(id).live.as_ref().unwrap().stop.is_cancelled());
        d.ends(id, Error::Cancelled);
        assert!(d.shows(t.paused));
        d.click(t.resume);
        assert_eq!(d.item(id).status, Status::Running);
        d.click(t.more);
        d.picture("more");
        for s in [t.copy_link, t.open_in_browser, t.start_over] {
            assert!(d.shows(s), "{s}");
        }
        d.click(t.cancel_delete);
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty());
    });
}

#[test]
fn an_expired_link_gets_a_new_one() {
    both(|mut d, t| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, true);
        d.ends(id, Error::LinkExpired);
        d.picture("expired");
        d.click(t.continue_);
        assert!(d.shows(t.not_a_link), "an empty box must not do anything");
        d.type_in(view::new_link_box(id), "https://other.example/new");
        d.click(t.continue_);
        let i = d.item(id);
        assert_eq!(i.status, Status::Running);
        assert_eq!(i.new_link.as_deref(), Some("https://other.example/new"));
        assert!(i.received > 0, "progress must stay visible");
    });
}

#[test]
fn every_problem_has_words_and_a_button() {
    let all = [
        Error::InvalidUrl("x".into()),
        Error::LinkExpired,
        Error::NotFound,
        Error::Refused(403),
        Error::LoginRequired,
        Error::GotWebPage,
        Error::FileChanged,
        Error::HashMismatch {
            expected: "a".into(),
            actual: "b".into(),
        },
        Error::DiskFull { needed: 2, free: 1 },
        Error::Disk("x".into()),
        Error::Unreachable("x".into()),
        Error::ServerTrouble(503),
        Error::BadServer("x".into()),
        Error::AlreadyRunning,
        Error::NothingToResume("x".into()),
    ];
    both(|mut d, t| {
        for e in all.clone() {
            let id = d.add("film.mkv");
            let (title, fix) = i18n::problem(d.app.settings.lang, e.code(), &e.to_string());
            assert!(!fix.contains("--"), "no command-line advice here: {fix}");
            d.ends(id, e.clone());
            assert!(d.shows(&title) && d.shows(&fix), "{title} / {fix}");
            let buttons = [t.retry, t.start_over, t.continue_, t.save_page];
            assert!(buttons.iter().any(|b| d.shows(b)), "{e}: no way out");
            d.say(Msg::Remove(id));
        }
        let id = d.add("page");
        d.ends(id, Error::GotWebPage);
        d.click(t.save_page);
        assert!(d.item(id).allow_html && d.item(id).status == Status::Running);
    });
}

#[test]
fn copied_links_are_offered_never_started() {
    both(|mut d, t| {
        d.say(Msg::ClipSeen(Some("https://example.com/new.zip".into())));
        assert!(d.shows(t.copied_link) && d.shows("new.zip"));
        assert!(d.app.list.items.is_empty());
        d.say(Msg::DropOffer);
        d.say(Msg::ClipSeen(Some("https://example.com/new.zip".into())));
        assert!(!d.shows(t.copied_link), "once refused, never again");
        d.say(Msg::ClipSeen(Some(
            "a text with https://a.com/x in it".into(),
        )));
        assert!(!d.shows(t.copied_link));
        // Several links pasted at once are all added.
        d.say(Msg::Pasted {
            text: Some("https://a.com/1.zip\nhttps://a.com/2.zip".into()),
            in_box: false,
        });
        assert_eq!(d.app.list.items.len(), 2);
    });
}

#[test]
fn tabs_search_and_order() {
    both(|mut d, t| {
        d.app.settings.at_once = 1;
        let first = d.add("first.zip");
        d.add("second.mp3");
        let mut s = d.screen();
        let y = |s: &mut Simulator<'_, Msg>, n: &str| s.find(n).unwrap().bounds().y;
        assert!(y(&mut s, "first.zip") < y(&mut s, "second.mp3"));
        drop(s);
        d.finishes(first);
        d.click(t.finished);
        assert!(d.shows("first.zip") && !d.shows("second.mp3"));
        d.click(t.problems);
        assert!(d.shows(t.nothing_here));
        d.click(t.all);
        d.say(Msg::Search("SECOND".into()));
        assert!(!d.shows("first.zip") && d.shows("second.mp3"));
        d.say(Msg::Search(String::new()));
        d.click(t.clear_finished);
        assert!(!d.shows("first.zip"));
        d.click(t.pause_all);
        assert!(d.app.list.items.iter().all(|i| i.status == Status::Paused));
    });
}

#[test]
fn settings_work_at_once() {
    both(|mut d, t| {
        d.say(Msg::ToggleSettings);
        d.picture("settings");
        d.click("5 MB/s");
        assert_eq!(d.app.settings.limit, Some(5));
        d.click("16");
        assert_eq!(d.app.settings.connections, Some(16));
        d.click(t.dark);
        assert!(d.app.palette().dark);
        d.picture("settings-dark");
        let saved = store::load(&d.app.home).0;
        assert!(saved == d.app.settings);
        let other = if d.app.rtl() {
            "English"
        } else {
            "العربية"
        };
        let before = d.app.rtl();
        d.click(other);
        assert!(d.app.rtl() != before);
        d.say(Msg::Escape);
        assert!(!d.app.settings_open);
    });
}

#[test]
fn closing_warns_only_when_something_would_be_lost() {
    both(|mut d, t| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, false);
        assert!(!d.shows(t.pause) && d.shows(t.no_resume));
        d.say(Msg::AskClose);
        d.picture("ask-close");
        assert!(!d.app.closing);
        d.click(t.keep_open);
        assert!(!d.shows(t.close_anyway));
        d.say(Msg::AskClose);
        d.click(t.close_anyway);
        assert!(d.app.closing && d.shows(t.closing));
        assert!(d.item(id).live.as_ref().unwrap().stop.is_cancelled());

        let mut d = Desk::new(d.app.settings.lang);
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, true);
        d.say(Msg::AskClose);
        assert!(d.app.closing && !d.app.ask_close);
    });
}

#[test]
fn every_state_is_drawn() {
    both(|mut d, t| {
        d.app.settings.at_once = 5;
        let ids: Vec<u64> = ["a.iso", "b.mp4", "c.zip", "d.pdf", "e.exe", "f.mp3"]
            .iter()
            .map(|n| d.add(n))
            .collect();
        d.moves(ids[0], Phase::Downloading, true);
        d.moves(ids[1], Phase::WaitingForInternet, true);
        d.moves(ids[2], Phase::Checking, true);
        d.finishes(ids[3]);
        d.say(Msg::Pause(ids[4]));
        assert!(d.shows(t.checking) && d.shows(t.verified) && d.shows(t.paused));
        assert!(d.app.title().contains("MB/s"), "{}", d.app.title());
        d.picture("states");
        d.say(Msg::SwitchLook);
        d.app.width = 740.0;
        d.picture("states-dark");
    });
}
