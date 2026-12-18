//! Wasl's window: what it knows, what can happen, and how it drives the engine.
//! How it looks is in `view.rs`, the rules of the list in `list.rs`.

#![windows_subsystem = "windows"]

mod i18n;
mod list;
mod store;
mod style;
#[cfg(test)]
mod ui_tests;
mod view;

use futures::{SinkExt, StreamExt};
use i18n::Lang;
use iced::widget::scrollable;
use iced::{Event, Subscription, Task, Theme, event, keyboard, window};
use list::{List, Status};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use store::{Look, Settings};
use tokio_util::sync::CancellationToken;
use wasl::{Error, Finished, Job, Limiter, Options, Progress};

const LOGO: &[u8] = include_bytes!("../assets/logo64.rgba");
pub const PASTE_BOX: &str = "paste";
pub const SEARCH_BOX: &str = "search";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    All,
    Downloading,
    Finished,
    Problems,
}

impl Filter {
    pub fn fits(self, s: &Status) -> bool {
        match self {
            Filter::All => true,
            Filter::Downloading => {
                matches!(s, Status::Queued | Status::Running | Status::Paused)
            }
            Filter::Finished => *s == Status::Finished,
            Filter::Problems => matches!(s, Status::Problem { .. }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    // The paste box and the clipboard
    Typed(String),
    Submit,
    PastedInBox(String),
    Paste,
    Pasted { text: Option<String>, in_box: bool },
    ClipSeen(Option<String>),
    TakeOffer,
    DropOffer,
    // The engine
    Progress(u64, Progress),
    Ended(u64, Result<Finished, Error>),
    // One download
    Pause(u64),
    Resume(u64),
    Restart(u64),
    SavePage(u64),
    Remove(u64),
    Open(u64),
    Reveal(u64),
    CopyLink(u64),
    Browse(u64),
    More(u64),
    NewLink(u64, String),
    UseNewLink(u64),
    // The list
    Show(Filter),
    Search(String),
    PauseAll,
    ResumeAll,
    ClearFinished,
    // Settings
    ToggleSettings,
    SwitchLang,
    SwitchLook,
    Set(Settings),
    PickFolder,
    FolderPicked(Option<PathBuf>),
    SystemLook(iced::theme::Mode),
    // The window
    Opened(window::Id),
    Focused,
    Resized(f32),
    Escape,
    FindKey,
    Called,
    Tick,
    NoticeOver(u64),
    AskClose,
    CloseAnyway,
    KeepOpen,
    Quit,
}

pub struct App {
    pub list: List,
    pub settings: Settings,
    home: PathBuf,
    system_dark: bool,
    pub width: f32,
    pub paste: String,
    pub search: String,
    pub filter: Filter,
    /// The card whose second row of buttons is open.
    pub more: Option<u64>,
    /// What is typed in "paste the new link here", per download.
    pub new_links: HashMap<u64, String>,
    /// Links found in the clipboard, offered but never started by themselves.
    pub offer: Vec<String>,
    last_clip: String,
    pub settings_open: bool,
    /// One short line about what just happened.
    pub notice: Option<(u64, String)>,
    pub ask_close: bool,
    pub closing: bool,
    window: Option<window::Id>,
    limiter: Arc<Limiter>,
    pub logo: iced::widget::image::Handle,
    light: Theme,
    dark: Theme,
}

/// Held until the program ends, so that only one window uses the list.
static ONLY_ONE: OnceLock<std::fs::File> = OnceLock::new();

fn main() -> iced::Result {
    match store::only_one(&store::home()) {
        Ok(Some(f)) => {
            let _ = ONLY_ONE.set(f);
        }
        Ok(None) => return Ok(()), // the open window comes forward instead
        Err(_) => {}               // no lock, but still better than no window
    }
    iced::application(App::new, App::update, view::window)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .font(include_bytes!("../assets/IBMPlexSansArabic-Regular.ttf").as_slice())
        .font(include_bytes!("../assets/IBMPlexSansArabic-Medium.ttf").as_slice())
        .font(include_bytes!("../assets/IBMPlexSansArabic-SemiBold.ttf").as_slice())
        .font(include_bytes!("../assets/icons.ttf").as_slice())
        .default_font(style::FONT)
        .window(window::Settings {
            size: iced::Size::new(1000.0, 700.0),
            min_size: Some(iced::Size::new(740.0, 480.0)),
            icon: window::icon::from_rgba(LOGO.to_vec(), 64, 64).ok(),
            exit_on_close_request: false,
            ..Default::default()
        })
        .run()
}

/// Run one download and report everything that happens to it.
fn engine(id: u64, job: Job, opts: Options, stop: CancellationToken) -> Task<Msg> {
    Task::stream(iced::stream::channel(
        16,
        async move |mut out: futures::channel::mpsc::Sender<Msg>| {
            let handle = wasl::download(job, opts);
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
                        let _ = out.send(Msg::Progress(id, p)).await;
                    }
                }
            };
            let _ = out.send(Msg::Ended(id, result)).await;
        },
    ))
}

fn on_event(e: Event, status: event::Status, id: window::Id) -> Option<Msg> {
    match e {
        Event::Window(window::Event::Opened { .. }) => Some(Msg::Opened(id)),
        Event::Window(window::Event::Focused) => Some(Msg::Focused),
        Event::Window(window::Event::Resized(s)) => Some(Msg::Resized(s.width)),
        Event::Window(window::Event::CloseRequested) => Some(Msg::AskClose),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        }) => {
            if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                return Some(Msg::Escape);
            }
            if !modifiers.command() || modifiers.alt() {
                return None;
            }
            // By place on the keyboard, so it works in the Arabic layout too.
            match key.to_latin(physical_key)?.to_ascii_lowercase() {
                'v' if status == event::Status::Ignored => Some(Msg::Paste),
                'f' => Some(Msg::FindKey),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Emits when a second start asks for this window.
fn calls() -> impl futures::Stream<Item = Msg> {
    futures::stream::unfold(store::home(), |home| async move {
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            if store::was_called(&home) {
                return Some((Msg::Called, home));
            }
        }
    })
}

fn ticks() -> impl futures::Stream<Item = Msg> {
    let every = tokio::time::interval(Duration::from_secs(20));
    futures::stream::unfold(every, |mut every| async move {
        every.tick().await;
        Some((Msg::Tick, every))
    })
    .skip(1)
}

impl App {
    fn new() -> (Self, Task<Msg>) {
        App::open(store::home())
    }

    fn open(home: PathBuf) -> (Self, Task<Msg>) {
        let (settings, mut list) = store::load(&home);
        list.wake_up(settings.resume_on_start);
        let mut app = App {
            limiter: Arc::new(Limiter::new(None)),
            list,
            settings,
            home,
            system_dark: false,
            width: 1000.0,
            paste: String::new(),
            search: String::new(),
            filter: Filter::All,
            more: None,
            new_links: HashMap::new(),
            offer: vec![],
            last_clip: String::new(),
            settings_open: false,
            notice: None,
            ask_close: false,
            closing: false,
            window: None,
            logo: iced::widget::image::Handle::from_rgba(64, 64, LOGO),
            light: style::LIGHT.theme(),
            dark: style::DARK.theme(),
        };
        app.apply_limit();
        let start = app.start_ready();
        let boot = Task::batch([
            iced::system::theme().map(Msg::SystemLook),
            iced::widget::operation::focus(PASTE_BOX),
            start,
        ]);
        (app, boot)
    }

    pub fn palette(&self) -> style::Palette {
        let dark = match self.settings.look {
            Look::System => self.system_dark,
            Look::Light => false,
            Look::Dark => true,
        };
        if dark { style::DARK } else { style::LIGHT }
    }

    fn theme(&self) -> Theme {
        if self.palette().dark {
            self.dark.clone()
        } else {
            self.light.clone()
        }
    }

    pub fn rtl(&self) -> bool {
        self.settings.lang == Lang::Ar
    }

    fn title(&self) -> String {
        let name = match self.settings.lang {
            Lang::En => "Wasl",
            Lang::Ar => "وصل",
        };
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

    fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            event::listen_with(on_event),
            iced::system::theme_changes().map(Msg::SystemLook),
            Subscription::run(calls),
            Subscription::run(ticks),
        ])
    }

    // ------------------------------------------------------------ helpers

    fn apply_limit(&self) {
        self.limiter.set(self.settings.limit.map(|mb| mb << 20));
    }

    /// Fill the free places from the queue.
    fn start_ready(&mut self) -> Task<Msg> {
        let mut tasks = vec![];
        while !self.closing
            && let Some((id, job, stop)) = self.list.start_next(self.settings.at_once)
        {
            let Some(item) = self.list.get(id) else {
                continue;
            };
            let mut opts = Options {
                dir: item.dir.clone(),
                allow_html: item.allow_html,
                limiter: Some(self.limiter.clone()),
                ..Default::default()
            };
            if let Some(n) = self.settings.connections {
                opts.max_connections = n;
                opts.per_server = n;
            }
            tasks.push(engine(id, job, opts, stop));
        }
        Task::batch(tasks)
    }

    fn save(&mut self) -> Task<Msg> {
        match store::save(&self.home, &self.settings, &self.list) {
            Ok(()) => Task::none(),
            Err(_) => self.say(i18n::t(self.settings.lang).not_saved),
        }
    }

    /// After anything that changed the list.
    fn changed(&mut self) -> Task<Msg> {
        let start = self.start_ready();
        Task::batch([start, self.save()])
    }

    fn say(&mut self, s: impl Into<String>) -> Task<Msg> {
        let n = self.notice.as_ref().map_or(0, |n| n.0) + 1;
        self.notice = Some((n, s.into()));
        Task::future(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Msg::NoticeOver(n)
        })
    }

    fn add(&mut self, links: &[String]) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if links.is_empty() {
            return self.say(t.not_a_link);
        }
        let n = links
            .iter()
            .filter(|l| self.list.add(l, &self.settings.dir))
            .count();
        self.offer.retain(|o| !links.contains(o));
        let told = match n {
            0 => return self.say(t.already),
            1 => Task::none(),
            n => self.say(i18n::added(self.settings.lang, n)),
        };
        // Show what was just added.
        self.filter = Filter::All;
        self.search.clear();
        Task::batch([
            told,
            self.changed(),
            iced::widget::operation::snap_to(view::CARDS, scrollable::RelativeOffset::START),
        ])
    }

    /// Open a finished file, or say that it is gone.
    fn with_file(&mut self, id: u64, f: impl Fn(&std::path::Path) -> bool) -> Task<Msg> {
        let path = self.list.get(id).and_then(|i| i.path.clone());
        if path.is_some_and(|p| p.exists() && f(&p)) {
            return Task::none();
        }
        self.say(i18n::t(self.settings.lang).file_missing)
    }

    /// Stop everything safely, then leave.
    fn close(&mut self) -> Task<Msg> {
        self.closing = true;
        self.ask_close = false;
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

    // ------------------------------------------------------------- update

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        match msg {
            Msg::Typed(s) => self.paste = s,
            Msg::Submit => {
                if self.paste.trim().is_empty() {
                    // The button works with a copied link too.
                    return self.update(Msg::Paste);
                }
                let links = list::typed_links(&self.paste);
                if !links.is_empty() {
                    self.paste.clear();
                }
                return self.add(&links);
            }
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
            Msg::Pasted { text, in_box } => {
                let text = text.unwrap_or_default();
                let links = list::links_in(&text);
                if in_box {
                    if links.is_empty() {
                        return Task::none(); // keep it in the box to be edited
                    }
                    self.paste.clear();
                }
                self.last_clip = text;
                return self.add(&links);
            }
            Msg::ClipSeen(text) => {
                let text = text.unwrap_or_default();
                if text != self.last_clip {
                    self.offer = list::only_links(&text);
                    self.offer.retain(|l| !self.list.has(l));
                    self.last_clip = text;
                }
            }
            Msg::TakeOffer => {
                let links = std::mem::take(&mut self.offer);
                return self.add(&links);
            }
            Msg::DropOffer => self.offer.clear(),

            Msg::Progress(id, p) => {
                if self.list.progress(id, p) {
                    return self.save();
                }
            }
            Msg::Ended(id, r) => {
                self.list.ended(id, r);
                if self.closing {
                    if self.list.running() == 0 {
                        return Task::done(Msg::Quit);
                    }
                    return Task::none();
                }
                if self.list.get(id).is_none_or(|i| i.finished()) && self.more == Some(id) {
                    self.more = None;
                }
                return self.changed();
            }

            Msg::Pause(id) => {
                if !self.list.pause(id) {
                    return self.say(t.no_resume);
                }
                return self.changed();
            }
            Msg::Resume(id) => {
                self.list.resume(id);
                return self.changed();
            }
            Msg::Restart(id) => {
                self.more = None;
                self.list.restart(id, false);
                return self.changed();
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
            Msg::Reveal(id) => return self.with_file(id, reveal),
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
                self.more = if self.more == Some(id) {
                    None
                } else {
                    Some(id)
                }
            }
            Msg::NewLink(id, s) => {
                self.new_links.insert(id, s);
            }
            Msg::UseNewLink(id) => {
                let links = list::typed_links(self.new_links.get(&id).map_or("", |s| s));
                let Some(link) = links.first() else {
                    return self.say(t.not_a_link);
                };
                self.new_links.remove(&id);
                self.offer.retain(|o| o != link);
                self.list.resume_with(id, link);
                return self.changed();
            }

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

            Msg::ToggleSettings => self.settings_open = !self.settings_open,
            Msg::SwitchLang => {
                self.settings.lang = match self.settings.lang {
                    Lang::En => Lang::Ar,
                    Lang::Ar => Lang::En,
                };
                return self.save();
            }
            Msg::SwitchLook => {
                self.settings.look = if self.palette().dark {
                    Look::Light
                } else {
                    Look::Dark
                };
                return self.save();
            }
            Msg::Set(s) => {
                self.settings = s;
                self.apply_limit();
                return self.changed();
            }
            Msg::PickFolder => {
                let from = self.settings.dir.clone();
                return Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_directory(from)
                        .pick_folder()
                        .await;
                    Msg::FolderPicked(picked.map(|f| f.path().to_path_buf()))
                });
            }
            Msg::FolderPicked(Some(dir)) => {
                self.settings.dir = dir;
                return self.save();
            }
            Msg::FolderPicked(None) => {}
            Msg::SystemLook(m) => self.system_dark = m == iced::theme::Mode::Dark,

            Msg::Opened(id) => self.window = Some(id),
            Msg::Focused => {
                if self.settings.watch_clipboard {
                    return iced::clipboard::read().map(Msg::ClipSeen);
                }
            }
            Msg::Resized(w) => self.width = w,
            Msg::Escape => {
                if self.settings_open {
                    self.settings_open = false;
                } else if self.ask_close {
                    self.ask_close = false;
                } else if self.more.is_some() {
                    self.more = None;
                } else {
                    self.offer.clear();
                }
            }
            Msg::FindKey => return iced::widget::operation::focus(SEARCH_BOX),
            Msg::Called => {
                if let Some(w) = self.window {
                    return Task::batch([window::minimize(w, false), window::gain_focus(w)]);
                }
            }
            Msg::Tick => {
                // Numbers for the next start; the journals know the pieces.
                if self.list.running() > 0 {
                    return self.save();
                }
            }
            Msg::NoticeOver(n) => {
                if self.notice.as_ref().is_some_and(|x| x.0 == n) {
                    self.notice = None;
                }
            }

            Msg::AskClose => {
                if self.closing {
                    return Task::none();
                }
                if !self.ask_close && self.list.items.iter().any(|i| i.loses_everything()) {
                    self.ask_close = true;
                    return Task::none();
                }
                return self.close();
            }
            Msg::CloseAnyway => return self.close(),
            Msg::KeepOpen => self.ask_close = false,
            Msg::Quit => {
                let _ = store::save(&self.home, &self.settings, &self.list);
                return iced::exit();
            }
        }
        Task::none()
    }
}

/// Show a file in its folder, selected.
fn reveal(p: &std::path::Path) -> bool {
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
