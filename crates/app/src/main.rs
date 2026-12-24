//! Thrust's window. What it knows and does is in `app`, what it shows in `pages`.

#![windows_subsystem = "windows"]

mod app;
mod group;
mod i18n;
mod list;
mod pages;
mod player;
mod store;
mod system;
mod ui;

use app::{App, Filter, Msg, PASTE_BOX, SEARCH_BOX, any_window};
use std::sync::OnceLock;
#[cfg(windows)]
use system::install;
use system::{bridge, card};
use ui::{small, style};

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
            bridge::call_window(&home, app::given());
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
    iced::daemon(App::new, App::update, app::view_of)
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
