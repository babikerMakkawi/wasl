//! Beside the clock: what closing the window means.

use super::*;
use crate::store::OnClose;
use crate::system::tray;

fn offered(d: &Desk) -> Vec<tray::Press> {
    let now = d.app.tray.as_ref();
    now.map_or(vec![], |(s, _)| s.menu.iter().map(|m| m.0).collect())
}

#[test]
fn the_first_time_it_asks_and_then_remembers() {
    both(|mut d, t| {
        assert!(d.app.tray.is_none(), "no icon before somebody wants it");
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::AskClose);
        assert!(!d.app.closing && !d.app.hidden && d.shows(t.ask_tray));
        d.picture("ask-tray");
        // Esc: the window simply stays.
        d.say(Msg::Escape);
        assert!(!d.shows(t.ask_tray) && !d.app.hidden);

        d.say(Msg::AskClose);
        d.click(t.stay);
        assert!(d.app.hidden && !d.app.closing);
        assert_eq!(d.app.settings.on_close, OnClose::Tray);
        assert_eq!(offered(&d), [tray::Press::Open, tray::Press::Quit]);
        let kept = store::load(&d.app.home).0;
        assert_eq!(kept.on_close, OnClose::Tray);

        d.say(Msg::Tray(tray::Press::Open));
        assert!(!d.app.hidden && !d.shows(t.ask_tray));
        d.say(Msg::AskClose);
        assert!(d.app.hidden, "it does not ask again");
        // A second start brings the window back, too.
        let (reply, _answer) = Reply::new();
        d.say(Msg::Bridge(Ask::Show, reply));
        assert!(!d.app.hidden);
    });
}

#[test]
fn closing_can_still_mean_quit() {
    both(|mut d, t| {
        d.say(Msg::AskClose);
        d.click(t.quit);
        assert!(d.app.closing && !d.app.hidden);
        assert_eq!(d.app.settings.on_close, OnClose::Quit);
        assert!(d.app.tray.is_none());
        // And pressing twice is an answer as well, for this one time.
        let mut d = Desk::new(d.app.settings.lang);
        d.say(Msg::AskClose);
        d.say(Msg::AskClose);
        assert!(d.app.closing && d.app.settings.on_close == OnClose::Ask);
    });
}

#[test]
fn downloads_go_on_beside_the_clock() {
    both(|mut d, t| {
        d.app.settings.on_close = OnClose::Tray;
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, false);
        d.say(Msg::AskClose);
        assert!(d.app.hidden && !d.app.ask_close, "nothing is lost there");
        assert!(!d.item(id).live.as_ref().unwrap().stop.is_cancelled());
        assert!(offered(&d).contains(&tray::Press::PauseAll));

        // To quit would lose it, so the window comes back with the question.
        d.say(Msg::Tray(tray::Press::Quit));
        assert!(!d.app.closing && !d.app.hidden && d.shows(t.ask_close));
        d.click(t.keep_open);
        assert!(!d.app.closing);

        d.moves(id, Phase::Downloading, true);
        d.say(Msg::AskClose);
        d.say(Msg::Tray(tray::Press::PauseAll));
        assert!(d.app.hidden && d.item(id).status == Status::Paused);
        assert!(offered(&d).contains(&tray::Press::ResumeAll));
        assert!(!offered(&d).contains(&tray::Press::PauseAll));
        d.say(Msg::Tray(tray::Press::Quit));
        assert!(d.app.closing && d.app.tray.is_none());
    });
}

/// An update needs the program to be gone, not hidden.
#[test]
fn an_update_can_end_it_there() {
    both(|mut d, _| {
        d.app.settings.on_close = OnClose::Tray;
        d.say(Msg::AskClose);
        let (reply, mut answer) = Reply::new();
        d.say(Msg::Bridge(Ask::Leave, reply));
        assert_eq!(answer.try_recv().unwrap(), Answer::ok());
        assert!(d.app.closing);
    });
}

#[test]
fn the_settings_know_all_three() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::Pref(Pref::General));
        d.click(t.stay);
        assert!(d.app.settings.on_close == OnClose::Tray && !d.app.hidden);
        assert!(d.app.tray.is_some());
        d.picture("settings-on-close");
        d.click(t.close_ask);
        assert!(d.app.settings.on_close == OnClose::Ask && d.app.tray.is_none());
        d.click(t.quit);
        assert!(d.app.settings.on_close == OnClose::Quit && !d.app.closing);
    });
}
