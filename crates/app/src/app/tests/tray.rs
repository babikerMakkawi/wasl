//! Beside the clock: what closing the window means.

use super::*;
use crate::store::OnClose;
use crate::system::tray;

use tray::{Entry, Press};

fn all(menu: &[Entry]) -> Vec<(Press, String, bool)> {
    let one = |e: &Entry| match e {
        Entry::Do(p, w) => vec![(p.clone(), w.clone(), false)],
        Entry::Tick(p, w, on) => vec![(p.clone(), w.clone(), *on)],
        Entry::More(_, inside) => all(inside),
        _ => vec![],
    };
    menu.iter().flat_map(one).collect()
}
fn menu(d: &Desk) -> Vec<(Press, String, bool)> {
    d.app.tray.as_ref().map_or(vec![], |(s, _)| all(&s.menu))
}
fn offered(d: &Desk) -> Vec<Press> {
    menu(d).into_iter().map(|m| m.0).collect()
}
fn ticked(d: &Desk) -> Vec<Press> {
    let on = menu(d).into_iter().filter(|m| m.2);
    on.map(|m| m.0).collect()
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
        let now = offered(&d);
        assert!(now[0] == Press::Open && now.last() == Some(&Press::Quit));
        let work = [
            Press::PauseAll,
            Press::ResumeAll,
            Press::After(After::Sleep),
        ];
        assert!(!work.iter().any(|p| now.contains(p)), "nothing to do");
        let kept = store::load(&d.app.home).0;
        assert_eq!(kept.on_close, OnClose::Tray);

        d.say(Msg::Tray(Press::Open));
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
        assert!(offered(&d).contains(&Press::PauseAll));

        // To quit would lose it, so the window comes back with the question.
        d.say(Msg::Tray(Press::Quit));
        assert!(!d.app.closing && !d.app.hidden && d.shows(t.ask_close));
        d.click(t.keep_open);
        assert!(!d.app.closing);

        d.moves(id, Phase::Downloading, true);
        d.say(Msg::AskClose);
        d.say(Msg::Tray(Press::PauseAll));
        assert!(d.app.hidden && d.item(id).status == Status::Paused);
        assert!(offered(&d).contains(&Press::ResumeAll));
        assert!(!offered(&d).contains(&Press::PauseAll));
        d.say(Msg::Tray(Press::Quit));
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

#[test]
fn the_menu_does_what_it_says() {
    both(|mut d, t| {
        d.app.settings.on_close = OnClose::Tray;
        d.say(Msg::AskClose);
        assert_eq!(ticked(&d), [Press::Limit(None)]);
        d.say(Msg::Tray(Press::Limit(Some(5))));
        assert_eq!(d.app.settings.limit, Some(5));
        assert_eq!(ticked(&d), [Press::Limit(Some(5))]);
        // One that was chosen in the window has its place, too.
        d.app.settings.limit = Some(7);
        d.say(Msg::Tick);
        assert_eq!(ticked(&d), [Press::Limit(Some(7))]);
        assert!(menu(&d).iter().any(|m| m.1 == "7 MB/s"));

        let id = d.add("film.mkv");
        assert!(offered(&d).contains(&Press::After(After::Sleep)));
        d.say(Msg::Tray(Press::After(After::Sleep)));
        assert!(d.app.after == After::Sleep && ticked(&d).contains(&Press::After(After::Sleep)));
        d.say(Msg::SetAfter(After::Nothing));

        assert!(!menu(&d).iter().any(|m| m.1 == "film.mkv"));
        d.finishes(id);
        let (press, ..) = menu(&d).into_iter().find(|m| m.1 == "film.mkv").unwrap();
        assert!(matches!(press, Press::File(_)) && d.app.hidden);
        // It is not there any more: the window comes and says so.
        d.say(Msg::Tray(Press::File("Z:/nowhere/film.mkv".into())));
        assert!(!d.app.hidden && d.app.page == Page::History && d.shows(t.file_missing));
    });
}

#[test]
fn a_copied_link_needs_no_main_window() {
    both(|mut d, _| {
        d.app.settings.on_close = OnClose::Tray;
        d.say(Msg::AskClose);
        let take = |l: &[&str]| Msg::Tray(Press::Take(l.iter().map(|l| l.to_string()).collect()));
        // The question comes in its own small window, as for a browser.
        d.say(take(&["https://a.example/one.zip"]));
        assert!(d.app.hidden && d.app.list.items[0].asking);
        d.app.settings.ask = store::AskFirst::Never;
        d.say(take(&["https://a.example/two.zip"]));
        assert!(d.app.hidden && !d.app.list.items[1].asking);
        assert_eq!(d.app.small.watch, Some(d.app.list.items[1].id));
        // Nothing new: the window shows what is there already.
        d.say(take(&["https://a.example/two.zip"]));
        assert!(!d.app.hidden && d.app.list.items.len() == 2);
    });
}
