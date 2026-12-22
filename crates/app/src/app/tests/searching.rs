//! The search page and its sources.

use super::*;

#[test]
fn searching_and_taking() {
    both(|mut d, t| {
        d.say(Msg::Go(Page::Search));
        assert!(d.shows(t.look_title) && d.shows(t.look_fair));
        d.picture("search-empty");
        d.say(Msg::Look);
        assert!(d.shows(t.look_title), "an empty question asks nobody");
        d.type_in(SEARCH_BOX.into(), "night of the living dead");
        d.enter(SEARCH_BOX.into());
        assert!(d.shows(t.looking) && d.shows("Internet Archive"));
        let round = d.app.look.round;
        let films = vec![
            hit("Night of the Living Dead", 1, HitKind::Video, 4 << 30, None),
            hit(
                "Night of the Living Dead, a very long title that does not fit into the row at all, restored",
                2,
                HitKind::Video,
                1 << 30,
                None,
            ),
        ];
        d.say(Msg::Found(round, 0, Ok(films)));
        let more = vec![
            hit(
                "Living Dead soundtrack",
                3,
                HitKind::Music,
                90 << 20,
                Some(12),
            ),
            hit(
                "Night of the Living Dead",
                1,
                HitKind::Video,
                4 << 30,
                Some(7),
            ),
            hit("Forgotten", 4, HitKind::Book, 9 << 20, Some(0)),
        ];
        d.say(Msg::Found(round, 1, Ok(more)));
        d.say(Msg::Found(round, 2, Err(Error::Unreachable("x".into()))));
        assert_eq!(d.app.look.found.len(), 4, "the same torrent only once");
        let l = d.app.settings.lang;
        assert!(d.shows(&i18n::sharing_now(l, 7)) && d.shows(t.nobody) && d.shows(t.on_web));
        d.picture("search");
        // An answer to an older question comes too late.
        d.say(Msg::Found(
            round - 1,
            0,
            Ok(vec![hit("Old", 9, HitKind::Data, 1, None)]),
        ));
        assert!(!d.shows("Old"));

        d.click(t.music);
        assert!(d.shows("Living Dead soundtrack") && !d.shows("Forgotten"));
        d.click(t.all);
        d.click(t.people);
        let y = |d: &Desk, s: &str| d.screen().find(s).unwrap().bounds().y;
        assert!(y(&d, "Living Dead soundtrack") < y(&d, "Night of the Living Dead"));
        d.click(t.size);
        assert!(y(&d, "Living Dead soundtrack") > y(&d, "Night of the Living Dead"));

        d.click(t.music);
        d.click(t.download);
        assert!(d.shows(t.in_list) && d.shows(t.taken));
        assert!(d.app.page == Page::Search, "to take more than one");
        let i = &d.app.list.items[0];
        assert_eq!(i.name, "Living Dead soundtrack");
        assert_eq!(i.status, Status::Running);
        assert_eq!(d.app.many.files, Some(i.id));
        // Every template, in the smallest window.
        d.say(Msg::HitKind(None));
        (d.app.width, d.app.height) = (740.0, 480.0);
        for (v, name) in look::Template::ALL {
            d.app.settings.looks.template = v;
            for s in ["Living Dead soundtrack", "Internet Archive", t.people] {
                assert!(d.shows(s), "{name}: {s}");
            }
            d.picture(&format!("search-{v:?}"));
        }
    });
}

#[test]
fn own_search_sources() {
    use thrust::search::Speaks;
    both(|mut d, t| {
        let url = "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab";
        d.say(Msg::Go(Page::Search));
        assert!(!d.shows(t.own_title));
        d.click(t.add_source);
        assert!(d.shows(t.own_title) && d.shows(t.own_about));
        d.type_in(search::OWN_URL.into(), &format!(" {url} "));
        d.type_in(search::OWN_KEY.into(), "secret-key");
        assert!(!d.shows("secret-key"));
        d.picture("search-add");
        d.click(t.add);
        assert!(d.shows(t.own_checking) && d.app.look.checking == 1);
        let l = d.app.settings.lang;
        d.say(Msg::OwnChecked(url.into(), Err(Error::LoginRequired)));
        let (why, _) = i18n::source_problem(l, &Error::LoginRequired);
        assert!(d.shows(why) && d.app.settings.search.own.is_empty());
        assert!(!d.app.look.own.url.is_empty(), "to correct it");
        d.click(t.add);
        let own = |name: &str, url: &str, speaks| Own {
            name: name.into(),
            url: url.into(),
            key: String::new(),
            speaks,
        };
        d.say(Msg::OwnChecked(
            url.into(),
            Ok(own("Mine", url, Speaks::Torznab)),
        ));
        assert!(d.shows(t.own_added) && d.shows("Mine") && !d.shows(why));
        assert!(d.app.look.own.url.is_empty() && d.app.look.checking == 0);

        // A whole list: what works is added, what does not is named.
        d.say(Msg::PastedOwn(Some("no address here".into())));
        assert_eq!(d.app.look.checking, 0);
        let list = "https://a.example/feed\n\n  talks.example \nhttps://b.example";
        d.say(Msg::PastedOwn(Some(list.into())));
        assert_eq!(d.app.look.checking, 3);
        let feed = own("Talks", "https://talks.example/rss", Speaks::Feed);
        d.say(Msg::OwnChecked("talks.example".into(), Ok(feed)));
        let bad = Err(Error::BadServer("x".into()));
        d.say(Msg::OwnChecked("https://b.example".into(), bad));
        assert!(d.shows("Talks") && d.shows(t.a_feed) && d.shows("https://b.example"));
        d.picture("search-sources");
        assert_eq!(d.app.settings.search.places().len(), 6);
        d.say(Msg::DropOwn(0));
        assert!(!d.shows("Mine") && d.shows("Talks"));
        let saved = store::load(&d.app.home).0.search.own;
        assert_eq!((saved.len(), saved[0].speaks), (1, Speaks::Feed));
        // The same place is in the settings.
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::Pref(Pref::Torrents));
        assert!(d.shows(t.own_title) && d.shows("Talks") && d.shows("Blender Studio"));
        d.say(Msg::DropOwn(0));
        let all = &mut d.app.settings.search;
        (all.archive, all.academic, all.free, all.films) = (false, false, false, false);
        d.say(Msg::LookFor("x".into()));
        d.say(Msg::Look);
        assert!(d.shows(t.no_sources));
    });
}

/// Shelves, a closer look, versions, pictures, and films that are only a page.
#[test]
fn looking_around() {
    use iced::widget::image::Handle;
    use thrust::search::Shelf;
    both(|mut d, t| {
        d.app.width = 1100.0;
        d.say(Msg::Go(Page::Search));
        assert_eq!(d.app.look.shelves.len(), Shelf::ALL.len());
        assert!(d.shows(t.open_films) && d.shows(t.audio_books));
        let many = |name: &str, kind| -> Vec<Hit> {
            let one = |n: u8| Hit {
                picture: Some(format!("https://p.example/{name}{n}.jpg")),
                ..hit(&format!("{name} {n}"), n, kind, 700 << 20, None)
            };
            (1..=30).map(one).collect()
        };
        let mut films = many("Open film", HitKind::Video);
        films[0].film = true;
        films[0].link = "https://films.example/videos/watch/a1".into();
        d.say(Msg::OnShelf(Shelf::OpenFilms, Ok(films)));
        d.say(Msg::OnShelf(
            Shelf::Music,
            Ok(many("Quiet song", HitKind::Music)),
        ));
        d.say(Msg::OnShelf(Shelf::Cartoons, Ok(vec![])));
        let gone = Err(Error::Unreachable("x".into()));
        d.say(Msg::OnShelf(Shelf::Books, gone));
        assert!(d.shows("Open film 1") && d.shows("Quiet song 2") && !d.shows("Open film 20"));
        assert!(!d.shows(t.cartoons), "an empty shelf takes no room");
        for n in 1..=6u8 {
            let colours = [40 * n, 90, 200 - 30 * n, 255];
            let p = Handle::from_rgba(64, 48, colours.repeat(64 * 48));
            let url = format!("https://p.example/Open film{n}.jpg");
            d.say(Msg::WantPicture(url.clone()));
            d.say(Msg::Picture(url, Some(p)));
        }
        d.say(Msg::Picture(
            "https://p.example/Quiet song1.jpg".into(),
            None,
        ));
        d.picture("shelves");
        d.click(t.see_all);
        assert!(d.shows("Open film 20") && !d.shows("Quiet song 1"));
        d.picture("shelf");

        // Only the site knows where the film is. Watching it starts by itself.
        d.click("Open film 1");
        assert!(d.shows(t.play) && d.shows(t.open_in_browser));
        d.picture("closely");
        d.click(t.play);
        assert!(d.shows(t.in_list) && d.app.list.items.is_empty());
        let film = Box::new(d.app.look.peek.clone().unwrap());
        let no = Err(Error::BadServer("x".into()));
        d.say(Msg::FilmAt(film.clone(), true, no));
        assert!(d.shows(t.play), "it can be tried again");
        let file = "https://films.example/static/77-1080.mp4".to_string();
        d.say(Msg::FilmAt(film, true, Ok(file)));
        let i = &d.app.list.items[0];
        assert_eq!(i.title.as_deref(), Some("Open film 1.mp4"));
        assert_eq!(i.link, "https://films.example/static/77-1080.mp4");
        d.click(t.back);
        d.click(t.back);
        assert!(d.shows(t.look_title) && d.shows(t.open_films));
        // What did not answer was asked again.
        let state = |d: &Desk| {
            let all = &d.app.look.shelves;
            all.iter()
                .find(|s| s.0 == Shelf::Books)
                .unwrap()
                .1
                .is_none()
        };
        assert!(state(&d));

        // Three versions of one film are one entry, until somebody looks closely.
        d.type_in(SEARCH_BOX.into(), "old film");
        d.enter(SEARCH_BOX.into());
        let round = d.app.look.round;
        let versions = [
            ("Old Film (1968) 1080p", 41, 9),
            ("Old.Film.1968.2160p", 42, 3),
            ("old film", 43, 1),
        ];
        let versions = versions.map(|(name, n, s)| hit(name, n, HitKind::Video, 1 << 30, Some(s)));
        d.say(Msg::Found(round, 0, Ok(versions.to_vec())));
        let n = i18n::versions(d.app.settings.lang, 3);
        assert!(d.shows("Old Film (1968) 1080p") && !d.shows("Old.Film.1968.2160p"));
        assert!(d.shows(&n) && d.shows("1080p"));
        d.click("Old Film (1968) 1080p");
        assert!(d.shows("Old.Film.1968.2160p") && d.shows("4K"));
        d.picture("versions");
        d.click(t.back);
        assert!(d.shows(&n));
        d.click(t.back);
        assert!(d.shows(t.look_title) && d.app.look.text.is_empty());
        // The smallest window, in every template.
        (d.app.width, d.app.height) = (740.0, 480.0);
        for (v, _) in look::Template::ALL {
            d.app.settings.looks.template = v;
            assert!(d.shows(t.look_title) && d.shows("Open film 2"));
        }
        d.picture("shelves-small");
    });
}
