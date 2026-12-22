//! What browsers hand over, and the films they find.

use super::*;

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

/// Many films of one list: nobody is asked about each, and no window opens for them.
#[test]
fn films_of_a_playlist() {
    both(|mut d, t| {
        d.app.settings.ask = store::AskFirst::Always;
        d.app.settings.sort = true;
        let film = |n: u32, folder: &str| bridge::Offer {
            film: thrust::film::parts::Given {
                seconds: 3.3,
                kept: Some(thrust::film::kept::Kept {
                    id: format!("list{n}"),
                    ..Default::default()
                }),
                ..Default::default()
            },
            name: format!("00{n} - The sea 1/2"),
            folder: folder.into(),
            ..offer(&format!("https://www.example.com/watch?v={n}#film-3300"))
        };
        let out = d.app.settings.dir.clone();
        for (n, folder) in [(1, "Sea: all / parts"), (2, "..\\..\\x")] {
            let (reply, mut answer) = Reply::new();
            d.say(Msg::Bridge(Ask::Add(film(n, folder)), reply));
            assert_eq!(answer.try_recv().unwrap(), Answer::Accepted);
            let i = d.app.list.items.last().unwrap();
            assert_eq!(i.dir.parent(), Some(out.as_path()), "{:?}", i.dir);
            assert!(i.exact && !i.asking);
            assert_eq!(i.title.as_deref(), Some(&*format!("00{n} - The sea 1-2")));
            assert!(!d.asks() && d.app.small.mini.id.is_none());
        }
        // A link to such a list goes to the browser, as only the page knows what is in it.
        let before = d.app.list.items.len();
        d.say(Msg::Pasted {
            text: Some("https://www.youtube.com/playlist?list=PL12345".into()),
            in_box: true,
        });
        assert_eq!(d.app.list.items.len(), before);
        assert!(d.shows(t.list_opened));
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
