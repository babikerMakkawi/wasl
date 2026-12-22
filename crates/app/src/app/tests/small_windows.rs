//! The question before a download, and the small progress window.

use super::*;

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
