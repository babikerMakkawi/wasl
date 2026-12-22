//! Clicks and types in the real view, without a window and without a network.
//! THRUST_PICTURES=<folder> also saves a picture of every state in both languages.

use super::*;
use crate::list::Item;
use iced::keyboard::key::Named;
use iced_test::Simulator;
use thrust::Phase;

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
            looks: Looks {
                mode: look::Mode::Light,
                ..Default::default()
            },
            lang,
            ..Default::default()
        };
        app.restyle();
        app.height = 900.0;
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
        Simulator::with_size(
            settings,
            (self.app.width, self.app.height),
            frame::window(&self.app),
        )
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
        let Some(to) = std::env::var_os("THRUST_PICTURES") else {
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
        for s in [
            t.copy_link,
            t.open_in_browser,
            t.start_over,
            t.move_to,
            t.rename,
        ] {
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
        Error::BadTorrent("x".into()),
        Error::Protected,
        Error::LiveStream,
        Error::BadStream("x".into()),
    ];
    both(|mut d, t| {
        for e in all.clone() {
            let id = d.add("film.mkv");
            let (title, fix) = i18n::problem(d.app.settings.lang, e.code(), &e.to_string());
            assert!(!fix.contains("--"), "no command-line advice here: {fix}");
            d.ends(id, e.clone());
            assert!(d.shows(&title) && d.shows(&fix), "{title} / {fix}");
            let buttons = [t.retry, t.start_over, t.continue_, t.save_page, t.remove];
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
        d.say(Msg::Go(Page::Settings));
        d.click(t.connection);
        d.click("5 MB/s");
        assert_eq!(d.app.settings.limit, Some(5));
        d.click("16");
        assert_eq!(d.app.settings.connections, Some(16));
        d.click(t.appearance);
        d.click(t.dark);
        assert!(d.app.pal.dark);
        let saved = store::load(&d.app.home).0;
        assert!(saved == d.app.settings);
        let other = if d.app.rtl() {
            "English"
        } else {
            "العربية"
        };
        let before = d.app.rtl();
        d.click(t.general);
        d.click(other);
        assert!(d.app.rtl() != before);
        d.say(Msg::Escape);
        assert!(d.app.page == Page::Downloads);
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

/// An update asks the open window to leave. It is not a reason to lose anything.
#[test]
fn an_update_waits_for_what_cannot_be_resumed() {
    both(|mut d, _| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, false);
        let (reply, mut answer) = Reply::new();
        d.say(Msg::Bridge(Ask::Leave, reply));
        assert_eq!(answer.try_recv().unwrap(), Answer::refused("busy"));
        assert!(!d.app.closing && !d.app.ask_close);
        d.moves(id, Phase::Downloading, true);
        let (reply, mut answer) = Reply::new();
        d.say(Msg::Bridge(Ask::Leave, reply));
        assert_eq!(answer.try_recv().unwrap(), Answer::ok());
        assert!(d.app.closing);
    });
}

#[test]
fn every_state_is_drawn() {
    both(|mut d, t| {
        d.app.width = 1100.0;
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
        d.app.settings.looks.mode = look::Mode::Dark;
        d.app.restyle();
        d.picture("states-dark");
    });
}

fn offer(url: &str) -> bridge::Offer {
    bridge::Offer {
        url: url.into(),
        cookies: "id=secret".into(),
        ..Default::default()
    }
}

impl Desk {
    /// A browser offers a download. Returns its id and the way to the answer.
    fn offered(&mut self, url: &str) -> (Option<u64>, tokio::sync::oneshot::Receiver<Answer>) {
        let (reply, answer) = Reply::new();
        self.say(Msg::Bridge(Ask::Add(offer(url)), reply));
        (self.app.list.with_link(url).map(|i| i.id), answer)
    }
}

#[test]
fn a_browser_hears_accepted_only_when_the_file_comes() {
    let url = "https://example.com/film.mkv";
    let mut d = Desk::new(Lang::En);
    d.app.settings.at_once = 1;
    d.app.settings.hours = Some((system::hour() + 1, system::hour() + 1)).map(|(a, _)| {
        let a = a % 24;
        (a, (a + 1) % 24) // closed right now
    });
    d.add("waiting.zip");
    let (id, mut answer) = d.offered(url);
    let id = id.unwrap();
    // Somebody just clicked on it, so it does not wait for a place or an hour.
    assert_eq!(d.item(id).status, Status::Running);
    assert_eq!(d.item(id).session.headers[0].1, "id=secret");
    d.say(Msg::Progress(id, Progress::default()));
    assert!(answer.try_recv().is_err(), "nothing is known yet");
    d.moves(id, Phase::Downloading, true);
    assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
    // Offered again: it is already here.
    assert_eq!(d.offered(url).1.try_recv().unwrap(), Answer::Accepted);
    assert_eq!(d.app.list.items.len(), 2);
    // Cookies never reach the disk.
    let saved = std::fs::read_to_string(d.app.home.join("state.json")).unwrap();
    assert!(saved.contains("film.mkv") && !saved.contains("secret"));
}

#[test]
fn a_browser_gets_back_what_thrust_cannot_have() {
    let url = "https://example.com/film.mkv";
    let mut d = Desk::new(Lang::En);
    let (id, mut answer) = d.offered(url);
    d.ends(id.unwrap(), Error::LoginRequired);
    assert_eq!(
        answer.try_recv().unwrap(),
        Answer::refused("login_required")
    );
    assert!(
        d.app.list.items.is_empty(),
        "the browser has it now, not both"
    );

    let (id, mut answer) = d.offered(url);
    d.say(Msg::HoldOver(id.unwrap()));
    assert_eq!(answer.try_recv().unwrap(), Answer::refused("too_slow"));
    d.ends(id.unwrap(), Error::Cancelled);
    assert!(d.app.list.items.is_empty());

    let mut answer = d.offered("file:///c:/windows/notepad.exe").1;
    assert_eq!(answer.try_recv().unwrap(), Answer::refused("invalid_url"));

    // A download that needed a sign-in goes on with the browser's cookies.
    let id = d.add("film.mkv");
    d.ends(id, Error::LoginRequired);
    let (again, mut answer) = d.offered(url);
    assert_eq!(again, Some(id));
    d.moves(id, Phase::Downloading, true);
    assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
}

#[test]
fn waiting_ones_can_start_now() {
    both(|mut d, t| {
        d.app.settings.at_once = 1;
        d.add("first.zip");
        let id = d.add("second.zip");
        assert!(d.shows(t.queued));
        d.click(t.start_now);
        assert_eq!(d.item(id).status, Status::Running);
        // Outside the hours the card says until when it waits.
        let h = (system::hour() + 2) % 24;
        d.app.settings.hours = Some((h, (h + 1) % 24));
        d.add("third.zip");
        d.say(Msg::Tick);
        assert!(d.shows(&i18n::waits_until(d.app.settings.lang, h)));
        assert_eq!(d.app.list.running(), 2, "the first is still stopping");
        d.picture("hours");
    });
}

#[test]
fn a_fingerprint_can_be_given_before_or_after() {
    both(|mut d, t| {
        d.app.width = 1100.0;
        let good = "ab".repeat(32);
        let id = d.add("film.mkv");
        d.click(t.more);
        d.click(t.compare);
        d.type_in(view::print_box(id), "hello");
        d.click(t.check);
        assert!(d.shows(t.not_a_print));
        d.say(Msg::Print(id, format!("SHA256: {good}")));
        d.click(t.check);
        assert!(d.shows(t.print_kept));
        assert_eq!(d.item(id).sha256.as_deref(), Some(good.as_str()));
        // Finished without the engine having checked it: now it is compared.
        let f = Finished {
            path: d.dir.path().join("film.mkv"),
            size: 5,
            fetched: 5,
            verified: false,
        };
        d.say(Msg::Ended(id, Ok(f)));
        assert!(d.shows(t.comparing));
        d.picture("comparing");
        d.say(Msg::Compared(id, Some(good.clone())));
        assert!(d.shows(t.verified) && !d.shows(t.comparing));
        d.say(Msg::Compared(id, Some("cd".repeat(32))));
        assert!(d.shows(t.start_over) && !d.shows(t.verified));
    });
}

#[test]
fn sleeping_afterwards_can_be_stopped() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::Pref(Pref::Schedule));
        d.click(t.shut_down);
        d.say(Msg::Go(Page::Downloads));
        let id = d.add("film.mkv");
        let other = d.add("other.mkv");
        d.finishes(id);
        assert_eq!(d.app.countdown, None, "one is still running");
        d.finishes(other);
        assert_eq!(d.app.countdown, Some(60));
        d.say(Msg::Second);
        assert!(d.shows(&i18n::soon(d.app.settings.lang, false, 59)));
        d.picture("countdown");
        d.click(t.cancel);
        assert_eq!((d.app.countdown, d.app.after), (None, After::Nothing));

        // A new download stops the countdown by itself.
        d.say(Msg::SetAfter(After::Sleep));
        let id = d.add("third.mkv");
        d.finishes(id);
        assert!(d.app.countdown.is_some());
        d.add("fourth.mkv");
        d.say(Msg::Second);
        assert_eq!(d.app.countdown, None);
        assert_eq!(d.app.after, After::Sleep, "it counts again after that one");
    });
}

#[test]
fn new_settings_are_kept() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Settings));
        d.click(t.schedule);
        d.click("22 - 07");
        assert_eq!(d.app.settings.hours, Some((22, 7)));
        d.picture("settings-hours");
        let mut s = d.app.settings.clone();
        s.sort = true;
        d.say(Msg::Set(s.clone()));
        assert!(store::load(&d.app.home).0 == s);
        d.click(t.browsers);
        assert!(d.screen().find(t.connect).is_ok());
        d.app.connected = true;
        assert!(d.screen().find(t.show_folder).is_ok());
    });
}

#[test]
fn links_can_be_dropped_as_files() {
    let mut d = Desk::new(Lang::En);
    let shortcut = d.dir.path().join("a.url");
    std::fs::write(
        &shortcut,
        "[InternetShortcut]\r\nURL=https://a.com/x.zip\r\n",
    )
    .unwrap();
    d.say(Msg::Dropped(shortcut));
    let list = d.dir.path().join("list.txt");
    std::fs::write(&list, "https://a.com/1.zip\nhttps://a.com/2.zip").unwrap();
    d.say(Msg::Dropped(list));
    assert_eq!(d.app.list.items.len(), 3);
    d.say(Msg::Dropped(d.dir.path().join("gone.txt")));
    assert_eq!(d.app.list.items.len(), 3);
}

use crate::ui::look::{Mode, Template};

impl Desk {
    /// A list with every kind of card.
    fn fill(&mut self) -> Vec<u64> {
        self.app.settings.at_once = 5;
        let ids: Vec<u64> = [
            "ubuntu-26.04-desktop.iso",
            "Sintel.2160p.mkv",
            "blender-5.1.zip",
            "notes.pdf",
            "song.flac",
            "setup.exe",
        ]
        .iter()
        .map(|n| self.add(n))
        .collect();
        self.moves(ids[0], Phase::Downloading, true);
        self.moves(ids[1], Phase::Downloading, true);
        self.finishes(ids[3]);
        self.say(Msg::Pause(ids[4]));
        ids
    }

    fn look(&mut self, f: impl Fn(&mut Looks)) {
        let mut s = self.app.settings.clone();
        f(&mut s.looks);
        self.say(Msg::Set(s));
    }
}

/// Four templates, three pages, light and dark, two languages, two widths.
#[test]
fn every_template_shows_everything() {
    both(|mut d, t| {
        let ids = d.fill();
        d.ends(ids[2], Error::LinkExpired);
        for (template, name) in Template::ALL {
            for mode in [Mode::Dark, Mode::Light] {
                d.look(|l| (l.template, l.mode) = (template, mode));
                for wide in [true, false] {
                    d.app.width = if wide { 1280.0 } else { 760.0 };
                    let at = format!("{name} {mode:?} wide: {wide}");
                    d.say(Msg::Go(Page::Downloads));
                    for s in ["notes.pdf", "Sintel.2160p.mkv", t.paused_short, t.all] {
                        let found = d.shows(s) || s == t.paused_short && d.shows(t.paused);
                        assert!(found, "{at}: {s}");
                    }
                    let mut s = d.screen();
                    assert!(s.find(iced::widget::Id::new(PASTE_BOX)).is_ok(), "{at}");
                    drop(s);
                    if wide {
                        d.picture(&format!("{name}-{mode:?}"));
                    }
                    d.say(Msg::Go(Page::History));
                    assert!(d.shows(t.again) && d.shows(t.clear_history), "{at}");
                    d.say(Msg::Go(Page::Settings));
                    assert!(d.shows(t.template) || d.shows(t.general), "{at}");
                }
            }
        }
    });
}

#[test]
fn choosing_looks() {
    both(|mut d, t| {
        d.fill();
        d.app.width = 1280.0;
        d.say(Msg::Go(Page::Settings));
        d.picture("looks");
        for (template, name) in Template::ALL {
            d.click(name);
            assert_eq!(d.app.settings.looks.template, template);
        }
        d.click(t.light);
        assert!(!d.app.pal.dark);
        // Typing a colour changes the window at once, in any notation.
        d.click(t.c_main);
        d.picture("picker");
        d.say(Msg::TypedColor("rgb(255 99 71 / 50%)".into()));
        assert_eq!(d.app.settings.looks.own.len(), 1);
        assert_eq!(d.app.typed_color, "rgb(255 99 71 / 50%)", "stays as typed");
        let before = d.app.pal.fill;
        d.say(Msg::TypedColor("rgb(255 99".into()));
        assert!(d.shows(t.color_wrong) && d.app.pal.fill == before);
        d.say(Msg::PickedColor(Hsva {
            h: 0.6,
            s: 1.0,
            v: 1.0,
            a: 0.5,
        }));
        assert!(d.app.typed_color.starts_with('#') && d.app.typed_color.len() == 9);
        d.say(Msg::Save);
        assert!(store::load(&d.app.home).0 == d.app.settings);
        d.click(t.color_reset);
        assert!(d.app.settings.looks.own.is_empty() && d.app.editing.is_some());
        d.say(Msg::Escape);
        assert!(d.app.editing.is_none() && d.app.page == Page::Settings);
    });
}

#[test]
fn looks_can_be_shared() {
    let mut d = Desk::new(Lang::En);
    d.look(|l| (l.round, l.template) = (3, Template::Phosphor));
    let mine = d.app.settings.looks.clone();
    let text = serde_json::to_string(&mine).unwrap();
    d.say(Msg::ResetLook);
    assert!(d.app.settings.looks == Looks::default());
    d.say(Msg::PastedLook(Some("{\"a\":1}".into())));
    assert!(d.shows(d.t().no_look) && d.app.settings.looks == Looks::default());
    d.say(Msg::PastedLook(Some(text)));
    assert!(d.app.settings.looks == mine);
    // Numbers from a stranger cannot make the window unusable.
    d.say(Msg::PastedLook(Some(
        r#"{"template":"Cockpit","zoom":255,"solid":0}"#.into(),
    )));
    assert_eq!(
        (d.app.settings.looks.zoom, d.app.settings.looks.solid),
        (140, 30)
    );
}

impl Desk {
    fn t(&self) -> &'static i18n::T {
        i18n::t(self.app.settings.lang)
    }
}

#[test]
fn history_outlives_the_list() {
    both(|mut d, t| {
        let a = d.add("a.zip");
        d.finishes(a);
        let b = d.add("b.mp4");
        d.finishes(b);
        d.say(Msg::ClearFinished);
        assert!(d.app.list.items.is_empty());
        d.say(Msg::Go(Page::History));
        assert!(d.shows("a.zip") && d.shows("b.mp4"));
        d.say(Msg::HistorySearch("B.MP".into()));
        assert!(!d.shows("a.zip") && d.shows("b.mp4"));
        assert_eq!(store::load_history(&d.app.home).len(), 2);
        d.click(t.again);
        assert!(d.app.page == Page::Downloads && d.app.list.items.len() == 1);
        d.say(Msg::Go(Page::History));
        d.click(t.clear_history);
        assert!(d.shows(t.history_empty));
        assert!(store::load_history(&d.app.home).is_empty());
    });
}

#[test]
fn kinds_and_the_side_panel() {
    both(|mut d, t| {
        d.app.width = 1280.0;
        d.fill();
        d.click(t.video);
        assert!(d.shows("Sintel.2160p.mkv") && !d.shows("notes.pdf"));
        d.click(t.video);
        assert!(d.shows("notes.pdf"));
        d.look(|l| l.template = Template::Cockpit);
        d.click("notes.pdf");
        assert_eq!(
            d.app.chosen,
            d.app
                .list
                .items
                .iter()
                .find(|i| i.name == "notes.pdf")
                .map(|i| i.id)
        );
        assert!(d.shows(t.show_in_folder) && d.shows(t.source));
        assert_eq!(frame::dots(&d.app).here, 1.0);
    });
}

#[test]
fn the_dots_mean_something() {
    let mut d = Desk::new(Lang::En);
    assert!(frame::dots(&d.app).shape == look::Shape::Galaxy);
    d.look(|l| l.mode = look::Mode::Dark);
    // In pixels from the middle to the last star. An empty page is all sky.
    let reach = |d: &Desk| frame::dots(&d.app).spot.size * d.app.height * 1.78;
    for (w, h) in [
        (760.0, 520.0),
        (1000.0, 737.0),
        (1680.0, 865.0),
        (2560.0, 1400.0),
    ] {
        (d.app.width, d.app.height) = (w, h);
        let side = if w < 900.0 { 68.0 } else { 226.0 };
        let share = reach(&d) / ((w - side) / 2.0);
        assert!(share > 0.8, "{w}x{h}: only {share}");
        d.picture(&format!("sky-{w}"));
        if w == 1000.0 {
            d.look(|l| l.template = Template::DeepField);
            d.picture("sky-deep");
            d.look(|l| l.template = Template::Strand);
        }
    }
    let id = d.add("film.mkv");
    d.moves(id, Phase::Downloading, true);
    let large = reach(&d);
    d.picture("ring-2560");
    (d.app.width, d.app.height) = (1000.0, 737.0);
    assert!(
        large > reach(&d) * 1.5,
        "the ring grows with the window too"
    );
    let dots = frame::dots(&d.app);
    assert!(dots.shape == look::Shape::Ring && dots.energy > 0.5 && !dots.problem);
    d.ends(id, Error::LinkExpired);
    assert!(frame::dots(&d.app).problem);
    d.say(Msg::Settled);
    d.say(Msg::Unfocused);
    assert!(!frame::dots(&d.app).awake, "they rest in the background");
    d.look(|l| l.shape = look::Shape::Blob);
    assert!(frame::dots(&d.app).shape == look::Shape::Blob);
}

// --------------------------------------------------------------- torrents

const HASH: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";

fn magnet() -> String {
    format!("magnet:?xt=urn:btih:{HASH}&dn=Sintel&tr=udp%3A%2F%2Fa.example%3A80")
}

/// A real torrent file with two small files in it.
fn torrent_file() -> Vec<u8> {
    let file = |n: &str, size| format!("d6:lengthi{size}e4:pathl{}:{n}ee", n.len());
    let (a, b) = (file("film.mkv", 9000), file("words.srt", 500));
    let info = format!("d5:filesl{a}{b}e4:name7:Holiday12:piece lengthi16384e6:pieces20:");
    let mut t = format!("d4:info{info}").into_bytes();
    t.extend([7u8; 20]);
    t.extend(b"ee");
    t
}

impl Desk {
    fn swarm(&mut self, id: u64, phase: Phase) {
        let files = [
            ("Sintel.mkv", 700 << 20),
            ("Extras/making-of.mp4", 200 << 20),
            ("Subtitles/Sintel.ar.srt", 60 << 10),
            ("poster.jpg", 2 << 20),
        ];
        let files = files.map(|(path, size)| thrust::TorrentFile {
            path: path.into(),
            size,
            pad: false,
        });
        let p = Progress {
            phase,
            name: "Sintel".into(),
            path: Some(self.dir.path().join("Sintel")),
            size: Some(files.iter().map(|f| f.size).sum()),
            received: 400 << 20,
            speed: 9_000_000.0,
            seconds_left: Some(58),
            connections: 23,
            can_resume: true,
            uploaded: 30 << 20,
            files: Arc::new(files.to_vec()),
            files_done: Arc::new(vec![350 << 20, 50 << 20, 60 << 10, 0]),
            map: "9999990099997000999999900009999000099999000099970009999000099300".into(),
            ..Default::default()
        };
        self.say(Msg::Progress(id, p));
    }
}

#[test]
fn a_magnet_link_and_its_files() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.say(Msg::Typed(magnet()));
        d.click(t.download);
        let id = d.app.list.items[0].id;
        assert!(d.shows("Sintel"));
        // The same torrent, written in another way.
        d.say(Msg::Typed(format!(
            "magnet:?xt=urn:btih:{}",
            HASH.to_uppercase()
        )));
        d.click(t.download);
        assert!(d.shows(t.already) && d.app.list.items.len() == 1);
        d.say(Msg::Progress(
            id,
            Progress {
                phase: Phase::Searching,
                ..Default::default()
            },
        ));
        assert!(d.shows(t.searching));

        d.swarm(id, Phase::Downloading);
        assert!(d.shows(&i18n::people(l, 23)) && d.shows(&i18n::files_of(l, 4, 4)));
        d.click(t.more);
        assert!(!d.shows(t.open_in_browser) && !d.shows(t.check));
        d.click(t.choose_files);
        d.click("poster.jpg");
        d.click("Extras/making-of.mp4");
        d.picture("torrent");
        assert_eq!(d.item(id).torrent.as_ref().unwrap().only, Some(vec![0, 2]));
        assert_eq!(d.item(id).size, Some((700 << 20) + (60 << 10)));
        d.click("Sintel.mkv");
        d.click("Subtitles/Sintel.ar.srt");
        assert!(d.shows(t.one_file));
        d.click(t.all_files);
        assert_eq!(d.item(id).torrent.as_ref().unwrap().only, None);
        // It survives a restart of the program, choice and all.
        d.click("poster.jpg");
        let saved = store::load(&d.app.home).1;
        let s = saved.get(id).unwrap().torrent.as_ref().unwrap();
        assert_eq!((s.files.len(), s.only.clone()), (4, Some(vec![0, 1, 2])));
        assert_eq!(s.given, 30 << 20);

        // Finished: one more file can still be fetched.
        d.finishes(id);
        assert!(d.shows(t.done) && !d.shows(t.sharing));
        d.click("Sintel.mkv");
        assert!(d.shows(t.file_is_here) && d.item(id).finished());
        d.click("poster.jpg");
        let i = d.item(id);
        assert_eq!(i.status, Status::Running);
        assert_eq!(i.torrent.as_ref().unwrap().had, [0, 1, 2]);
        let thrust::Job::Torrent(j) = i.job() else {
            panic!("not a torrent")
        };
        assert!(j.more && j.only.is_none() && j.target.is_some());

        // Not any more: the new file goes, the finished ones stay.
        let part = d.dir.path().join("Sintel.part");
        std::fs::create_dir_all(&part).unwrap();
        for f in ["Sintel.mkv", "poster.jpg"] {
            std::fs::write(part.join(f), "x").unwrap();
        }
        d.say(Msg::Remove(id));
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty() && !part.exists());
        let back = d.dir.path().join("Sintel");
        assert!(back.join("Sintel.mkv").exists() && !back.join("poster.jpg").exists());
    });
}

#[test]
fn sharing_is_a_choice() {
    both(|mut d, t| {
        d.say(Msg::Pasted {
            text: Some(magnet()),
            in_box: false,
        });
        let id = d.app.list.items[0].id;
        d.swarm(id, Phase::Downloading);
        d.finishes(id);
        assert!(d.item(id).sharing.is_none(), "not without being asked");
        d.click(t.more);
        d.click(t.share);
        assert!(d.item(id).sharing.is_some() && d.shows(t.checking));
        let p = Progress {
            phase: Phase::Sharing,
            uploaded: 10 << 20,
            ..Default::default()
        };
        d.say(Msg::Shared(id, p));
        let gave = i18n::gave(d.app.settings.lang, "40.0 MB");
        assert!(d.shows(t.sharing) && d.shows(&gave), "30 before and 10 now");
        d.picture("sharing");
        assert_eq!(d.app.list.running(), 0, "it takes nobody's place");
        d.click(t.more);
        d.click(t.stop_sharing);
        let stop = &d.item(id).sharing.as_ref().unwrap().stop;
        assert!(stop.is_cancelled());
        d.say(Msg::ShareEnded(id, Err(Error::Cancelled)));
        assert!(d.item(id).sharing.is_none() && !d.shows(t.sharing));

        // "Always" in the settings leaves this one alone: the person stopped it.
        d.say(Msg::Go(Page::Settings));
        d.click(t.torrents);
        d.picture("torrent-settings");
        d.click(t.always);
        assert!(d.item(id).sharing.is_none());
        d.app
            .list
            .get_mut(id)
            .unwrap()
            .torrent
            .as_mut()
            .unwrap()
            .share = None;
        d.click(t.as_much);
        assert!(d.item(id).sharing.is_none(), "enough was given already");
        d.click(t.always);
        assert!(d.item(id).sharing.is_some());
        d.say(Msg::ShareEnded(id, Err(Error::FileChanged)));
        assert!(d.item(id).sharing.is_none(), "no endless tries");
        d.click("1 MB/s");
        assert_eq!(d.app.settings.upload, Some(1024));
    });
}

#[test]
fn torrent_files_from_everywhere() {
    both(|mut d, t| {
        let file = d.dir.path().join("a.torrent");
        std::fs::write(&file, torrent_file()).unwrap();
        // Dropped on the window, opened from Windows, or twice.
        d.say(Msg::Dropped(file.clone()));
        let i = &d.app.list.items[0];
        assert_eq!(
            (i.name.as_str(), i.status.clone()),
            ("Holiday", Status::Running)
        );
        assert!(i.link.starts_with("magnet:") && file.exists());
        let (reply, _answer) = Reply::new();
        let what = vec![file.to_string_lossy().into_owned()];
        d.say(Msg::Bridge(Ask::Open { what }, reply));
        assert!(d.app.list.items.len() == 1 && d.shows(t.already));
        let id = d.app.list.items[0].id;
        d.say(Msg::Remove(id));
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty() && d.app.list.gone.is_empty());

        // A link to one: the small file comes first, then what it stands for.
        let id = d.add("b.torrent");
        let small = d.dir.path().join("b.torrent");
        std::fs::write(&small, torrent_file()).unwrap();
        d.finishes(id);
        let i = d.item(id);
        assert_eq!(
            (i.name.as_str(), i.status.clone()),
            ("Holiday", Status::Running)
        );
        assert!(i.torrent.is_some() && !small.exists() && d.app.history.is_empty());

        // Something else with that name is just a file.
        let id = d.add("c.torrent");
        std::fs::write(d.dir.path().join("c.torrent"), "hello").unwrap();
        d.finishes(id);
        assert!(d.item(id).finished() && d.item(id).torrent.is_none());
        d.say(Msg::OpenThese(vec!["c:/nothing/here.torrent".into()]));
        assert!(d.shows(t.bad_torrent));
    });
}

#[test]
fn a_lonely_torrent_keeps_nobody_waiting() {
    let mut d = Desk::new(Lang::En);
    d.app.settings.at_once = 1;
    d.say(Msg::Pasted {
        text: Some(magnet()),
        in_box: false,
    });
    let film = d.add("film.mkv");
    assert_eq!(d.item(film).status, Status::Queued);
    let id = d.app.list.items[0].id;
    d.say(Msg::Progress(
        id,
        Progress {
            phase: Phase::Searching,
            ..Default::default()
        },
    ));
    d.say(Msg::Pause(0)); // anything that looks at the list again
    assert_eq!(d.item(film).status, Status::Running);
}

// ----------------------------------------------------------------- search

fn hit(title: &str, n: u8, kind: HitKind, size: u64, seeds: Option<u32>) -> Hit {
    let hash = format!("{n:02x}").repeat(20);
    Hit {
        title: title.into(),
        link: thrust::torrent::magnet(&hash, title, "").unwrap(),
        page: Some("https://example.org/page".into()),
        size: Some(size),
        seeds,
        web: seeds.is_none(),
        kind,
        year: Some(1968),
        ..Default::default()
    }
}

#[test]
fn searching_and_taking() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Search));
        assert!(d.shows(t.look_title) && d.shows(t.look_fair));
        d.picture("search-empty");
        d.say(Msg::Look);
        assert!(d.shows(t.look_title), "an empty question asks nobody");
        d.type_in(SEARCH_BOX.into(), "night of the living dead");
        d.enter(SEARCH_BOX.into());
        assert!(d.shows(t.looking) && d.shows("Internet Archive"));
        let round = d.app.look.round;
        let films = vec![
            hit("Night of the Living Dead", 1, HitKind::Video, 4 << 30, None),
            hit(
                "Night of the Living Dead, a very long title that does not fit into the row at all, restored",
                2,
                HitKind::Video,
                1 << 30,
                None,
            ),
        ];
        d.say(Msg::Found(round, 0, Ok(films)));
        let more = vec![
            hit(
                "Living Dead soundtrack",
                3,
                HitKind::Music,
                90 << 20,
                Some(12),
            ),
            hit(
                "Night of the Living Dead",
                1,
                HitKind::Video,
                4 << 30,
                Some(7),
            ),
            hit("Forgotten", 4, HitKind::Book, 9 << 20, Some(0)),
        ];
        d.say(Msg::Found(round, 1, Ok(more)));
        d.say(Msg::Found(round, 2, Err(Error::Unreachable("x".into()))));
        assert_eq!(d.app.look.found.len(), 4, "the same torrent only once");
        let l = d.app.settings.lang;
        assert!(d.shows(&i18n::sharing_now(l, 7)) && d.shows(t.nobody) && d.shows(t.on_web));
        d.picture("search");
        // An answer to an older question comes too late.
        d.say(Msg::Found(
            round - 1,
            0,
            Ok(vec![hit("Old", 9, HitKind::Data, 1, None)]),
        ));
        assert!(!d.shows("Old"));

        d.click(t.music);
        assert!(d.shows("Living Dead soundtrack") && !d.shows("Forgotten"));
        d.click(t.all);
        d.click(t.people);
        let y = |d: &Desk, s: &str| d.screen().find(s).unwrap().bounds().y;
        assert!(y(&d, "Living Dead soundtrack") < y(&d, "Night of the Living Dead"));
        d.click(t.size);
        assert!(y(&d, "Living Dead soundtrack") > y(&d, "Night of the Living Dead"));

        d.click(t.music);
        d.click(t.download);
        assert!(d.shows(t.in_list) && d.shows(t.taken));
        assert!(d.app.page == Page::Search, "to take more than one");
        let i = &d.app.list.items[0];
        assert_eq!(i.name, "Living Dead soundtrack");
        assert_eq!(i.status, Status::Running);
        assert_eq!(d.app.many.files, Some(i.id));
        // Every template, in the smallest window.
        d.say(Msg::HitKind(None));
        (d.app.width, d.app.height) = (740.0, 480.0);
        for (v, name) in look::Template::ALL {
            d.app.settings.looks.template = v;
            for s in ["Living Dead soundtrack", "Internet Archive", t.people] {
                assert!(d.shows(s), "{name}: {s}");
            }
            d.picture(&format!("search-{v:?}"));
        }
    });
}

#[test]
fn own_search_sources() {
    use thrust::search::Speaks;
    both(|mut d, t| {
        let url = "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab";
        d.say(Msg::Go(Page::Search));
        assert!(!d.shows(t.own_title));
        d.click(t.add_source);
        assert!(d.shows(t.own_title) && d.shows(t.own_about));
        d.type_in(search::OWN_URL.into(), &format!(" {url} "));
        d.type_in(search::OWN_KEY.into(), "secret-key");
        assert!(!d.shows("secret-key"));
        d.picture("search-add");
        d.click(t.add);
        assert!(d.shows(t.own_checking) && d.app.look.checking == 1);
        let l = d.app.settings.lang;
        d.say(Msg::OwnChecked(url.into(), Err(Error::LoginRequired)));
        let (why, _) = i18n::source_problem(l, &Error::LoginRequired);
        assert!(d.shows(why) && d.app.settings.search.own.is_empty());
        assert!(!d.app.look.own.url.is_empty(), "to correct it");
        d.click(t.add);
        let own = |name: &str, url: &str, speaks| Own {
            name: name.into(),
            url: url.into(),
            key: String::new(),
            speaks,
        };
        d.say(Msg::OwnChecked(
            url.into(),
            Ok(own("Mine", url, Speaks::Torznab)),
        ));
        assert!(d.shows(t.own_added) && d.shows("Mine") && !d.shows(why));
        assert!(d.app.look.own.url.is_empty() && d.app.look.checking == 0);

        // A whole list: what works is added, what does not is named.
        d.say(Msg::PastedOwn(Some("no address here".into())));
        assert_eq!(d.app.look.checking, 0);
        let list = "https://a.example/feed\n\n  talks.example \nhttps://b.example";
        d.say(Msg::PastedOwn(Some(list.into())));
        assert_eq!(d.app.look.checking, 3);
        let feed = own("Talks", "https://talks.example/rss", Speaks::Feed);
        d.say(Msg::OwnChecked("talks.example".into(), Ok(feed)));
        let bad = Err(Error::BadServer("x".into()));
        d.say(Msg::OwnChecked("https://b.example".into(), bad));
        assert!(d.shows("Talks") && d.shows(t.a_feed) && d.shows("https://b.example"));
        d.picture("search-sources");
        assert_eq!(d.app.settings.search.places().len(), 6);
        d.say(Msg::DropOwn(0));
        assert!(!d.shows("Mine") && d.shows("Talks"));
        let saved = store::load(&d.app.home).0.search.own;
        assert_eq!((saved.len(), saved[0].speaks), (1, Speaks::Feed));
        // The same place is in the settings.
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::Pref(Pref::Torrents));
        assert!(d.shows(t.own_title) && d.shows("Talks") && d.shows("Blender Studio"));
        d.say(Msg::DropOwn(0));
        let all = &mut d.app.settings.search;
        (all.archive, all.academic, all.free, all.films) = (false, false, false, false);
        d.say(Msg::LookFor("x".into()));
        d.say(Msg::Look);
        assert!(d.shows(t.no_sources));
    });
}

/// Shelves, a closer look, versions, pictures, and films that are only a page.
#[test]
fn looking_around() {
    use iced::widget::image::Handle;
    use thrust::search::Shelf;
    both(|mut d, t| {
        d.app.width = 1100.0;
        d.say(Msg::Go(Page::Search));
        assert_eq!(d.app.look.shelves.len(), Shelf::ALL.len());
        assert!(d.shows(t.open_films) && d.shows(t.audio_books));
        let many = |name: &str, kind| -> Vec<Hit> {
            let one = |n: u8| Hit {
                picture: Some(format!("https://p.example/{name}{n}.jpg")),
                ..hit(&format!("{name} {n}"), n, kind, 700 << 20, None)
            };
            (1..=30).map(one).collect()
        };
        let mut films = many("Open film", HitKind::Video);
        films[0].film = true;
        films[0].link = "https://films.example/videos/watch/a1".into();
        d.say(Msg::OnShelf(Shelf::OpenFilms, Ok(films)));
        d.say(Msg::OnShelf(
            Shelf::Music,
            Ok(many("Quiet song", HitKind::Music)),
        ));
        d.say(Msg::OnShelf(Shelf::Cartoons, Ok(vec![])));
        let gone = Err(Error::Unreachable("x".into()));
        d.say(Msg::OnShelf(Shelf::Books, gone));
        assert!(d.shows("Open film 1") && d.shows("Quiet song 2") && !d.shows("Open film 20"));
        assert!(!d.shows(t.cartoons), "an empty shelf takes no room");
        for n in 1..=6u8 {
            let colours = [40 * n, 90, 200 - 30 * n, 255];
            let p = Handle::from_rgba(64, 48, colours.repeat(64 * 48));
            let url = format!("https://p.example/Open film{n}.jpg");
            d.say(Msg::WantPicture(url.clone()));
            d.say(Msg::Picture(url, Some(p)));
        }
        d.say(Msg::Picture(
            "https://p.example/Quiet song1.jpg".into(),
            None,
        ));
        d.picture("shelves");
        d.click(t.see_all);
        assert!(d.shows("Open film 20") && !d.shows("Quiet song 1"));
        d.picture("shelf");

        // Only the site knows where the film is. Watching it starts by itself.
        d.click("Open film 1");
        assert!(d.shows(t.play) && d.shows(t.open_in_browser));
        d.picture("closely");
        d.click(t.play);
        assert!(d.shows(t.in_list) && d.app.list.items.is_empty());
        let film = Box::new(d.app.look.peek.clone().unwrap());
        let no = Err(Error::BadServer("x".into()));
        d.say(Msg::FilmAt(film.clone(), true, no));
        assert!(d.shows(t.play), "it can be tried again");
        let file = "https://films.example/static/77-1080.mp4".to_string();
        d.say(Msg::FilmAt(film, true, Ok(file)));
        let i = &d.app.list.items[0];
        assert_eq!(i.title.as_deref(), Some("Open film 1.mp4"));
        assert_eq!(i.link, "https://films.example/static/77-1080.mp4");
        d.click(t.back);
        d.click(t.back);
        assert!(d.shows(t.look_title) && d.shows(t.open_films));
        // What did not answer was asked again.
        let state = |d: &Desk| {
            let all = &d.app.look.shelves;
            all.iter()
                .find(|s| s.0 == Shelf::Books)
                .unwrap()
                .1
                .is_none()
        };
        assert!(state(&d));

        // Three versions of one film are one entry, until somebody looks closely.
        d.type_in(SEARCH_BOX.into(), "old film");
        d.enter(SEARCH_BOX.into());
        let round = d.app.look.round;
        let versions = [
            ("Old Film (1968) 1080p", 41, 9),
            ("Old.Film.1968.2160p", 42, 3),
            ("old film", 43, 1),
        ];
        let versions = versions.map(|(name, n, s)| hit(name, n, HitKind::Video, 1 << 30, Some(s)));
        d.say(Msg::Found(round, 0, Ok(versions.to_vec())));
        let n = i18n::versions(d.app.settings.lang, 3);
        assert!(d.shows("Old Film (1968) 1080p") && !d.shows("Old.Film.1968.2160p"));
        assert!(d.shows(&n) && d.shows("1080p"));
        d.click("Old Film (1968) 1080p");
        assert!(d.shows("Old.Film.1968.2160p") && d.shows("4K"));
        d.picture("versions");
        d.click(t.back);
        assert!(d.shows(&n));
        d.click(t.back);
        assert!(d.shows(t.look_title) && d.app.look.text.is_empty());
        // The smallest window, in every template.
        (d.app.width, d.app.height) = (740.0, 480.0);
        for (v, _) in look::Template::ALL {
            d.app.settings.looks.template = v;
            assert!(d.shows(t.look_title) && d.shows("Open film 2"));
        }
        d.picture("shelves-small");
    });
}

#[test]
fn files_that_changed_at_their_source() {
    both(|mut d, t| {
        d.say(Msg::Pasted {
            text: Some(magnet()),
            in_box: false,
        });
        let id = d.app.list.items[0].id;
        d.swarm(id, Phase::Downloading);
        let mut p = d.item(id).live.as_ref().unwrap().progress.clone();
        p.web = true;
        p.connections = 0;
        p.lost = Arc::new(vec![1, 3]);
        d.say(Msg::Progress(id, p.clone()));
        assert!(d.shows(&i18n::lost(d.app.settings.lang, 2)) && d.shows(t.from_web));
        d.picture("lost");
        d.click(t.leave_out);
        assert_eq!(d.item(id).torrent.as_ref().unwrap().only, Some(vec![0, 2]));
        p.lost = Arc::new(vec![0, 2]);
        d.say(Msg::Progress(id, p));
        d.click(t.leave_out);
        assert!(d.shows(t.one_file), "never nothing at all");
    });
}

#[test]
fn a_link_that_turns_out_to_be_a_magnet() {
    let mut d = Desk::new(Lang::En);
    let id = d.add("download.php");
    d.ends(id, Error::IsMagnet(magnet()));
    let i = d.item(id);
    assert_eq!(
        (i.name.as_str(), i.status.clone()),
        ("Sintel", Status::Running)
    );
    assert_eq!(i.torrent.as_ref().unwrap().hash, HASH);
}

#[test]
fn many_links_from_a_page() {
    let mut d = Desk::new(Lang::En);
    let offer = |url: &str| bridge::Offer {
        url: url.into(),
        cookies: "a=1".into(),
        ..Default::default()
    };
    let items = vec![
        offer("https://a.com/1.zip"),
        offer("https://a.com/2.zip"),
        offer("https://a.com/1.zip"),
        offer(&magnet()),
        offer("javascript:alert(1)"),
        offer("https://a.com/3.zip https://a.com/4.zip"),
    ];
    let (reply, mut answer) = Reply::new();
    d.say(Msg::Bridge(Ask::AddMany { items }, reply));
    assert_eq!(answer.try_recv(), Ok(Answer::Added { count: 3 }));
    let all = &d.app.list.items;
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].session.headers.len(), 1);
    assert!(all[2].torrent.is_some());
    // The browser's side writes it like this.
    let ask = r#"{"do":"add_many","items":[{"url":"https://a.com/1","referrer":"","user_agent":"","cookies":""}]}"#;
    assert!(matches!(serde_json::from_str(ask), Ok(Ask::AddMany { .. })));
    let told = serde_json::to_string(&Answer::Added { count: 3 }).unwrap();
    assert_eq!(told, r#"{"answer":"added","count":3}"#);
}

// ----------------------------------------------------------------- player

#[test]
fn watching_while_it_downloads() {
    both(|mut d, t| {
        d.app.width = 1250.0;
        d.say(Msg::Pasted {
            text: Some(magnet()),
            in_box: false,
        });
        let id = d.app.list.items[0].id;
        assert!(!d.shows(t.play), "nothing is known about it yet");
        d.swarm(id, Phase::Downloading);
        d.click(t.play);
        let p = d.app.player.as_ref().unwrap();
        assert_eq!(
            (p.name.as_str(), p.file),
            ("Sintel.mkv", 0),
            "the film, not its extras"
        );
        assert!(p.url.starts_with("http://127.0.0.1:") && d.app.page == Page::Player);
        // Arabic subtitles come by themselves in the Arabic window.
        assert_eq!(p.track, d.app.rtl().then_some(2));
        assert!(d.shows(t.now_playing) && d.shows(t.buffering));
        d.say(Msg::Subtitle(Some(2)));
        let lines =
            player::read_subtitles("1\n00:01:00,000 --> 00:01:05,000\nمرحبا بك\n".as_bytes());
        d.say(Msg::GotSubtitle(2, lines));
        d.app.player.as_mut().unwrap().now = cinema::Now {
            at: 62.0,
            length: 888.0,
            playing: true,
            ready: true,
            picture: Some((1280, 544)),
            sound: true,
            ..Default::default()
        };
        assert!(d.shows("مرحبا بك") && d.shows("1:02") && d.shows("14:48"));
        d.picture("player");
        // A computer that is too slow says so, for a moment.
        assert!(!d.shows(t.too_slow));
        let p = d.app.player.as_mut().unwrap();
        let now = p.now;
        p.hear(cinema::Now { slow: true, ..now });
        assert!(d.shows(t.too_slow) && d.shows(t.too_slow_about));
        d.picture("player-slow");
        let p = d.app.player.as_mut().unwrap();
        p.slow = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(20));
        p.hear(cinema::Now { slow: true, ..now });
        assert!(p.slow.is_none() || !d.shows(t.too_slow), "only once");
        d.app.player.as_mut().unwrap().now = now;
        d.click(t.subtitles);
        d.picture("captions");
        // They come a moment later than the film says.
        d.say(Msg::Captions(caption::Do::Delay(4.0)));
        assert!(!d.shows("مرحبا بك"));
        d.say(Msg::Captions(caption::Do::Delay(0.0)));
        assert!(d.shows("مرحبا بك"));
        d.click(t.subs_off);
        assert!(!d.shows("مرحبا بك"));
        d.click(t.shut);
        // The other film of the same torrent, and back.
        d.click(t.previous);
        assert_eq!(d.app.player.as_ref().unwrap().name, "making-of.mp4");
        d.click(t.next);
        let p = d.app.player.as_ref().unwrap();
        assert_eq!(p.name, "Sintel.mkv");
        assert_eq!(p.from, Some(62.0), "it goes on where it was");
        // It may finish meanwhile, or be deleted.
        d.finishes(id);
        assert!(d.app.player.is_some());
        d.click(t.full_screen);
        assert!(d.app.player.as_ref().unwrap().full && !d.shows(t.settings));
        d.say(Msg::Escape);
        assert!(!d.app.player.as_ref().unwrap().full && d.app.page == Page::Player);
        d.say(Msg::Remove(id));
        assert!(d.app.player.is_none() && d.app.page == Page::Downloads);
    });
}

/// A film that plays, as far as the page can tell.
fn plays(d: &mut Desk, t: &i18n::T, size: (u32, u32)) -> u64 {
    d.app.width = 1250.0;
    d.say(Msg::Pasted {
        text: Some(magnet()),
        in_box: false,
    });
    let id = d.app.list.items[0].id;
    d.swarm(id, Phase::Downloading);
    d.click(t.play);
    d.app.player.as_mut().unwrap().now = cinema::Now {
        at: 62.0,
        length: 888.0,
        playing: true,
        ready: true,
        picture: Some(size),
        sound: true,
        ..Default::default()
    };
    id
}

#[test]
fn any_film_of_this_computer() {
    both(|mut d, t| {
        d.app.width = 1250.0;
        d.click(t.player);
        assert!(d.shows(t.film_title) && d.shows(t.open_film));
        for (template, name) in Template::ALL {
            d.look(|l| l.template = template);
            for wide in [1250.0, 760.0] {
                d.app.width = wide;
                assert!(d.shows(t.film_title) && d.shows(t.play), "{name} {wide}");
                d.picture(&format!("open-{name}-{wide}"));
            }
        }
        d.app.width = 1250.0;
        let dir = d.dir.path().join("my films");
        std::fs::create_dir(&dir).unwrap();
        for n in ["Show s01e01.mkv", "Show s01e02.mkv", "Show s01e03.mkv"] {
            std::fs::write(dir.join(n), "film").unwrap();
        }
        let srt = "1\n00:01:00,000 --> 00:01:05,000\nBeside it\n";
        std::fs::write(dir.join("Show s01e02.srt"), srt).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        // From the menu "Open with" of Windows.
        d.say(Msg::OpenThese(vec![at("Show s01e02.mkv")]));
        let name = |d: &Desk| d.app.player.as_ref().unwrap().name.clone();
        assert_eq!(name(&d), "Show s01e02.mkv");
        assert!(d.app.page == Page::Player && d.app.list.items.is_empty());
        let play = |d: &mut Desk, at: f64, ended: bool| {
            d.app.player.as_mut().unwrap().now = cinema::Now {
                at,
                length: 888.0,
                playing: !ended,
                ended,
                ready: true,
                picture: Some((1280, 720)),
                sound: true,
                ..Default::default()
            };
        };
        play(&mut d, 62.0, false);
        assert!(
            d.shows("Beside it"),
            "subtitles beside the film come by themselves"
        );
        d.picture("own");
        // It stays when nothing is downloaded, and is remembered without being in the list.
        d.say(Msg::Tick);
        d.click(t.next);
        assert_eq!(name(&d), "Show s01e03.mkv");
        assert!(!d.shows(t.next) && d.shows(t.previous));
        d.say(Msg::Other(-1));
        let p = d.app.player.as_ref().unwrap();
        assert_eq!((p.name.as_str(), p.from), ("Show s01e02.mkv", Some(62.0)));
        play(&mut d, 62.0, false);
        d.say(Msg::StopPlaying);
        assert!(
            d.app.player.is_none() && d.shows(t.open_film),
            "ready for another one"
        );
        // Dropped, several at once: the first one plays.
        d.say(Msg::Go(Page::Downloads));
        d.say(Msg::Dropped(dir.join("Show s01e01.mkv")));
        d.say(Msg::Dropped(dir.join("Show s01e03.mkv")));
        assert_eq!(name(&d), "Show s01e01.mkv");
        d.say(Msg::FilmPicked(Some(dir.join("gone.mkv"))));
        assert!(d.shows(t.file_missing) && name(&d) == "Show s01e01.mkv");
        // What was watched goes with the history.
        assert!(!d.app.settings.stopped.is_empty());
        d.say(Msg::ClearHistory);
        assert!(d.app.settings.stopped.is_empty());
        // A link from the page of the player is downloaded and watched.
        d.say(Msg::StopPlaying);
        d.say(Msg::FilmLink("hello".into()));
        d.say(Msg::PlayLink);
        assert!(d.shows(t.not_a_link) && d.app.list.items.is_empty());
        d.say(Msg::FilmLink("https://example.com/film.mp4".into()));
        d.say(Msg::PlayLink);
        assert!(d.app.list.items.len() == 1 && d.app.film_link.is_empty());
    });
}

#[test]
fn the_film_in_a_window_of_its_own() {
    both(|mut d, t| {
        plays(&mut d, t, (1280, 720));
        assert!(d.app.float.id.is_none());
        d.click(t.pop_out);
        let id = d.app.float.id.expect("it is open");
        assert_eq!(d.app.float.size, iced::Size::new(480.0, 270.0));
        assert!(d.shows(t.popped) && !d.shows(t.full_screen));
        d.picture("popped");
        // Quiet until the mouse comes.
        assert!(!d.pane_shows(Pane::Float, t.pop_back));
        d.say(Msg::Float(float::Do::Over(true)));
        assert!(d.pane_shows(Pane::Float, t.pop_back) && d.pane_shows(Pane::Float, "14:48"));
        d.pane_picture(Pane::Float, "float");
        // The rest of Thrust can be used meanwhile, and the keys belong to the film.
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::In(id, Box::new(Msg::Louder(-5))));
        assert_eq!(d.app.settings.volume, 75);
        assert!(d.app.page == Page::Settings && d.app.float.id == Some(id));
        // Where it was and how wide comes back the next time.
        d.say(Msg::In(
            id,
            Box::new(Msg::Placed(iced::Point::new(40.0, 50.0))),
        ));
        let wide = iced::Size::new(640.0, 500.0);
        d.say(Msg::In(id, Box::new(Msg::Resized(wide))));
        let f = d.app.settings.float;
        assert_eq!((f.at, f.width), (Some((40.0, 50.0)), 640.0));
        // The next one of the series stays in that window.
        d.say(Msg::Other(-1));
        assert!(d.app.player.as_ref().unwrap().out && d.app.page == Page::Settings);
        assert_eq!(d.app.float.id, Some(id));
        d.pane_click(Pane::Float, t.pop_back);
        assert!(d.app.float.id.is_none() && d.app.page == Page::Player);
        assert!(!d.app.player.as_ref().unwrap().out);
    });
}

#[test]
fn closing_that_window_loses_nothing() {
    both(|mut d, t| {
        plays(&mut d, t, (720, 1280));
        d.click(t.pop_out);
        let (id, size) = (d.app.float.id.unwrap(), d.app.float.size);
        assert!(size.height > size.width, "a tall film has a tall window");
        d.say(Msg::In(id, Box::new(Msg::AskClose)));
        assert!(d.app.float.id.is_none() && d.app.player.is_some());
        assert!(d.app.page == Page::Player && !d.app.ask_close);
        d.say(Msg::Float(float::Do::Swap));
        assert!(d.app.float.id.is_some());
        d.say(Msg::StopPlaying);
        assert!(d.app.float.id.is_none() && d.app.player.is_none());
    });
}

#[test]
fn subtitles_from_elsewhere() {
    both(|mut d, t| {
        let id = plays(&mut d, t, (1280, 544));
        d.say(Msg::Subtitle(None));
        d.click(t.subtitles);
        // Without a key the site cannot be asked, and the page says why.
        assert!(d.shows(t.subs_about) && !d.shows(t.subs_find));
        d.picture("captions-key");
        d.say(Msg::Captions(caption::Do::Key("two words".into())));
        d.say(Msg::Captions(caption::Do::KeepKey));
        assert!(d.app.settings.subs.key.is_empty());
        d.say(Msg::Captions(caption::Do::Key(" abc123 ".into())));
        d.say(Msg::Captions(caption::Do::KeepKey));
        assert_eq!(d.app.settings.subs.key, "abc123");
        d.click(t.subs_find);
        assert!(d.shows(t.subs_busy));
        let film = d.app.player.as_ref().unwrap().key();
        let one = |name: &str, exact| thrust::subs::Found {
            file: 5,
            name: name.into(),
            language: "ar".into(),
            exact,
            ..Default::default()
        };
        let found = || Ok(vec![one("Sintel exact", true), one("Sintel other", false)]);
        // An answer for a film that is not on any more changes nothing.
        d.say(Msg::Captions(caption::Do::Found(
            "9-9".into(),
            false,
            found(),
        )));
        assert!(!d.shows("Sintel exact"));
        d.say(Msg::Captions(caption::Do::Found(
            film.clone(),
            false,
            found(),
        )));
        assert!(d.shows("Sintel exact") && d.shows("Sintel other"));
        d.picture("captions-found");
        let taken = thrust::subs::Taken {
            bytes: "1\n00:01:00,000 --> 00:01:05,000\nأهلا\n".into(),
            left: Some(4),
        };
        let took = |r| Msg::Captions(caption::Do::Took(film.clone(), one("Sintel", true), r));
        d.say(took(Err(thrust::subs::Why::Limit("5 hours".into()))));
        assert!(d.shows(&format!("{} (5 hours)", t.subs_limit)));
        d.say(took(Ok(taken)));
        assert!(d.shows("أهلا"), "it is shown at once");
        let p = d.app.player.as_ref().unwrap();
        assert!(p.captions.on == Some(0) && p.track.is_none());
        // A file of the person's own, dropped on the window.
        let own = d.dir.path().join("mine.srt");
        std::fs::write(&own, "1\n00:01:00,000 --> 00:01:05,000\nMy own\n").unwrap();
        d.say(Msg::Dropped(own));
        assert!(d.shows("My own"));
        let bad = d.dir.path().join("bad.srt");
        std::fs::write(&bad, "hello").unwrap();
        d.say(Msg::Captions(caption::Do::Files(vec![bad])));
        assert!(d.shows(t.subs_unread) && d.shows("My own"));
        d.say(Msg::Remove(id));
    });
}

#[test]
fn how_the_film_looks() {
    both(|mut d, t| {
        plays(&mut d, t, (1280, 544));
        assert!(!d.shows(t.filters));
        d.click(t.picture);
        for s in [t.filters, t.brightness, t.contrast, t.f_vivid] {
            assert!(d.shows(s), "{s}");
        }
        d.picture("tune");
        d.app.width = 760.0;
        for s in [t.picture, t.pop_out, t.full_screen] {
            assert!(d.shows(s), "{s}");
        }
        d.picture("tune-narrow");
        d.app.width = 1250.0;
        d.click(t.f_grey);
        let look = |d: &Desk| d.app.player.as_ref().unwrap().look;
        assert_eq!(look(&d).saturation, 0.0);
        d.say(Msg::Tune(tune::Do::Set(tune::What::Brightness, 0.3)));
        d.say(Msg::Tune(tune::Do::Turn));
        let l = look(&d);
        assert!(l.brightness == 0.3 && l.turn == 1 && l.saturation == 0.0);
        // The next film of the series looks the same.
        d.say(Msg::Other(-1));
        assert_eq!(look(&d), l);
        d.say(Msg::Tune(tune::Do::Reset));
        assert_eq!(look(&d), cinema::Look::default());
    });
}

#[test]
fn what_can_be_played() {
    both(|mut d, t| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, true);
        assert!(!d.shows(t.play), "this server gives no way to look into it");
        d.finishes(id);
        assert!(d.shows(t.play) && !d.shows(t.open));
        d.click(t.more);
        assert!(d.shows(t.open));
        let zip = d.add("a.zip");
        d.finishes(zip);
        assert!(d.item(zip).finished() && !player::can_play(d.item(zip)));
        // What Windows cannot play goes to another player.
        d.say(Msg::Play(id, None));
        d.app.player.as_mut().unwrap().alone = true;
        assert!(d.shows(t.cannot_play) && d.shows(t.other_player));
        d.click(t.stop);
        assert!(d.app.player.is_none());
    });
}

// ------------------------------------------------------- the small windows

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Ask,
    Mini,
    Float,
}

impl Desk {
    fn pane(&self, which: Pane) -> Simulator<'_, Msg> {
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
        let s = &self.app.small;
        let (view, id, size) = match which {
            Pane::Ask => (small::ask(&self.app), s.ask.id, s.ask.size()),
            Pane::Mini => (small::mini(&self.app), s.mini.id, s.mini.size()),
            Pane::Float => {
                let f = &self.app.float;
                (float::page(&self.app), f.id, f.size)
            }
        };
        assert!(id.is_some(), "this window is not open");
        Simulator::with_size(settings, size, view)
    }
    fn pane_shows(&self, which: Pane, text: &str) -> bool {
        self.pane(which).find(text).is_ok()
    }
    fn pane_click(&mut self, which: Pane, text: &str) {
        let mut s = self.pane(which);
        s.click(text)
            .unwrap_or_else(|e| panic!("cannot click \"{text}\": {e}"));
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(!all.is_empty(), "\"{text}\" does nothing");
        for m in all {
            self.say(m);
        }
    }
    fn pane_picture(&self, which: Pane, name: &str) {
        let Some(to) = std::env::var_os("THRUST_PICTURES") else {
            return;
        };
        let path = PathBuf::from(to).join(format!("{name}-{:?}", self.app.settings.lang));
        let shot = self.pane(which).snapshot(&self.app.theme()).unwrap();
        let _ = shot.matches_image(path);
    }
    /// From a browser, and the site has answered.
    fn comes(&mut self, name: &str) -> u64 {
        let id = self.offered(&format!("https://example.com/{name}")).0;
        let id = id.unwrap();
        self.moves(id, Phase::Downloading, true);
        id
    }
    fn asks(&self) -> bool {
        self.app.small.ask.id.is_some()
    }
}

#[test]
fn a_browser_download_asks_first_and_already_runs() {
    both(|mut d, t| {
        let url = "https://example.com/film.mkv";
        let (id, mut answer) = d.offered(url);
        let id = id.unwrap();
        // Nothing to ask yet: the site has not said a word.
        assert!(!d.asks() && d.item(id).status == Status::Running);
        d.moves(id, Phase::Downloading, true);
        assert!(d.asks() && d.app.small.mini.id.is_none());
        assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
        for s in [
            t.start,
            t.later,
            t.cancel,
            t.change,
            "6.00 GB",
            "example.com",
        ] {
            assert!(d.pane_shows(Pane::Ask, s), "{s}");
        }
        d.pane_picture(Pane::Ask, "ask");
        // Just "Start": it goes on as it is, in the small window.
        d.pane_click(Pane::Ask, t.start);
        assert!(!d.asks() && d.app.small.mini.id.is_some());
        let i = d.item(id);
        assert!(!i.asking && i.wish.is_none() && !i.live.as_ref().unwrap().stop.is_cancelled());
    });
}

#[test]
fn another_name_and_folder() {
    both(|mut d, t| {
        let id = d.comes("film.mkv");
        let there = d.dir.path().join("films");
        d.say(Msg::Small(Do::Name("my: film".into())));
        d.say(Msg::Small(Do::Dir(Some(there.clone()))));
        d.pane_click(Pane::Ask, &i18n::always_here(d.app.settings.lang, t.video));
        assert!(d.app.small.question.as_ref().unwrap().remember);
        d.pane_picture(Pane::Ask, "ask-changed");
        d.say(Msg::Small(Do::Yes));
        // The engine stops, the parts move, and it goes on over there.
        assert!(d.item(id).live.as_ref().unwrap().stop.is_cancelled());
        let old = d.item(id).path.clone().unwrap();
        std::fs::write(thrust::storage::part_path(&old), "x").unwrap();
        std::fs::write(thrust::storage::journal_path(&old), "x").unwrap();
        d.ends(id, Error::Cancelled);
        assert!(d.item(id).moving.is_some() && d.item(id).live.is_none());
        let new = there.join("my_ film.mkv");
        assert_eq!(d.item(id).wish.as_ref().unwrap().parent(), new.parent());
        assert!(
            d.item(id)
                .wish
                .as_ref()
                .unwrap()
                .to_string_lossy()
                .ends_with(".mkv")
        );
        let to = thrust::storage::relocate(&old, d.item(id).wish.as_ref().unwrap()).unwrap();
        d.say(Msg::Moved(id, Some(to.clone())));
        let i = d.item(id);
        assert!(i.live.is_some() && i.path == Some(to) && i.wish.is_none());
        // Videos go there from now on, and the settings can forget that.
        assert_eq!(d.app.settings.homes["Video"], there);
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::Pref(Pref::General));
        d.picture("own-folders");
        assert!(d.shows(t.own_folders));
        d.click(t.remove);
        assert!(d.app.settings.homes.is_empty());
    });
}

#[test]
fn later_at_a_time_or_by_hand() {
    both(|mut d, t| {
        let id = d.comes("film.mkv");
        d.pane_click(Pane::Ask, t.later);
        d.pane_click(Pane::Ask, t.at_time);
        d.pane_click(Pane::Ask, "+");
        assert!(d.pane_shows(Pane::Ask, "02:30"));
        d.pane_picture(Pane::Ask, "ask-later");
        d.pane_click(Pane::Ask, t.keep);
        assert!(!d.asks() && d.app.small.mini.id.is_none());
        d.ends(id, Error::Cancelled);
        let at = d.item(id).at.unwrap();
        assert!(at > list::now() && at <= list::now() + 25 * 3600);
        assert_eq!(system::clock(at).0, "02:30");
        assert!(d.item(id).live.is_none(), "it must wait");
        d.say(Msg::Show(Filter::All));
        assert!(d.shows(&i18n::starts_at(d.app.settings.lang, at)));
        d.picture("starts-later");
        // The time has come.
        d.app.list.get_mut(id).unwrap().at = Some(list::now() - 1);
        d.say(Msg::Tick);
        assert!(d.item(id).live.is_some() && d.item(id).at.is_none());

        let id = d.comes("other.zip");
        d.pane_click(Pane::Ask, t.later);
        d.pane_click(Pane::Ask, t.by_hand);
        d.pane_click(Pane::Ask, t.keep);
        d.ends(id, Error::Cancelled);
        assert_eq!(d.item(id).status, Status::Paused);
    });
}

#[test]
fn no_leaves_nothing_behind() {
    both(|mut d, t| {
        // Still loading.
        let id = d.comes("film.mkv");
        d.pane_click(Pane::Ask, t.cancel);
        assert!(!d.asks());
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty());
        // So small that it was finished before the answer.
        let id = d.comes("note.pdf");
        std::fs::write(d.dir.path().join("note.pdf"), "x").unwrap();
        d.app.after = After::ShutDown;
        d.finishes(id);
        assert!(d.asks() && d.pane_shows(Pane::Ask, t.is_here));
        assert!(d.app.countdown.is_none(), "not while somebody is asked");
        d.pane_click(Pane::Ask, t.cancel);
        assert!(d.app.list.items.is_empty() && d.app.history.is_empty());
        assert!(!d.dir.path().join("note.pdf").exists());
        // The same, but it is wanted somewhere else.
        let id = d.comes("note.pdf");
        std::fs::write(d.dir.path().join("note.pdf"), "x").unwrap();
        d.finishes(id);
        d.say(Msg::Small(Do::Name("letter.pdf".into())));
        d.pane_click(Pane::Ask, t.start);
        let (from, to) = (d.item(id).path.clone().unwrap(), d.item(id).wish.clone());
        let to = thrust::storage::relocate(&from, &to.unwrap()).unwrap();
        d.say(Msg::Moved(id, Some(to.clone())));
        assert!(d.item(id).name == "letter.pdf" && d.app.history[0].path == to);
    });
}

#[test]
fn many_questions_are_one_window() {
    both(|mut d, t| {
        let ids = ["a.zip", "b.zip", "c.zip"].map(|n| d.comes(n));
        let first = d.app.small.ask.id;
        assert_eq!(d.app.small.asks, ids);
        assert!(d.pane_shows(Pane::Ask, &i18n::more_waiting(d.app.settings.lang, 2)));
        d.pane_picture(Pane::Ask, "ask-many");
        d.pane_click(Pane::Ask, t.start);
        assert!(d.app.small.ask.id == first && d.app.small.question.as_ref().unwrap().id == ids[1]);
        d.pane_click(Pane::Ask, t.start_all);
        assert!(!d.asks() && d.app.list.items.iter().all(|i| !i.asking));
        // One progress window for all three, to go through.
        assert!(d.pane_shows(Pane::Mini, "3 / 3"));
        d.pane_click(Pane::Mini, "›");
        assert!(d.pane_shows(Pane::Mini, "a.zip") && d.pane_shows(Pane::Mini, "1 / 3"));
    });
}

#[test]
fn the_progress_window() {
    both(|mut d, t| {
        let id = d.comes("film.mkv");
        d.pane_click(Pane::Ask, t.start);
        let lane = |n: u64, host: Option<&str>| thrust::Lane {
            id: n,
            host: host.map(str::to_string),
            from: n << 28,
            at: (n << 28) + (n + 1) * 20_000_000,
            to: (n + 1) << 28,
            speed: 3_100_000.0,
            stalled: n == 3,
        };
        let mut p = d.item(id).live.as_ref().unwrap().progress.clone();
        p.lanes = (0..7).map(|n| lane(n, (n != 5).then_some("a"))).collect();
        d.say(Msg::Progress(id, p));
        for s in [
            "40%",
            t.pausable,
            t.yes,
            t.this_limit,
            t.stuck,
            t.knocking,
            t.pause,
        ] {
            assert!(d.pane_shows(Pane::Mini, s), "{s}");
        }
        d.pane_picture(Pane::Mini, "mini");
        d.pane_click(Pane::Mini, "1 MB/s");
        assert_eq!(d.item(id).limit, Some(1024));
        d.pane_click(Pane::Mini, t.fewer_details);
        assert!(!d.pane_shows(Pane::Mini, t.this_limit));
        d.pane_picture(Pane::Mini, "mini-short");
        d.pane_click(Pane::Mini, t.pause);
        d.ends(id, Error::Cancelled);
        d.pane_click(Pane::Mini, t.resume);
        d.ends(id, Error::LinkExpired);
        d.pane_picture(Pane::Mini, "mini-problem");
        d.say(Msg::Resume(id));
        d.finishes(id);
        assert!(d.pane_shows(Pane::Mini, t.show_in_folder));
        d.pane_picture(Pane::Mini, "mini-done");
        d.pane_click(Pane::Mini, t.close);
        assert!(d.app.small.mini.id.is_none());
    });
}

#[test]
fn asking_is_a_choice() {
    let mut d = Desk::new(Lang::En);
    // Typed into our own window: only if the person wants that too.
    let id = d.add("a.zip");
    d.moves(id, Phase::Downloading, true);
    assert!(!d.asks());
    d.app.settings.ask = store::AskFirst::Always;
    let id = d.add("b.zip");
    d.moves(id, Phase::Downloading, true);
    assert!(d.asks());
    d.say(Msg::Small(Do::Yes));
    // Never: it simply runs, and the small window shows it.
    d.app.settings.ask = store::AskFirst::Never;
    d.say(Msg::Small(Do::Shut));
    let id = d.comes("c.zip");
    assert!(!d.asks() && d.app.small.watch == Some(id));
    d.say(Msg::Small(Do::Shut));
    d.app.settings.small = false;
    d.comes("d.zip");
    assert!(d.app.small.mini.id.is_none());
    // The site says no: there is nothing to ask, and the browser goes on.
    d.app.settings.ask = store::AskFirst::Outside;
    let (id, mut answer) = d.offered("https://example.com/e.zip");
    d.ends(id.unwrap(), Error::LoginRequired);
    assert!(!d.asks());
    assert_eq!(
        answer.try_recv().unwrap(),
        Answer::refused("login_required")
    );
}

#[test]
fn a_second_copy_and_a_full_disk_are_told() {
    both(|mut d, t| {
        let old = d.dir.path().join("old.zip");
        std::fs::write(&old, "x").unwrap();
        d.app.history.push(list::Past {
            name: "old.zip".into(),
            size: 1,
            link: "https://example.com/film.mkv".into(),
            path: old,
            at: 1,
        });
        let id = d.comes("film.mkv");
        assert!(d.pane_shows(Pane::Ask, t.had_before));
        let mut p = d.item(id).live.as_ref().unwrap().progress.clone();
        p.size = Some(1 << 60);
        d.say(Msg::Progress(id, p));
        assert!(d.pane_shows(Pane::Ask, t.no_room));
        d.pane_picture(Pane::Ask, "ask-warnings");
    });
}

#[test]
fn keys_belong_to_the_window_in_front() {
    let mut d = Desk::new(Lang::En);
    let main = window::Id::unique();
    d.app.window = Some(main);
    let id = d.comes("film.mkv");
    let ask = d.app.small.ask.id.unwrap();
    d.say(Msg::In(main, Box::new(Msg::Enter)));
    assert!(d.asks(), "Enter in the big window is no answer");
    d.say(Msg::In(
        ask,
        Box::new(Msg::Resized(iced::Size::new(9.0, 9.0))),
    ));
    assert!(d.app.width > 9.0);
    d.say(Msg::In(ask, Box::new(Msg::Enter)));
    assert!(!d.asks() && !d.item(id).asking);
    let mini = d.app.small.mini.id.unwrap();
    d.say(Msg::In(mini, Box::new(Msg::AskClose)));
    assert!(d.app.small.mini.id.is_none() && !d.app.closing);
    // Too late: the window is gone already.
    d.say(Msg::In(mini, Box::new(Msg::AskClose)));
    assert!(!d.app.closing);
}

/// Our own top bar: the buttons do what they should, and the rest moves the
/// window. Nothing on the page below is in its way.
#[test]
#[cfg(windows)]
fn the_top_bar() {
    both(|mut d, _| {
        d.fill();
        // The buttons are on the right, like everywhere else on this computer.
        let hit = |d: &Desk, x: f32, y: f32| -> Vec<Msg> {
            let mut s = d.screen();
            s.point_at(iced::Point::new(x, y));
            let _ = s.simulate(iced_test::simulator::click());
            s.into_messages().collect()
        };
        let w = d.app.width;
        let one = |x: f32, y: f32, d: &Desk| format!("{:?}", hit(d, x, y));
        for (template, _) in look::Template::ALL {
            d.app.settings.looks.template = template;
            assert_eq!(one(w - 25.0, 19.0, &d), "[Bar(Main, Close)]");
        }
        d.app.settings.looks.template = look::Template::Strand;
        assert_eq!(one(w - 65.0, 19.0, &d), "[Bar(Main, Max)]");
        assert_eq!(one(w - 105.0, 19.0, &d), "[Bar(Main, Min)]");
        assert_eq!(one(300.0, 19.0, &d), "[Bar(Main, Drag)]");
        assert_eq!(one(2.0, 400.0, &d), "[Bar(Main, Edge(West))]");
        assert_eq!(one(w - 2.0, 2.0, &d), "[Bar(Main, Edge(NorthEast))]");
        // A maximized window has no edges to hold.
        d.say(Msg::Maximized(true));
        assert_eq!(one(w - 2.0, 2.0, &d), "[Bar(Main, Drag)]");
        d.comes("film.mkv");
        d.say(Msg::Bar(bar::Of::Ask, bar::Press::Close));
        assert!(!d.asks());
    });
}

/// A video from a page: its title, its sizes, and what cannot be saved.
#[test]
fn a_streamed_film() {
    both(|mut d, t| {
        let url = "https://cdn.example.com/master.m3u8";
        let says = |d: &mut Desk, o: bridge::Offer| {
            let (reply, answer) = Reply::new();
            d.say(Msg::Bridge(Ask::Add(o), reply));
            answer
        };
        let one = bridge::Offer {
            name: "Old: Film".into(),
            ..offer(url)
        };
        let mut answer = says(&mut d, one.clone());
        let id = d.app.list.items[0].id;
        assert_eq!(d.item(id).title.as_deref(), Some("Old_ Film"));
        let begins = |d: &mut Desk, height: u32| {
            let quality = |height| thrust::film::hls::Quality { height, rate: 9 };
            let p = Progress {
                phase: Phase::Downloading,
                name: "Old_ Film.mp4".into(),
                path: Some(d.dir.path().join("Old_ Film.mp4")),
                size: Some(900 << 20),
                received: 5 << 20,
                can_resume: true,
                stream: true,
                qualities: Arc::new([1080, 720, 360].map(quality).to_vec()),
                quality: height,
                ..Default::default()
            };
            d.say(Msg::Progress(id, p));
        };
        begins(&mut d, 1080);
        assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
        assert!(d.pane_shows(Pane::Ask, "720p") && !d.shows(t.play));
        d.pane_picture(Pane::Ask, "ask-quality");
        // Smaller, please: it begins again, and the question stays.
        d.pane_click(Pane::Ask, "720p");
        assert_eq!(d.item(id).quality, Some(720));
        d.say(Msg::Small(Do::Name("My film".into())));
        d.ends(id, Error::Cancelled);
        assert!(d.item(id).live.is_some() && d.asks());
        assert!(d.pane_shows(Pane::Ask, "720p") && d.item(id).path.is_none());
        // Answered before it has a place again: it moves there afterwards.
        d.pane_click(Pane::Ask, t.start);
        begins(&mut d, 720);
        assert!(d.item(id).live.as_ref().unwrap().stop.is_cancelled());
        let wish = d.item(id).wish.clone().unwrap();
        assert_eq!(wish.file_name().unwrap(), "My film.mp4");
        // The next film has this size from the beginning; the best is the best.
        assert_eq!(d.app.settings.quality, Some(720));
        let id = d.add("other.m3u8");
        assert_eq!(d.item(id).quality, Some(720));
        // Chosen in the browser, before it began: that counts more.
        let url = "https://cdn.example.com/chosen.m3u8";
        let ask = format!(r#"{{"do":"add","url":"{url}","quality":360}}"#);
        let (reply, _answer) = Reply::new();
        d.say(Msg::Bridge(serde_json::from_str(&ask).unwrap(), reply));
        let chosen = d.app.list.with_link(url).unwrap();
        assert_eq!(chosen.quality, Some(360));
        let all = vec![thrust::Size {
            height: 360,
            common: true,
        }];
        let told = serde_json::to_string(&Answer::Sizes { all }).unwrap();
        let line = r#"{"answer":"sizes","all":[{"height":360,"common":true}]}"#;
        assert_eq!(told, line);
        // Protected: the browser hears it, and nothing stays in the list.
        let url = "https://cdn.example.com/drm.m3u8";
        let mut answer = says(&mut d, offer(url));
        let drm = d.app.list.with_link(url).unwrap().id;
        d.ends(drm, Error::Protected);
        assert_eq!(answer.try_recv().unwrap(), Answer::refused("protected"));
        assert!(d.app.list.with_link(url).is_none());
        d.ends(id, Error::Protected);
        d.picture("protected");
        let (title, _) = i18n::problem(
            d.app.settings.lang,
            "protected",
            "This video is protected by its provider",
        );
        assert!(d.shows(&title) && !d.shows(t.retry));
    });
}

/// A film that only its page has. When its addresses are too old, the same
/// button on the same page lets it go on.
#[test]
fn a_film_without_a_link() {
    both(|mut d, t| {
        let page = "https://www.example.com/watch/7#film-174";
        let film = |list: &str| bridge::Offer {
            film: thrust::film::parts::Given {
                manifest: Some(list.into()),
                seconds: 44.5,
                ..Default::default()
            },
            name: "She survived".into(),
            ..offer(page)
        };
        let says = |d: &mut Desk, o: bridge::Offer| {
            let (reply, answer) = Reply::new();
            d.say(Msg::Bridge(Ask::Add(o), reply));
            answer
        };
        drop(says(&mut d, film("<MPD one>")));
        let id = d.app.list.items[0].id;
        d.moves(id, Phase::Downloading, true);
        d.say(Msg::Small(Do::Yes));
        d.ends(id, Error::LinkExpired);
        assert!(d.shows(t.page_again) && d.shows(t.open_in_browser) && !d.shows(t.continue_));
        let mut answer = says(&mut d, film("<MPD two>"));
        assert_eq!(d.app.list.items.len(), 1);
        let i = d.item(id);
        assert!(i.status == Status::Running);
        assert_eq!(
            i.film.as_ref().unwrap().manifest.as_deref(),
            Some("<MPD two>")
        );
        d.moves(id, Phase::Downloading, true);
        assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
        d.finishes(id);
        assert!(d.item(id).film.is_none());
    });
}

/// A film that was kept while it played. Where its pieces lie is Thrust's business,
/// and they go away together with it.
#[test]
fn a_film_kept_while_it_played() {
    both(|mut d, _| {
        let page = "https://www.example.com/watch?v=1#film-3300";
        let film = |id: &str| bridge::Offer {
            film: thrust::film::parts::Given {
                seconds: 3.3,
                kept: Some(thrust::film::kept::Kept {
                    id: id.into(),
                    folder: "C:/Windows".into(),
                    picture: vec!["v".into()],
                    sound: vec!["a".into()],
                }),
                ..Default::default()
            },
            name: "The sea".into(),
            ..offer(page)
        };
        let says = |d: &mut Desk, o: bridge::Offer| {
            let (reply, answer) = Reply::new();
            d.say(Msg::Bridge(Ask::Add(o), reply));
            answer
        };
        let mut answer = says(&mut d, film("../../x"));
        assert_eq!(answer.try_recv().unwrap(), Answer::refused("unclear"));
        assert!(d.app.list.items.is_empty());

        let dir = d.app.home.join("kept").join("one");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("v"), b"x").unwrap();
        // It has no other home any more, so nothing may throw it away.
        assert_eq!(
            says(&mut d, film("one")).try_recv().unwrap(),
            Answer::Accepted
        );
        let i = &d.app.list.items[0];
        let (id, kept) = (i.id, i.film.as_ref().unwrap().kept.as_ref().unwrap());
        assert_eq!(kept.folder, dir);
        d.ends(id, Error::BadStream("a part is missing at 0:02".into()));
        assert!(dir.exists());
        d.app.list.remove(id);
        assert!(!dir.exists() && d.app.list.items.is_empty());
    });
}

// -------------------------------------------------- many at once, and the right button

use crate::ui::many::{Act, Do as To};
use iced_test::simulator::click;

impl Desk {
    fn mark(&mut self, id: u64) {
        self.say(Msg::Many(To::Mark(id)));
    }
    /// A finished download with a real file.
    fn real(&mut self, name: &str) -> u64 {
        let id = self.add(name);
        std::fs::write(self.dir.path().join(name), name).unwrap();
        self.finishes(id);
        id
    }
}

#[test]
fn ticking_many() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.app.height = 1300.0; // all of them can be seen
        let ids = d.fill();
        // The little square is in front of every name, in both directions.
        let mut s = d.screen();
        let name = s.find("notes.pdf").unwrap().bounds();
        let x = match d.app.rtl() {
            true => name.x + name.width + 86.0,
            false => name.x - 86.0,
        };
        s.point_at(iced::Point::new(x, name.center().y + 14.0));
        let _ = s.simulate(click());
        let all: Vec<Msg> = s.into_messages().collect();
        assert_eq!(format!("{all:?}"), format!("[Many(Mark({}))]", ids[3]));
        for m in all {
            d.say(m);
        }
        assert!(d.shows(&i18n::marked(l, 1)) && d.shows(t.move_to) && !d.shows(t.problems));
        // With Shift, everything in between.
        let shown: Vec<u64> = view::shown(&d.app).iter().map(|i| i.id).collect();
        let at = shown.iter().position(|id| *id == ids[3]).unwrap();
        d.say(Msg::Many(To::Keys(iced::keyboard::Modifiers::SHIFT)));
        d.mark(shown[at - 2]);
        assert_eq!(d.app.marked().len(), 3);
        d.say(Msg::Many(To::Keys(Default::default())));
        d.picture("ticked");
        d.say(Msg::Many(To::All));
        assert_eq!(d.app.marked().len(), ids.len());
        // Nothing happens to what a search hides.
        d.say(Msg::Search("notes".into()));
        assert_eq!(d.app.marked(), [ids[3]]);
        d.say(Msg::Search(String::new()));
        // Only the finished one leaves the list, the others are not lost by it.
        d.say(Msg::Many(To::Act(Act::Remove, None)));
        assert_eq!(d.app.list.items.len(), ids.len() - 1);
        d.say(Msg::Many(To::Act(Act::Pause, None)));
        assert!(d.app.list.items.iter().all(|i| i.status == Status::Paused));
        d.say(Msg::Escape);
        assert!(d.app.marked().is_empty() && d.shows(t.problems));
    });
}

#[test]
fn deleting_asks_first() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        let a = d.real("a.zip");
        let b = d.add("b.zip");
        d.moves(b, Phase::Downloading, true);
        // The key of that name does nothing while nothing is ticked.
        d.say(Msg::Many(To::Act(Act::Delete, None)));
        assert!(d.app.many.doomed.is_empty());
        d.mark(a);
        d.mark(b);
        // The menu of a ticked one is about all of them.
        d.say(Msg::More(a));
        assert!(d.shows(t.copy_links) && !d.shows(t.rename));
        d.picture("menu-many");
        d.say(Msg::MenuOver);
        d.click(t.delete);
        assert!(d.shows(&i18n::delete_question(l, 2, "", 1)));
        d.picture("delete");
        d.click(t.keep_it);
        assert!(d.item(a).moving.is_none() && d.app.list.items.len() == 2);
        d.say(Msg::Many(To::Act(Act::Delete, Some(a))));
        assert!(d.shows(&i18n::delete_question(l, 1, "a.zip", 1)));
        d.say(Msg::Escape);
        assert!(d.app.many.doomed.is_empty());
        d.say(Msg::Many(To::Act(Act::Delete, Some(a))));
        d.say(Msg::Many(To::Yes));
        // Nothing else may touch it now. It stays in the list if it stays on the disk.
        assert!(d.item(a).moving.is_some());
        d.say(Msg::Many(To::Binned(vec![(a, false)])));
        assert!(d.item(a).moving.is_none() && d.shows(t.not_deleted));
        d.say(Msg::Many(To::Binned(vec![(a, true)])));
        assert!(d.app.list.get(a).is_none());
    });
}

#[test]
fn the_actions_of_one() {
    both(|mut d, t| {
        let id = d.add("My film.mkv");
        d.say(Msg::Ended(
            id,
            Ok(Finished {
                path: d.dir.path().join("My film.mkv"),
                size: 9 << 20,
                fetched: 9 << 20,
                verified: false,
            }),
        ));
        // The right button on the card is the same as "Actions".
        let mut s = d.screen();
        let at = s.find("My film.mkv").unwrap().bounds().center();
        s.point_at(at);
        let right = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right);
        let _ = s.simulate([Event::Mouse(right)]);
        for m in s.into_messages().collect::<Vec<_>>() {
            d.say(m);
        }
        assert_eq!(d.app.more, Some(id));
        for s in [
            t.open,
            t.rename,
            t.move_to,
            t.copy_to,
            t.again,
            t.delete_file,
        ] {
            assert!(d.shows(s), "{s}");
        }
        assert!(
            !d.shows(t.check),
            "a box for few people is not in everybody's way"
        );
        for (template, name) in Template::ALL {
            d.look(|l| l.template = template);
            for width in [1280.0, 760.0] {
                d.app.width = width;
                // Where the mouse is, and never out of the window.
                let y = d.app.height - 60.0;
                d.app.pointer.set(iced::Point::new(width * 0.6, y));
                d.say(Msg::More(id));
                let place = d.screen().find(t.delete_file).unwrap().bounds();
                assert!(place.y + place.height < d.app.height, "{name} {width}");
                d.picture(&format!("actions-{name}-{width}"));
            }
        }
        d.look(|l| l.template = Template::Strand);
        // Even in a very low window all of it can be reached.
        d.app.height = 300.0;
        let mut s = d.screen();
        let x = if d.app.rtl() { 400.0 } else { 520.0 };
        s.point_at(iced::Point::new(x, 150.0));
        let down = iced::mouse::ScrollDelta::Lines { x: 0.0, y: -30.0 };
        let _ = s.simulate([Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: down,
        })]);
        let _ = s.click(t.delete_file).expect("it scrolls");
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(matches!(all.as_slice(), [Msg::Picked(_)]), "{all:?}");
        d.app.height = 900.0;
        // A click beside it closes it and does nothing else; so does Escape.
        let beside = |d: &Desk| {
            let mut s = d.screen();
            s.point_at(iced::Point::new(60.0, 120.0));
            let _ = s.simulate(click());
            s.into_messages().collect::<Vec<_>>()
        };
        assert_eq!(format!("{:?}", beside(&d)), "[MenuOver]");
        d.say(Msg::Escape);
        assert!(!d.shows(t.delete_file) && d.app.more.is_none());
        d.click(t.more);
        d.click(t.compare);
        assert!(d.shows(t.check) && d.app.more.is_none());
        d.click(t.more);
        d.click(t.rename);
        assert!(d.app.many.renaming.is_some());
        d.picture("rename");
        d.type_in(many::RENAME_BOX.into(), "!");
        // The ending stays, or Windows would not know the file any more.
        d.say(Msg::Many(To::Name("Summer: 2026".into())));
        d.enter(many::RENAME_BOX.into());
        let i = d.item(id);
        assert_eq!(i.wish, Some(d.dir.path().join("Summer_ 2026.mkv")));
    });
}

/// Paste, copy, cut and select all, with the mouse alone.
#[test]
fn the_right_button_in_text_boxes() {
    both(|mut d, t| {
        let right = || {
            [Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right,
            ))]
        };
        let mut s = d.screen();
        let place = s.find(iced::widget::Id::new(PASTE_BOX)).unwrap().bounds();
        s.point_at(place.center());
        let _ = s.simulate(right());
        assert!(s.find(t.paste_text).is_ok() && s.find(t.cut).is_ok());
        s.click(t.paste_text).unwrap();
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(matches!(all.as_slice(), [Msg::PastedInBox(_)]), "{all:?}");

        d.say(Msg::Typed("https://example.com/a".into()));
        let mut s = d.screen();
        s.point_at(place.center());
        let _ = s.simulate(right());
        s.click(t.select_all).unwrap();
        assert!(s.find(t.cut).is_err(), "it closes again");
        s.point_at(place.center());
        let _ = s.simulate(right());
        s.click(t.cut).unwrap();
        let all: Vec<Msg> = s.into_messages().collect();
        assert!(
            matches!(all.as_slice(), [Msg::Typed(s)] if s.is_empty()),
            "{all:?}"
        );

        // A click elsewhere closes it, and nothing happens.
        let mut s = d.screen();
        s.point_at(place.center());
        let _ = s.simulate(right());
        if let Some(to) = std::env::var_os("THRUST_PICTURES") {
            let path = PathBuf::from(to).join(format!("right-{:?}", d.app.settings.lang));
            let _ = s.snapshot(&d.app.theme()).unwrap().matches_image(path);
        }
        s.point_at(iced::Point::new(d.app.width / 2.0, d.app.height - 120.0));
        let _ = s.simulate(click());
        assert!(s.find(t.cut).is_err());
        assert_eq!(s.into_messages().count(), 0);
    });
}

// ------------------------------------------------ with the engine, for real

#[path = "../../engine/tests/common/mod.rs"]
mod common;

type Tasks =
    futures::stream::SelectAll<iced_test::futures::BoxStream<iced_test::runtime::Action<Msg>>>;

/// Runs the program's tasks like iced does, only without windows.
async fn live(d: &mut Desk, all: &mut Tasks, first: Msg, mut until: impl FnMut(&mut App) -> bool) {
    use iced_test::runtime::{Action, task};
    all.extend(task::into_stream(d.app.update(first)));
    let end = tokio::time::Instant::now() + Duration::from_secs(40);
    while !until(&mut d.app) {
        let a = tokio::time::timeout_at(end, all.next()).await;
        if let Action::Output(m) = a.expect("too slow").expect("nothing left to do") {
            all.extend(task::into_stream(d.app.update(m)));
        }
    }
}

/// From the click in the browser to the whole file under another name.
#[tokio::test(flavor = "multi_thread")]
async fn renamed_while_it_downloads() {
    let data = common::noise(10 << 20, 5);
    let mut rules = common::Rules::new(data.clone());
    rules.rate = Some(700_000);
    let server = common::Server::start(rules).await;
    let mut d = Desk::new(Lang::En);
    let mut all = Tasks::new();
    let (reply, mut answer) = Reply::new();
    let add = Msg::Bridge(Ask::Add(offer(&server.url("photos.zip"))), reply);
    live(&mut d, &mut all, add, |a| {
        a.small.question.is_some() && a.list.items[0].received > 3 << 20
    })
    .await;
    assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
    let there = d.dir.path().join("2026");
    d.say(Msg::Small(Do::Name("my-photos".into())));
    d.say(Msg::Small(Do::Dir(Some(there.clone()))));
    let mut again = 0;
    live(&mut d, &mut all, Msg::Small(Do::Yes), |a| {
        let i = &a.list.items[0];
        let from = i.live.as_ref().map_or(0, |l| l.progress.resumed_from);
        again = again.max(from);
        i.finished()
    })
    .await;
    assert!(again >= 1 << 20, "it began again at {again}");
    let path = d.app.list.items[0].path.clone().unwrap();
    assert_eq!(path, there.join("my-photos.zip"));
    assert!(std::fs::read(&path).unwrap() == data);
    let old = std::fs::read_dir(d.dir.path()).unwrap();
    let old = old.filter(|e| {
        let n = e.as_ref().unwrap().file_name();
        n.to_string_lossy().contains("photos")
    });
    assert_eq!(old.count(), 0);
}

/// Many real files: copied, moved, renamed and deleted.
#[tokio::test(flavor = "multi_thread")]
async fn many_files_go_where_they_should() {
    let mut d = Desk::new(Lang::En);
    let mut all = Tasks::new();
    let ids = ["a.zip", "b.zip", "c.zip"].map(|n| d.real(n));
    let there = d.dir.path().join("there");
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("b.zip"), "somebody else's").unwrap();
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let go = |copy, ids: &[u64]| {
        let (ids, dir) = (ids.to_vec(), Some(there.clone()));
        Msg::Many(To::To { copy, ids, dir })
    };
    let copied = i18n::copied_files(Lang::En, 2);
    live(&mut d, &mut all, go(true, &ids[..2]), |a| {
        a.notice.as_ref().is_some_and(|n| n.1 == copied)
    })
    .await;
    // Nothing is ever written over, and the first ones are still there.
    assert_eq!(read(there.join("b.zip")), "somebody else's");
    assert_eq!(read(there.join("b (1).zip")), "b.zip");
    assert_eq!(read(d.dir.path().join("b.zip")), "b.zip");

    live(&mut d, &mut all, go(false, &ids), |a| {
        a.list
            .items
            .iter()
            .all(|i| i.wish.is_none() && i.moving.is_none())
    })
    .await;
    assert_eq!(d.item(ids[2]).path, Some(there.join("c.zip")));
    assert_eq!(read(there.join("b (2).zip")), "b.zip");
    assert!(!d.dir.path().join("a.zip").exists());
    let past = d.app.history.iter().all(|p| p.path.exists());
    assert!(past, "the history knows the new places");

    d.say(Msg::Many(To::Rename(ids[2])));
    d.say(Msg::Many(To::Name("holiday".into())));
    live(&mut d, &mut all, Msg::Many(To::NameIt), |a| {
        a.list.items.iter().any(|i| i.name == "holiday.zip")
    })
    .await;
    assert_eq!(read(there.join("holiday.zip")), "c.zip");

    for id in ids {
        d.mark(id);
    }
    d.say(Msg::Many(To::Act(Act::Delete, None)));
    live(&mut d, &mut all, Msg::Many(To::Yes), |a| {
        a.list.items.is_empty()
    })
    .await;
    let left: Vec<_> = std::fs::read_dir(&there).unwrap().flatten().collect();
    // Those that were there before, and the two copies, which are nobody's download.
    assert_eq!(left.len(), 3, "{left:?}");
    assert_eq!(read(there.join("b.zip")), "somebody else's");
}
