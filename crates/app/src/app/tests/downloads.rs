//! Adding, pausing, finishing, and everything that can go wrong.

use super::*;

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
fn closing_warns_only_when_something_would_be_lost() {
    both(|mut d, t| {
        d.app.settings.on_close = OnClose::Quit;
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
        d.app.settings.on_close = OnClose::Quit;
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

/// The next video of a playlist comes into the list only when all of it is here.
#[test]
fn no_sleep_while_the_browser_still_keeps_films() {
    both(|mut d, _| {
        d.say(Msg::SetAfter(After::Sleep));
        let id = d.add("first.mp4");
        let home = d.app.home.clone();
        keep::put(&home, "next", "v", "AAAA");
        d.finishes(id);
        assert_eq!((d.app.countdown, d.app.not_yet), (None, true));
        d.say(Msg::Tick);
        assert_eq!(d.app.countdown, None);
        std::fs::remove_dir_all(home.join("kept")).unwrap();
        d.say(Msg::Tick);
        assert_eq!((d.app.countdown, d.app.not_yet), (Some(60), false));
        // One begins during the countdown.
        keep::put(&home, "another", "v", "AAAA");
        d.say(Msg::Second);
        assert_eq!((d.app.countdown, d.app.not_yet), (None, true));
        assert_eq!(d.app.after, After::Sleep);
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
    // The videos and pictures of a post: with names, and a film without a link.
    let post = r##"{"do":"add_many","items":[
        {"url":"https://a.com/p.jpg","name":"nasa - Two stars (1).jpg"},
        {"url":"https://a.com/p/1#film-22","name":"nasa - Two stars (2)","manifest":"<MPD/>","files":["https://b.com/v.mp4"],"seconds":9.5}]}"##;
    let (reply, mut answer) = Reply::new();
    d.say(Msg::Bridge(serde_json::from_str(post).unwrap(), reply));
    assert_eq!(answer.try_recv(), Ok(Answer::Added { count: 2 }));
    let [picture, film] = &d.app.list.items[3..] else {
        panic!()
    };
    assert_eq!(picture.title.as_deref(), Some("nasa - Two stars (1).jpg"));
    assert!(picture.film.is_none() && film.film.as_ref().is_some_and(|f| f.seconds == 9.5));
    // Chosen together: one folder, numbered in the order of the page, and the next ones go on.
    let dir = d.app.settings.dir.join("Sea_ all");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("004 - before.jpg"), b"x").unwrap();
    let together = |d: &mut Desk, links: &[&str]| {
        let items = links.iter().map(|l| bridge::Offer {
            folder: "Sea: all".into(),
            name: "wave.jpg".into(),
            ..offer(l)
        });
        let items = items.collect();
        d.say(Msg::Bridge(Ask::AddMany { items }, Reply::new().0));
        let last = d.app.list.items.last().unwrap();
        assert!(last.dir == dir && last.exact, "{:?}", last.dir);
        last.title.clone().unwrap()
    };
    let first = [
        "https://a.com/w1",
        "https://a.com/1.zip",
        "https://a.com/w2",
    ];
    assert_eq!(
        together(&mut d, &first),
        "006 - wave.jpg",
        "one was there already"
    );
    assert_eq!(together(&mut d, &["https://a.com/w3"]), "007 - wave.jpg");
    std::fs::remove_dir_all(&dir).unwrap();
    // The browser's side writes it like this.
    let ask = r#"{"do":"add_many","items":[{"url":"https://a.com/1","referrer":"","user_agent":"","cookies":""}]}"#;
    assert!(matches!(serde_json::from_str(ask), Ok(Ask::AddMany { .. })));
    let told = serde_json::to_string(&Answer::Added { count: 3 }).unwrap();
    assert_eq!(told, r#"{"answer":"added","count":3}"#);
}
