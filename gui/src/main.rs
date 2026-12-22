//! Thrust's window: what it knows, what can happen, and how it drives the engine.
//! Where things sit is in `frame.rs`, the rules of the list in `list.rs`.

#![windows_subsystem = "windows"]

mod bar;
mod bridge;
mod caption;
mod card;
mod cinema;
#[cfg(windows)]
mod codec;
mod dots;
mod field;
mod float;
mod frame;
#[cfg(windows)]
mod hard;
mod i18n;
#[cfg(windows)]
mod install;
mod keep;
mod list;
mod look;
mod many;
mod picker;
mod plain;
mod player;
mod pop;
mod prefs;
mod search;
mod small;
#[cfg(windows)]
mod soft;
mod store;
mod style;
mod system;
mod tune;
#[cfg(test)]
mod ui_tests;
mod view;

use bridge::{Answer, Ask, Reply};
use frame::Page;
use futures::{SinkExt, StreamExt};
use i18n::Lang;
use iced::widget::scrollable;
use iced::{Event, Subscription, Task, Theme, event, keyboard, window};
use list::{List, Status};
use look::{Field, Hsva, Looks};
use many::{Act, Many};
use player::Player;
use prefs::Pref;
use search::{Order, Search};
use small::{Do, Small};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use store::Settings;
use system::After;
use thrust::play::Theatre;
use thrust::search::{Finder, Hit, Kind as HitKind, Own, Shelf};
use thrust::torrent::{self, Setup, Torrents};
use thrust::{Error, Finished, Homes, Job, Limiter, Options, Progress};
use tokio_util::sync::CancellationToken;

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
    Pasted {
        text: Option<String>,
        in_box: bool,
    },
    ClipSeen(Option<String>),
    TakeOffer,
    DropOffer,
    // The engine
    Progress(u64, Progress),
    Ended(u64, Result<Finished, Error>),
    /// A finished torrent is being given to others.
    Shared(u64, Progress),
    ShareEnded(u64, Result<Finished, Error>),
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
    /// Open the menu of this download where the mouse is.
    More(u64),
    MenuOver,
    /// Something from that menu.
    Picked(Box<Msg>),
    NewLink(u64, String),
    UseNewLink(u64),
    StartNow(u64),
    Print(u64, String),
    CheckPrint(u64),
    Compared(u64, Option<String>),
    /// Tick or untick a file of a torrent. None: all of them.
    File(u64, Option<usize>),
    Share(u64, bool),
    // The list
    Show(Filter),
    Search(String),
    PauseAll,
    ResumeAll,
    ClearFinished,
    // Settings
    Go(Page),
    /// Only this kind of file; again: all of them.
    Kind(char),
    /// The download the side panel is about.
    Choose(u64),
    Pref(Pref),
    Set(Settings),
    /// Show a change while a slider moves; `Save` follows.
    Try(Settings),
    Save,
    EditColor(Option<Field>),
    TypedColor(String),
    PickedColor(Hsva),
    ResetColor(Field),
    CopyText(String),
    CopyLook,
    PasteLook,
    PastedLook(Option<String>),
    ResetLook,
    HistorySearch(String),
    OpenPast(PathBuf),
    Again(String),
    ClearHistory,
    PickTorrent,
    /// Choose a film or song of this computer.
    PickFilm,
    FilmPicked(Option<PathBuf>),
    FilmLink(String),
    PlayLink,
    /// Magnet links and torrent files, from a start, a drop or the dialog.
    OpenThese(Vec<String>),
    TakeMagnets,
    PickFolder,
    FolderPicked(Option<PathBuf>),
    SystemLook(iced::theme::Mode),
    Connect,
    ShowExtension,
    SetAfter(After),
    /// One second of the countdown before sleeping or shutting down.
    Second,
    StopCountdown,
    // The search page
    LookFor(String),
    Look,
    Found(u64, usize, Result<Vec<Hit>, Error>),
    HitKind(Option<HitKind>),
    Order(Order),
    /// Download a result, and play it as soon as possible if somebody wants to watch.
    Take(Box<Hit>, bool),
    /// The same for a film of a PeerTube site: here is its file.
    FilmAt(Box<Hit>, bool, Result<String, Error>),
    OnShelf(Shelf, Result<Vec<Hit>, Error>),
    OpenShelf(Shelf),
    Peek(Box<Hit>),
    LookBack,
    WantPicture(String),
    Picture(String, Option<iced::widget::image::Handle>),
    AddPlace,
    OpenPage(String),
    OwnUrl(String),
    OwnKey(String),
    AddOwn,
    /// What somebody typed, and what it turned out to be.
    OwnChecked(String, Result<Own, Error>),
    /// Many addresses at once, one in each line.
    PasteOwn,
    PastedOwn(Option<String>),
    DropOwn(usize),
    /// Go on without the files that can never be complete.
    LeaveOut(u64),
    // The player
    /// A download, and which file of it. None: the first one worth it.
    Play(u64, Option<usize>),
    /// Another film of the same torrent: +1 or -1.
    Other(i32),
    Beat,
    PlayPause,
    Hold(f64),
    Let,
    Skip(f64),
    Louder(i8),
    Volume(u8),
    FullScreen,
    Stir,
    StopPlaying,
    Subtitle(Option<usize>),
    GotSubtitle(usize, Vec<player::Line>),
    Elsewhere,
    // Browsers and a second start
    Bridge(Ask, Reply),
    /// A browser has waited long enough for an answer.
    HoldOver(u64),
    /// Something on the top bar of a window.
    Bar(bar::Of, bar::Press),
    Maximized(bool),
    Settled,
    // The small windows
    Small(Do),
    /// Tick boxes, and what is done with one or many.
    Many(many::Do),
    /// A download is where it should be. None: it stayed where it was.
    Moved(u64, Option<PathBuf>),
    /// Something that happened in this window.
    In(window::Id, Box<Msg>),
    /// The Enter key, with nothing else to do.
    Enter,
    // The window
    Opened(window::Id),
    Handle(u64),
    Focused,
    Unfocused,
    Dropped(PathBuf),
    Resized(iced::Size),
    Placed(iced::Point),
    Float(float::Do),
    Tune(tune::Do),
    Captions(caption::Do),
    Escape,
    FindKey,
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
    pub system_dark: bool,
    pub width: f32,
    pub height: f32,
    pub paste: String,
    pub search: String,
    pub filter: Filter,
    /// The download whose menu is open, and where.
    pub more: Option<u64>,
    pub menu_at: iced::Point,
    pub pointer: std::cell::Cell<iced::Point>,
    /// What is typed in "paste the new link here", per download.
    pub new_links: HashMap<u64, String>,
    /// Links found in the clipboard, offered but never started by themselves.
    pub offer: Vec<String>,
    last_clip: String,
    pub page: Page,
    pub pref: Pref,
    pub kind: Option<char>,
    pub chosen: Option<u64>,
    /// The colour being changed, and what is typed for it.
    pub editing: Option<(Field, Hsva)>,
    pub typed_color: String,
    pub history: Vec<list::Past>,
    pub history_search: String,
    /// Worked out from the settings whenever they change.
    pub pal: style::Palette,
    /// One short line about what just happened.
    pub notice: Option<(u64, String)>,
    pub ask_close: bool,
    pub closing: bool,
    window: Option<window::Id>,
    /// The window as Windows knows it, for the taskbar.
    raw_window: Option<u64>,
    pub focused: bool,
    pub maximized: bool,
    /// The dots have come together since the start.
    pub settled: bool,
    awake: bool,
    bar: system::Bar,
    /// Fingerprints being typed, and files being compared right now.
    pub prints: HashMap<u64, String>,
    pub checking: HashSet<u64>,
    /// Downloads a browser still holds. True: new in our list.
    holds: HashMap<u64, (Reply, bool)>,
    pub connected: bool,
    pub after: After,
    /// Seconds until the computer sleeps or shuts down.
    pub countdown: Option<u8>,
    limiter: Arc<Limiter>,
    /// Limits of single downloads that run right now.
    own_limits: HashMap<u64, Arc<Limiter>>,
    pub small: Small,
    pub float: float::Float,
    pub many: Many,
    torrents: Arc<Torrents>,
    finder: Arc<Finder>,
    pub look: Search,
    theatre: Option<Arc<Theatre>>,
    pub player: Option<Player>,
    /// Play this download as soon as it has something to show.
    watch_soon: Option<u64>,
    /// A link that is typed on the page of the player.
    pub film_link: String,
    /// When a film was dropped on the window.
    dropped: Option<std::time::Instant>,
    /// Magnet links anywhere in Windows open here.
    pub magnets: bool,
    pub logo: iced::widget::image::Handle,
    theme: Theme,
}

/// Held until the program ends, so that only one window uses the list.
static ONLY_ONE: OnceLock<std::fs::File> = OnceLock::new();

fn main() -> iced::Result {
    let home = store::home();
    if bridge::started_by_browser() {
        let _ = bridge::host(&home, &mut std::io::stdin(), &mut std::io::stdout());
        return Ok(());
    }
    #[cfg(windows)]
    if install::at_start(&home) {
        return Ok(());
    }
    match store::only_one(&home) {
        Ok(Some(f)) => {
            let _ = ONLY_ONE.set(f);
            bridge::refresh(&home);
        }
        Ok(None) => {
            bridge::call_window(&home, given());
            return Ok(());
        }
        Err(_) => {} // no lock, but still better than no window
    }
    // One thread for each processor is the usual number. Four download just as fast (1 GB a
    // second from this computer itself) for a quarter less work.
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        // SAFETY: nothing else runs yet.
        unsafe { std::env::set_var("TOKIO_WORKER_THREADS", n.min(4).to_string()) };
    }
    // Reading the fonts of the computer takes a while. The window waits for them anyway, but
    // meanwhile the graphics card can get ready.
    let _ = std::thread::Builder::new().name("fonts".into()).spawn(|| {
        iced::advanced::graphics::text::font_system();
    });
    card::choose();
    iced::daemon(App::new, App::update, view_of)
        .title(|a: &App, id| small::title(a, id).unwrap_or_else(|| a.title()))
        .theme(|a: &App, _| a.theme())
        .scale_factor(|a: &App, _| a.settings.looks.zoom as f32 / 100.0)
        .subscription(App::subscription)
        .font(include_bytes!("../assets/IBMPlexSansArabic-Regular.ttf").as_slice())
        .font(include_bytes!("../assets/IBMPlexSansArabic-Medium.ttf").as_slice())
        .font(include_bytes!("../assets/IBMPlexSansArabic-SemiBold.ttf").as_slice())
        .font(include_bytes!("../assets/icons.ttf").as_slice())
        .default_font(style::FONT)
        .run()
}

fn to_top() -> Task<Msg> {
    iced::widget::operation::snap_to(view::CARDS, scrollable::RelativeOffset::START)
}
fn main_window() -> window::Settings {
    window::Settings {
        size: iced::Size::new(1000.0, 700.0 + bar::HEIGHT),
        min_size: Some(iced::Size::new(740.0, 480.0 + bar::HEIGHT)),
        ..any_window()
    }
}

/// What all our windows have in common.
fn any_window() -> window::Settings {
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
fn view_of(app: &App, id: window::Id) -> view::El<'_> {
    small::window(app, id)
        .or_else(|| float::window(app, id))
        .unwrap_or_else(|| frame::window(app))
}

/// A browser asks before it offers a film. Not being able to say is no trouble:
/// then it simply offers it.
fn sizes_of(o: bridge::Offer, reply: Reply) -> Task<Msg> {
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

/// Run one download and report everything that happens to it.
fn engine(id: u64, job: Job, opts: Options, stop: CancellationToken) -> Task<Msg> {
    let share = matches!(job, Job::Share(_));
    Task::stream(iced::stream::channel(
        16,
        async move |mut out: futures::channel::mpsc::Sender<Msg>| {
            let handle = thrust::download(job, opts);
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
                        let m = if share { Msg::Shared } else { Msg::Progress };
                        let _ = out.send(m(id, p)).await;
                    }
                }
            };
            let m = if share { Msg::ShareEnded } else { Msg::Ended };
            let _ = out.send(m(id, result)).await;
        },
    ))
}

/// What Windows wants us to open: a magnet link or a torrent file.
fn given() -> Vec<String> {
    let full = |a: String| match std::path::absolute(&a) {
        Ok(p) if p.is_file() => p.to_string_lossy().into_owned(),
        _ => a,
    };
    let all = std::env::args().skip(1);
    all.filter(|a| a != bridge::QUIET).map(full).collect()
}

fn setup(s: &Settings) -> Setup {
    Setup {
        open_port: s.open_port,
        upload: s.upload.map(|kb| kb << 10),
        // For tests by hand: no strangers, only addresses in the link.
        alone: std::env::var_os("THRUST_ALONE").is_some(),
    }
}

fn on_event(e: Event, status: event::Status, id: window::Id) -> Option<Msg> {
    happened(e, status, id).map(|m| Msg::In(id, Box::new(m)))
}

fn happened(e: Event, status: event::Status, id: window::Id) -> Option<Msg> {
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
        let (mut app, boot) = App::open(store::home());
        let (id, open) = window::open(main_window());
        app.window = Some(id);
        // Started by a browser for a download: the small windows are enough.
        let quiet = std::env::args().any(|a| a == bridge::QUIET);
        let quiet = quiet && (app.asks_for(true) || app.settings.small);
        let window = match quiet {
            true => open.discard().chain(window::minimize(id, true)),
            false => open.discard(),
        };
        let open = match given() {
            g if g.is_empty() => Task::none(),
            g => Task::done(Msg::OpenThese(g)),
        };
        let settled = Task::future(async {
            tokio::time::sleep(Duration::from_secs(6)).await;
            Msg::Settled
        });
        (app, Task::batch([window, boot, open, settled]))
    }

    fn open(home: PathBuf) -> (Self, Task<Msg>) {
        let (settings, mut list) = store::load(&home);
        list.wake_up(settings.resume_on_start);
        let kept = list
            .items
            .iter()
            .filter_map(|i| i.film.as_ref()?.kept.as_ref());
        keep::tidy(&home, &kept.map(|k| k.folder.as_path()).collect::<Vec<_>>());
        let mut app = App {
            limiter: Arc::new(Limiter::new(None)),
            own_limits: HashMap::new(),
            small: Small::default(),
            float: Default::default(),
            many: Many::default(),
            torrents: Arc::new(Torrents::new(home.join("torrents"), setup(&settings))),
            magnets: bridge::has_magnets(),
            finder: Arc::new(Finder::new(home.join("search"))),
            look: Search::default(),
            theatre: None,
            player: None,
            watch_soon: None,
            film_link: String::new(),
            dropped: None,
            list,
            settings,
            home,
            system_dark: false,
            width: 1000.0,
            height: 700.0,
            paste: String::new(),
            search: String::new(),
            filter: Filter::All,
            more: None,
            menu_at: iced::Point::ORIGIN,
            pointer: Default::default(),
            new_links: HashMap::new(),
            offer: vec![],
            last_clip: String::new(),
            page: Page::Downloads,
            pref: Pref::Looks,
            kind: None,
            chosen: None,
            editing: None,
            typed_color: String::new(),
            history: vec![],
            history_search: String::new(),
            pal: Looks::default().palette(true),
            notice: None,
            ask_close: false,
            closing: false,
            window: None,
            raw_window: None,
            focused: true,
            maximized: false,
            settled: false,
            awake: false,
            bar: system::Bar::Off,
            prints: HashMap::new(),
            checking: HashSet::new(),
            holds: HashMap::new(),
            connected: false,
            after: After::Nothing,
            countdown: None,
            logo: iced::widget::image::Handle::from_rgba(64, 64, LOGO),
            theme: Theme::Dark,
        };
        app.connected = bridge::connected(&app.home);
        app.history = store::load_history(&app.home);
        let swarms = app.list.items.iter().filter_map(|i| i.torrent.as_ref());
        app.torrents.tidy(&swarms.map(|s| s.hash.clone()).collect());
        app.restyle();
        app.apply_limit();
        let start = app.start_ready();
        let boot = Task::batch([
            iced::system::theme().map(Msg::SystemLook),
            iced::widget::operation::focus(PASTE_BOX),
            start,
        ]);
        (app, boot)
    }

    /// Work the colours out again after a change.
    fn restyle(&mut self) {
        self.pal = self.settings.looks.palette(self.system_dark);
        self.theme = self.pal.theme();
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    pub fn rtl(&self) -> bool {
        self.settings.lang == Lang::Ar
    }

    fn title(&self) -> String {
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

    fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            event::listen_with(on_event),
            iced::system::theme_changes().map(Msg::SystemLook),
            Subscription::run(bridge::serve),
            Subscription::run(ticks),
            match &self.player {
                Some(_) => iced::time::every(Duration::from_millis(250)).map(|_| Msg::Beat),
                None => Subscription::none(),
            },
        ])
    }

    // ------------------------------------------------------------ helpers

    fn apply_limit(&self) {
        self.limiter.set(self.settings.limit.map(|mb| mb << 20));
        self.torrents.set(setup(&self.settings));
    }

    /// May the queue run at this hour?
    pub fn open_hours(&self) -> bool {
        let h = self.settings.hours;
        h.is_none_or(|h| system::open_at(h, system::hour()))
    }

    /// Fill the free places from the queue.
    fn start_ready(&mut self) -> Task<Msg> {
        let mut tasks = vec![];
        let open = self.open_hours();
        while !self.closing
            && let Some((id, job, stop)) = self.list.start_next(self.settings.at_once, open)
        {
            let Some(item) = self.list.get(id) else {
                continue;
            };
            let kb = item.limit.map(|kb| kb << 10);
            let own = Arc::new(Limiter::below(self.limiter.clone(), kb));
            let mut opts = Options {
                dir: item.dir.clone(),
                name: item.title.clone(),
                quality: item.quality,
                given: item.film.clone(),
                allow_html: item.allow_html,
                sha256: item.sha256.clone(),
                session: item.session.clone(),
                folder_for: (self.settings.sort && !item.exact).then_some(list::folder_for as _),
                homes: Homes {
                    kind: (!item.exact).then_some(list::folder_for as _),
                    at: self.settings.homes.clone().into_iter().collect(),
                },
                limiter: Some(own.clone()),
                torrents: Some(self.torrents.clone()),
                ..Default::default()
            };
            self.own_limits.insert(id, own);
            if let Some(n) = self.settings.connections {
                opts.max_connections = n;
                opts.per_server = n;
            }
            tasks.push(engine(id, job, opts, stop));
        }
        while !self.closing
            && let Some((id, job, stop)) = self.list.share_next(self.settings.share)
        {
            let opts = Options {
                limiter: Some(self.limiter.clone()),
                torrents: Some(self.torrents.clone()),
                ..Default::default()
            };
            tasks.push(engine(id, Job::Share(job), opts, stop));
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
        if !self.list.fresh.is_empty() {
            self.history.append(&mut self.list.fresh);
            let _ = store::save_history(&self.home, &mut self.history);
        }
        let list = &self.list;
        let runs = |id: &u64| list.get(*id).is_some_and(|i| i.live.is_some());
        self.own_limits.retain(|id, _| runs(id));
        let mut all = vec![];
        while !self.closing
            && let Some((id, from, to)) = self.list.move_next()
        {
            all.push(Task::future(async move {
                let go = move || thrust::storage::relocate(&from, &to).ok();
                let to = tokio::task::spawn_blocking(go).await;
                Msg::Moved(id, to.ok().flatten())
            }));
        }
        for hash in std::mem::take(&mut self.list.gone) {
            let torrents = self.torrents.clone();
            let forget = async move { torrents.forget(&hash).await };
            all.push(Task::future(forget).discard());
        }
        all.push(self.start_ready());
        all.push(self.save());
        Task::batch(all)
    }

    /// Torrent files become magnet links; links stay what they are.
    fn open_these(&mut self, mut all: Vec<String>) -> Task<Msg> {
        let watch = all.first().is_some_and(|a| a == "--play");
        if watch {
            all.remove(0);
        }
        // One film of this computer: "Open with", or a drop.
        if let [one] = all.as_slice()
            && player::is_media(one)
            && std::path::Path::new(one).is_file()
        {
            return self.play_file(PathBuf::from(one));
        }
        let mut links = vec![];
        for one in &all {
            if !list::only_links(one).is_empty() {
                links.push(one.clone());
            } else {
                match self.read_torrent(std::path::Path::new(one), None) {
                    Some(l) => links.push(l),
                    None => return self.say(i18n::t(self.settings.lang).bad_torrent),
                }
            }
        }
        let done = self.add_from(&links, !watch);
        if let Some(l) = links.first().filter(|_| watch) {
            self.watch_soon = self.list.with_link(l).map(|i| i.id);
        }
        done
    }

    /// Ask for the shelves of the search page that are not there yet.
    fn fill_shelves(&mut self) -> Task<Msg> {
        let new = self.look.missing(&self.settings.search);
        Task::batch(new.into_iter().map(|s| {
            let finder = self.finder.clone();
            Task::future(async move { Msg::OnShelf(s, finder.shelf(s).await) })
        }))
    }

    /// Find out what these addresses are.
    fn look_at(&mut self, all: Vec<Own>) -> Task<Msg> {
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

    /// A small file that really is a torrent. `from`: the link it came from.
    fn read_torrent(&self, p: &std::path::Path, from: Option<&str>) -> Option<String> {
        let small = std::fs::metadata(p).is_ok_and(|m| m.len() <= torrent::LARGEST_FILE);
        let named = thrust::filename::extension(&p.to_string_lossy()) == "torrent";
        let bytes = (small && named).then(|| std::fs::read(p).ok()).flatten()?;
        // A link with a question in it may hold a personal key.
        let from = from.filter(|l| !l.contains('?'));
        self.torrents.adopt(&bytes, from).ok()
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
        self.add_from(links, false)
    }

    /// Let it begin, and ask as soon as there is something to say about it.
    fn ask_about(&mut self, id: u64) {
        self.list.start_now(id);
        if let Some(i) = self.list.get_mut(id) {
            i.asking = true;
        }
    }

    /// `outside`: another program gave us the links.
    fn add_from(&mut self, links: &[String], outside: bool) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        if links.is_empty() {
            return self.say(t.not_a_link);
        }
        let n = links
            .iter()
            .filter(|l| self.list.add(l, &self.settings.dir).is_some())
            .count();
        for i in self.list.items.iter_mut().rev().take(n) {
            i.quality = self.settings.quality;
        }
        self.offer.retain(|o| !links.contains(o));
        let told = match n {
            0 => return self.say(t.already),
            1 => Task::none(),
            n => self.say(i18n::added(self.settings.lang, n)),
        };
        // Many at once are not asked about one by one.
        if let [link] = links
            && self.asks_for(outside)
            && let Some(id) = self.list.with_link(link).map(|i| i.id)
        {
            self.ask_about(id);
        }
        // Show what was just added.
        self.page = Page::Downloads;
        self.kind = None;
        self.filter = Filter::All;
        self.search.clear();
        Task::batch([
            told,
            self.changed(),
            iced::widget::operation::snap_to(view::CARDS, scrollable::RelativeOffset::START),
        ])
    }

    /// A browser offers a download. It starts right away, and the browser hears
    /// "accepted" only when the site really gives us the file.
    fn add_from_browser(&mut self, o: bridge::Offer, reply: Reply) -> Task<Msg> {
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
        let (id, new) = match self.list.with_link(link) {
            Some(i) if matches!(i.status, Status::Running | Status::Queued) => {
                reply.send(Answer::Accepted); // it is already on its way
                let id = i.id;
                self.watch_this(id);
                return Task::none();
            }
            // The browser may have what was missing, a sign-in for example.
            Some(i) => (i.id, false),
            None => match self.list.add(link, &self.settings.dir) {
                Some(id) => (id, true),
                None => return Task::none(),
            },
        };
        let quality = self.settings.quality;
        if let Some(i) = self.list.get_mut(id) {
            i.session = o.session();
            let name = thrust::filename::sanitize(&o.name);
            i.title = name
                .filter(|_| !o.name.trim().is_empty())
                .or(i.title.take());
            i.quality = o.quality.or(i.quality).or(quality);
            if !film.is_empty() {
                i.film = Some(film);
            }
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
    fn add_many(&mut self, all: Vec<bridge::Offer>, reply: Reply) -> Task<Msg> {
        if self.closing {
            reply.send(Answer::refused("closing"));
            return Task::none();
        }
        let mut count = 0;
        for o in all {
            let links = list::only_links(&o.url);
            if let [link] = links.as_slice()
                && let Some(id) = self.list.add(link, &self.settings.dir)
            {
                count += 1;
                if let Some(i) = self.list.get_mut(id) {
                    i.session = o.session();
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
    fn let_go(&mut self, id: u64) {
        let Some((reply, _)) = self.holds.remove(&id) else {
            return;
        };
        reply.send(Answer::Accepted);
        if self.list.get(id).is_some_and(|i| !i.asking) {
            self.watch_this(id);
        }
    }

    /// Give the download back to the browser.
    fn refuse(&mut self, id: u64, code: &str) {
        if let Some((reply, new)) = self.holds.remove(&id) {
            reply.send(Answer::refused(code));
            if new {
                self.list.remove(id);
            }
        }
    }

    /// Compare a finished file with the fingerprint the person gave.
    fn compare(&mut self, id: u64) -> Task<Msg> {
        let Some(path) = self.list.get(id).and_then(|i| i.path.clone()) else {
            return Task::none();
        };
        self.checking.insert(id);
        Task::future(async move {
            let sum = tokio::task::spawn_blocking(move || thrust::storage::sha256_file(&path));
            Msg::Compared(id, sum.await.ok().and_then(|r| r.ok()))
        })
    }

    /// The last download is over: tell the person, and do what they chose.
    fn all_done(&mut self) -> Task<Msg> {
        let mut tasks = vec![];
        if !self.focused
            && let Some(w) = self.window
        {
            // The taskbar button lights up. No sound, no pop-up.
            let calm = Some(window::UserAttention::Informational);
            tasks.push(window::request_user_attention(w, calm));
        }
        if self.after != After::Nothing && self.countdown.is_none() {
            self.countdown = Some(60);
            tasks.push(second());
        }
        Task::batch(tasks)
    }

    /// Keep the computer awake and the taskbar up to date. Windows is only
    /// asked when something changed.
    fn tell_system(&mut self) {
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

    // --------------------------------------------------------- the player

    fn play(&mut self, id: u64, file: Option<usize>) -> Task<Msg> {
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
    fn play_file(&mut self, path: PathBuf) -> Task<Msg> {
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

    fn begin(&mut self, mut p: Player) -> Task<Msg> {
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
    fn play_also(&mut self, n: usize) -> Task<Msg> {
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

    fn stop_playing(&mut self) {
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
    fn remember_place(&mut self) {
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
    fn feed_player(&mut self) {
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

    fn beat(&mut self) -> Task<Msg> {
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

    fn neighbour(&self, step: i32) -> Option<usize> {
        let p = self.player.as_ref()?;
        let (all, here) = player::series(self, p);
        let n = usize::try_from(here? as i32 + step).ok()?;
        all.get(n).copied()
    }

    fn full_screen(&mut self, on: bool) -> Task<Msg> {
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

    // ------------------------------------------------------------- update

    fn update(&mut self, msg: Msg) -> Task<Msg> {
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
        Task::batch([next, self.tend_small(), self.tend_float()])
    }

    fn handle(&mut self, msg: Msg) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        match msg {
            Msg::Typed(s) => self.paste = s,
            Msg::Submit => {
                if self.paste.trim().is_empty() {
                    // The button works with a copied link too.
                    return self.handle(Msg::Paste);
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
                // A path means: the site answered with the real file.
                if p.path.is_some() {
                    self.let_go(id);
                }
                if self.list.progress(id, p) {
                    return self.save();
                }
            }
            Msg::Ended(id, r) => {
                let magnet = matches!(r, Err(Error::IsMagnet(_)));
                match &r {
                    _ if magnet => {}
                    Err(e) if *e != Error::Cancelled && self.holds.contains_key(&id) => {
                        self.list.ended(id, r.clone());
                        self.refuse(id, e.code());
                        return self.changed();
                    }
                    _ => self.let_go(id),
                }
                // A link to a torrent file: go on with what it stands for.
                if let Err(Error::IsMagnet(link)) = &r {
                    self.let_go(id);
                    self.list.becomes_torrent(id, link);
                    return self.changed();
                }
                if let Ok(f) = &r
                    && let Some(i) = self.list.get(id).filter(|i| i.torrent.is_none())
                    && let from = i.session.headers.is_empty().then_some(i.link.as_str())
                    && let Some(link) = self.read_torrent(&f.path, from)
                {
                    let _ = std::fs::remove_file(&f.path); // we have our own copy
                    self.list.becomes_torrent(id, &link);
                    return self.changed();
                }
                self.list.ended(id, r);
                if self.closing {
                    self.history.append(&mut self.list.fresh);
                    let _ = store::save_history(&self.home, &mut self.history);
                    if self.list.running() == 0 {
                        return Task::done(Msg::Quit);
                    }
                    return Task::none();
                }
                if self.list.get(id).is_none_or(|i| i.finished()) && self.more == Some(id) {
                    self.more = None;
                }
                let mut next = vec![self.changed()];
                let i = self.list.get(id);
                if i.is_some_and(|i| i.finished() && !i.verified && i.sha256.is_some()) {
                    next.push(self.compare(id));
                }
                // One that still asks is not the end of the day.
                let over = |i: &list::Item| i.finished() && !i.asking;
                let over = self.list.get(id).is_some_and(over);
                if over && self.list.running() + self.list.waiting() == 0 {
                    next.push(self.all_done());
                }
                return Task::batch(next);
            }

            Msg::Small(what) => return self.small(what),
            Msg::Many(what) => return self.many(what),
            Msg::Bar(of, press) => return self.pressed(of, press),
            Msg::Maximized(on) => self.maximized = on,
            Msg::Settled => {
                self.settled = true;
                system::tidy_memory();
            }
            Msg::Moved(id, to) => {
                let told = match &to {
                    Some(_) => Task::none(),
                    None => self.say(t.not_moved),
                };
                let old = self.list.get(id).and_then(|i| i.path.clone());
                self.list.moved(id, to);
                if let (Some(old), Some(i)) = (old, self.list.get(id))
                    && let Some(p) = self.history.iter_mut().rev().find(|p| p.path == old)
                    && let Some(new) = &i.path
                {
                    (p.path, p.name) = (new.clone(), i.name.clone());
                    let _ = store::save_history(&self.home, &mut self.history);
                }
                return Task::batch([told, self.changed()]);
            }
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
            Msg::ShareEnded(id, r) => {
                let told = match self.list.share_ended(id, &r) {
                    true => Task::none(),
                    false => self.say(t.share_stopped),
                };
                return match self.closing {
                    true => told,
                    false => Task::batch([told, self.changed()]),
                };
            }
            Msg::Share(id, on) => {
                if let Some(s) = self.list.get_mut(id).and_then(|i| i.torrent.as_mut()) {
                    s.share = Some(on);
                }
                return self.changed();
            }
            Msg::File(id, file) => {
                if !self.list.tick(id, file) {
                    let done = self.list.get(id).is_some_and(|i| i.finished());
                    return self.say(if done { t.file_is_here } else { t.one_file });
                }
                if let Some(s) = self.list.get(id).and_then(|i| i.torrent.as_ref()) {
                    self.torrents.choose(&s.hash, &s.chosen());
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
                if self.open_hours() {
                    self.list.resume(id);
                } else {
                    self.list.start_now(id); // asked for by hand
                }
                return self.changed();
            }
            Msg::StartNow(id) => {
                self.list.start_now(id);
                return self.changed();
            }
            Msg::Print(id, s) => {
                self.prints.insert(id, s);
            }
            Msg::CheckPrint(id) => {
                let typed = self.prints.get(&id).map_or("", |s| s);
                let Some(print) = list::fingerprint_in(typed) else {
                    return self.say(t.not_a_print);
                };
                let Some(i) = self.list.get_mut(id) else {
                    return Task::none();
                };
                i.sha256 = Some(print);
                let finished = i.finished();
                self.prints.remove(&id);
                let next = if finished {
                    self.compare(id)
                } else {
                    self.say(t.print_kept)
                };
                return Task::batch([next, self.save()]);
            }
            Msg::Compared(id, sum) => {
                self.checking.remove(&id);
                let Some(sum) = sum else {
                    return self.say(t.file_missing);
                };
                let want = self.list.get(id).and_then(|i| i.sha256.clone());
                self.list.checked(id, want.as_deref() == Some(sum.as_str()));
                return self.save();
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

            Msg::Go(p) => {
                self.page = p;
                self.editing = None;
                if p == Page::Search {
                    let focus = iced::widget::operation::focus(SEARCH_BOX);
                    return Task::batch([focus, self.fill_shelves()]);
                }
            }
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
            Msg::TypedColor(s) => {
                if let Some((f, _)) = self.editing
                    && let Some(c) = look::parse(&s)
                {
                    self.editing = Some((f, c.into()));
                    self.settings.looks.set_own(f, Some(c));
                    self.restyle();
                }
                self.typed_color = s;
            }
            Msg::PickedColor(c) => {
                if let Some((f, _)) = self.editing {
                    self.editing = Some((f, c));
                    self.typed_color = look::hex(c.into());
                    self.settings.looks.set_own(f, Some(c.into()));
                    self.restyle();
                }
            }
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
            Msg::PastedLook(text) => {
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
                return self.save();
            }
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
            Msg::Look => {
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
                    Task::future(
                        async move { Msg::Found(round, n, finder.ask(&place, &text).await) },
                    )
                };
                return Task::batch(places.into_iter().map(ask));
            }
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
            Msg::FilmAt(hit, watch, Ok(link)) => {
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
                return Task::batch([self.say(t.taken), self.changed()]);
            }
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
            Msg::WantPicture(url) => {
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
                return Task::future(async move {
                    // A few at a time: they all come from the same place.
                    static FEW: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
                    let _one = FEW.acquire().await;
                    let bytes = finder.picture(&url).await.unwrap_or_default();
                    let small = tokio::task::spawn_blocking(move || search::small_picture(&bytes));
                    Msg::Picture(url, small.await.ok().flatten())
                });
            }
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
            Msg::Take(hit, watch) => {
                let Some(id) = self.list.add(&hit.link, &self.settings.dir) else {
                    return self.say(t.already);
                };
                self.watch_soon = watch.then_some(id).or(self.watch_soon);
                // Its files can be chosen right away on the first page.
                self.many.files = Some(id);
                return Task::batch([self.say(t.taken), self.changed()]);
            }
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
            Msg::PastedOwn(text) => {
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
                return self.look_at(all);
            }
            Msg::OwnChecked(typed, r) => {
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
                return Task::batch([self.say(t.own_added), self.save()]);
            }
            Msg::DropOwn(i) => {
                if i < self.settings.search.own.len() {
                    self.settings.search.own.remove(i);
                }
                return self.save();
            }
            Msg::LeaveOut(id) => {
                if !self.list.leave_out(id) {
                    return self.say(t.one_file);
                }
                if let Some(s) = self.list.get(id).and_then(|i| i.torrent.as_ref()) {
                    self.torrents.choose(&s.hash, &s.chosen());
                }
                return self.save();
            }

            Msg::Play(id, file) => return self.play(id, file),
            Msg::PickFilm => {
                return Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .add_filter(t.films_and_songs, &player::MEDIA)
                        .add_filter(t.any_file, &["*"])
                        .pick_file()
                        .await;
                    Msg::FilmPicked(picked.map(|f| f.path().to_path_buf()))
                });
            }
            Msg::FilmPicked(None) => {}
            Msg::FilmPicked(Some(p)) => return self.play_file(p),
            Msg::FilmLink(s) => self.film_link = s,
            Msg::PlayLink => {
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
                return self.open_these(vec!["--play".into(), link]);
            }
            Msg::Other(step) => {
                if let Some(n) = self.neighbour(step) {
                    return self.play_also(n);
                }
            }
            Msg::Beat => {
                let next = self.beat();
                return Task::batch([next, self.fit_float()]);
            }
            Msg::PlayPause => {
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
            }
            Msg::Hold(v) => {
                if let Some(p) = &mut self.player {
                    p.held = Some(v);
                }
            }
            Msg::Let => {
                if let Some(p) = &mut self.player
                    && let (Some(v), Some(s)) = (p.held.take(), &p.screen)
                {
                    s.seek(v);
                    p.now.at = v;
                }
            }
            Msg::Skip(by) => {
                if self.watching()
                    && let Some(p) = &mut self.player
                    && let Some(s) = &p.screen
                {
                    let to = (p.now.at + by).clamp(0.0, p.now.length.max(0.0));
                    s.seek(to);
                    p.now.at = to;
                    p.stirred = std::time::Instant::now();
                }
            }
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
            Msg::FullScreen => {
                if self.page == Page::Player
                    && let Some(p) = self.player.as_ref().filter(|p| !p.out)
                {
                    let on = !p.full;
                    return self.full_screen(on);
                }
            }
            Msg::Stir => {
                if let Some(p) = &mut self.player {
                    p.stirred = std::time::Instant::now();
                }
            }
            Msg::StopPlaying => {
                let full = self.player.as_ref().is_some_and(|p| p.full);
                let back = if full {
                    self.full_screen(false)
                } else {
                    Task::none()
                };
                self.stop_playing();
                return Task::batch([back, self.save()]);
            }
            Msg::Subtitle(track) => {
                let Some(p) = &mut self.player else {
                    return Task::none();
                };
                (p.track, p.captions.on) = (track, None);
                p.lines.clear();
                let Some((n, name, size)) =
                    track.and_then(|n| p.tracks.iter().find(|t| t.0 == n).cloned())
                else {
                    return Task::none();
                };
                let (id, key) = (p.item, format!("{}-{n}", p.item));
                let (Some(th), Some(i)) = (self.theatre.clone(), self.list.get(id)) else {
                    return Task::none();
                };
                th.open(&key, &name, size, player::source(self, i, n));
                return Task::future(async move {
                    let bytes = th.whole(&key, 8 << 20).await.unwrap_or_default();
                    let lines = tokio::task::spawn_blocking(move || player::read_subtitles(&bytes));
                    Msg::GotSubtitle(n, lines.await.unwrap_or_default())
                });
            }
            Msg::GotSubtitle(n, lines) => {
                if let Some(p) = self.player.as_mut().filter(|p| p.track == Some(n)) {
                    p.lines = lines;
                }
            }
            Msg::Elsewhere => {
                let Some(p) = &self.player else {
                    return Task::none();
                };
                if let Some(s) = &p.screen {
                    s.play(false);
                }
                if !cinema::elsewhere(&p.url) {
                    return self.say(t.no_player);
                }
            }

            Msg::PickTorrent => {
                return Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .add_filter("Torrent", &["torrent"])
                        .pick_files()
                        .await;
                    let name = |f: rfd::FileHandle| f.path().to_string_lossy().into_owned();
                    Msg::OpenThese(picked.into_iter().flatten().map(name).collect())
                });
            }
            Msg::OpenThese(all) if all.is_empty() => {}
            Msg::OpenThese(all) => return self.open_these(all),
            Msg::TakeMagnets => {
                self.magnets = bridge::take_magnets().is_ok();
                return self.say(if self.magnets {
                    t.magnets_ours
                } else {
                    t.not_saved
                });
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
            Msg::Second => {
                let busy = self.list.running() + self.list.waiting() > 0;
                match self.countdown {
                    None => {}
                    Some(_) if busy || self.closing => self.countdown = None,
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
            }
            Msg::StopCountdown => {
                self.countdown = None;
                self.after = After::Nothing;
            }

            Msg::Bridge(ask, reply) => match ask {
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
            },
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
            Msg::Dropped(p) => {
                if caption::is_one(&p) && self.page == Page::Player && self.player.is_some() {
                    return self.captions(caption::Do::Files(vec![p]));
                }
                let name = p.to_string_lossy().into_owned();
                if thrust::filename::extension(&name) == "torrent" || player::is_media(&name) {
                    // Several at once come one by one; the first of them plays.
                    let just = self
                        .dropped
                        .is_some_and(|d| d.elapsed() < Duration::from_secs(1));
                    if just && player::is_media(&name) {
                        return Task::none();
                    }
                    self.dropped = player::is_media(&name).then(std::time::Instant::now);
                    return self.open_these(vec![name]);
                }
                // A text file with links, or a Windows "internet shortcut".
                let small = std::fs::metadata(&p).is_ok_and(|m| m.len() <= 1 << 20);
                let text = small.then(|| std::fs::read(&p).ok()).flatten();
                let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
                return self.add(&list::links_in(&text.replace("URL=", " ")));
            }
            Msg::Focused => {
                self.focused = true;
                if self.settings.watch_clipboard {
                    return iced::clipboard::read().map(Msg::ClipSeen);
                }
            }
            Msg::Resized(s) => {
                (self.width, self.height) = (s.width, s.height);
                if let Some(w) = self.window {
                    return window::is_maximized(w).map(Msg::Maximized);
                }
            }
            Msg::Escape => {
                if self.page == Page::Player {
                    if self.player.as_ref().is_some_and(|p| p.full) {
                        return self.full_screen(false);
                    }
                    self.page = Page::Downloads;
                } else if self.editing.is_some() {
                    self.editing = None;
                } else if self.ask_close {
                    self.ask_close = false;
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
            }
            Msg::FindKey => return iced::widget::operation::focus(SEARCH_BOX),
            Msg::Tick => {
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

fn second() -> Task<Msg> {
    Task::future(async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        Msg::Second
    })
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
