//! Clicks and types in the real view, without a window and without a network.
//! THRUST_PICTURES=<folder> also saves a picture of every state in both languages.

mod browser;
mod downloads;
mod groups;
mod looks;
mod playing;
mod real;
mod searching;
mod small_windows;
mod ticked;
mod torrents;
mod tray;

use super::*;
use crate::list::Item;
use crate::ui::look::{Mode, Template};
use crate::ui::many::Do as To;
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
            include_bytes!("../../../assets/IBMPlexSansArabic-Regular.ttf").as_slice(),
            include_bytes!("../../../assets/IBMPlexSansArabic-Medium.ttf").as_slice(),
            include_bytes!("../../../assets/IBMPlexSansArabic-SemiBold.ttf").as_slice(),
            include_bytes!("../../../assets/icons.ttf").as_slice(),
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

impl Desk {
    fn t(&self) -> &'static i18n::T {
        i18n::t(self.app.settings.lang)
    }
}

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

#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Ask,
    Mini,
    Float,
}

impl Desk {
    fn pane(&self, which: Pane) -> Simulator<'_, Msg> {
        let fonts = [
            include_bytes!("../../../assets/IBMPlexSansArabic-Regular.ttf").as_slice(),
            include_bytes!("../../../assets/IBMPlexSansArabic-Medium.ttf").as_slice(),
            include_bytes!("../../../assets/IBMPlexSansArabic-SemiBold.ttf").as_slice(),
            include_bytes!("../../../assets/icons.ttf").as_slice(),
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
