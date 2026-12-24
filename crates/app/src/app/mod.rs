//! The state of the window. What can happen is in `msg.rs`, and `update.rs` says who
//! takes care of it.

mod beside;
mod browser;
mod downloads;
mod looking;
mod msg;
mod playing;
mod settings;
#[cfg(test)]
mod tests;
mod update;
mod windows;

use crate::i18n::Lang;
use crate::list::{List, Status};
use crate::pages::frame::Page;
use crate::pages::prefs::Pref;
use crate::pages::search::{Order, Search};
use crate::pages::{frame, search};
use crate::player::Player;
use crate::player::{caption, cinema, float, tune};
use crate::store::{OnClose, Settings};
use crate::system::After;
use crate::system::bridge::{Answer, Ask, Reply};
use crate::system::{bridge, keep, tray};
use crate::ui::look::{Field, Hsva, Looks};
use crate::ui::many::{Act, Many};
use crate::ui::small::{Do, Small};
use crate::ui::{bar, look, many, small, style, view};
use crate::{i18n, list, player, store, system};
use futures::{SinkExt, StreamExt};
use iced::widget::scrollable;
use iced::{Event, Subscription, Task, Theme, event, keyboard, window};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use thrust::play::Theatre;
use thrust::search::{Finder, Hit, Kind as HitKind, Own, Shelf};
use thrust::torrent::{self, Setup, Torrents};
use thrust::{Error, Finished, Homes, Job, Limiter, Options, Progress};
use tokio_util::sync::CancellationToken;

pub use downloads::reveal;
pub use msg::Msg;
pub use windows::{any_window, given, view_of};

use settings::setup;
use windows::{main_window, second, to_top};

pub const PASTE_BOX: &str = "paste";
pub const SEARCH_BOX: &str = "search";

const LOGO: &[u8] = include_bytes!("../../assets/logo64.rgba");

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

pub struct App {
    pub list: List,
    pub settings: Settings,
    pub home: PathBuf,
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
    pub last_clip: String,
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
    /// The question whether closing means "stay beside the clock".
    pub ask_tray: bool,
    /// Only the icon beside the clock is there.
    pub hidden: bool,
    /// What that icon says, and since when.
    pub tray: Option<(tray::State, std::time::Instant)>,
    pub closing: bool,
    pub window: Option<window::Id>,
    /// The window as Windows knows it, for the taskbar.
    pub raw_window: Option<u64>,
    pub focused: bool,
    pub maximized: bool,
    /// Somebody looks right now whether the finished files are still there.
    pub looking: bool,
    /// So many were gone when the person did not want to hear of it.
    pub gone_seen: usize,
    /// The dots have come together since the start.
    pub settled: bool,
    pub awake: bool,
    pub bar: system::Bar,
    /// Fingerprints being typed, and files being compared right now.
    pub prints: HashMap<u64, String>,
    pub checking: HashSet<u64>,
    /// Downloads a browser still holds. True: new in our list.
    pub holds: HashMap<u64, (Reply, bool)>,
    pub connected: bool,
    pub after: After,
    /// Seconds until the computer sleeps or shuts down.
    pub countdown: Option<u8>,
    /// Everything here is done, but the browser still keeps a film.
    pub not_yet: bool,
    pub limiter: Arc<Limiter>,
    /// Limits of single downloads that run right now.
    pub own_limits: HashMap<u64, Arc<Limiter>>,
    pub small: Small,
    pub float: float::Float,
    pub many: Many,
    pub torrents: Arc<Torrents>,
    pub finder: Arc<Finder>,
    pub look: Search,
    pub theatre: Option<Arc<Theatre>>,
    pub player: Option<Player>,
    /// Play this download as soon as it has something to show.
    pub watch_soon: Option<u64>,
    /// A link that is typed on the page of the player.
    pub film_link: String,
    /// When a film was dropped on the window.
    pub dropped: Option<std::time::Instant>,
    /// Magnet links anywhere in Windows open here.
    pub magnets: bool,
    pub logo: iced::widget::image::Handle,
    pub theme: Theme,
}

impl App {
    pub fn new() -> (Self, Task<Msg>) {
        let (mut app, boot) = App::open(store::home());
        // Started by a browser for a download: the small windows are enough.
        let quiet = std::env::args().any(|a| a == bridge::QUIET);
        let quiet = quiet && (app.asks_for(true) || app.settings.small);
        app.hidden = quiet && tray::HERE && app.settings.on_close == OnClose::Tray;
        let (id, open) = window::open(window::Settings {
            visible: !app.hidden,
            ..main_window()
        });
        app.window = Some(id);
        let window = match quiet && !app.hidden {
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
        let look = Task::done(Msg::LookForFiles);
        (app, Task::batch([window, boot, open, settled, look]))
    }

    pub fn open(home: PathBuf) -> (Self, Task<Msg>) {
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
            ask_tray: false,
            hidden: false,
            tray: None,
            closing: false,
            window: None,
            raw_window: None,
            focused: true,
            maximized: false,
            looking: false,
            gone_seen: 0,
            settled: false,
            awake: false,
            bar: system::Bar::Off,
            prints: HashMap::new(),
            checking: HashSet::new(),
            holds: HashMap::new(),
            connected: false,
            after: After::Nothing,
            countdown: None,
            not_yet: false,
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

    pub fn theme(&self) -> Theme {
        self.theme.clone()
    }

    pub fn rtl(&self) -> bool {
        self.settings.lang == Lang::Ar
    }

    pub fn say(&mut self, s: impl Into<String>) -> Task<Msg> {
        let n = self.notice.as_ref().map_or(0, |n| n.0) + 1;
        self.notice = Some((n, s.into()));
        Task::future(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Msg::NoticeOver(n)
        })
    }
}
