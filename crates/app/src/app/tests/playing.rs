//! The player, its small window and subtitles.

use super::*;

#[test]
fn watching_while_it_downloads() {
    both(|mut d, t| {
        d.app.width = 1250.0;
        d.say(Msg::Pasted {
            text: Some(magnet()),
            in_box: false,
        });
        let id = d.app.list.items[0].id;
        assert!(!d.shows(t.play), "nothing is known about it yet");
        d.swarm(id, Phase::Downloading);
        d.click(t.play);
        let p = d.app.player.as_ref().unwrap();
        assert_eq!(
            (p.name.as_str(), p.file),
            ("Sintel.mkv", 0),
            "the film, not its extras"
        );
        assert!(p.url.starts_with("http://127.0.0.1:") && d.app.page == Page::Player);
        // Arabic subtitles come by themselves in the Arabic window.
        assert_eq!(p.track, d.app.rtl().then_some(2));
        assert!(d.shows(t.now_playing) && d.shows(t.buffering));
        d.say(Msg::Subtitle(Some(2)));
        let lines =
            player::read_subtitles("1\n00:01:00,000 --> 00:01:05,000\nمرحبا بك\n".as_bytes());
        d.say(Msg::GotSubtitle(2, lines));
        d.app.player.as_mut().unwrap().now = cinema::Now {
            at: 62.0,
            length: 888.0,
            playing: true,
            ready: true,
            picture: Some((1280, 544)),
            sound: true,
            ..Default::default()
        };
        assert!(d.shows("مرحبا بك") && d.shows("1:02") && d.shows("14:48"));
        d.picture("player");
        // A computer that is too slow says so, for a moment.
        assert!(!d.shows(t.too_slow));
        let p = d.app.player.as_mut().unwrap();
        let now = p.now;
        p.hear(cinema::Now { slow: true, ..now });
        assert!(d.shows(t.too_slow) && d.shows(t.too_slow_about));
        d.picture("player-slow");
        let p = d.app.player.as_mut().unwrap();
        p.slow = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(20));
        p.hear(cinema::Now { slow: true, ..now });
        assert!(p.slow.is_none() || !d.shows(t.too_slow), "only once");
        d.app.player.as_mut().unwrap().now = now;
        d.click(t.subtitles);
        d.picture("captions");
        // They come a moment later than the film says.
        d.say(Msg::Captions(caption::Do::Delay(4.0)));
        assert!(!d.shows("مرحبا بك"));
        d.say(Msg::Captions(caption::Do::Delay(0.0)));
        assert!(d.shows("مرحبا بك"));
        d.click(t.subs_off);
        assert!(!d.shows("مرحبا بك"));
        d.click(t.shut);
        // The other film of the same torrent, and back.
        d.click(t.previous);
        assert_eq!(d.app.player.as_ref().unwrap().name, "making-of.mp4");
        d.click(t.next);
        let p = d.app.player.as_ref().unwrap();
        assert_eq!(p.name, "Sintel.mkv");
        assert_eq!(p.from, Some(62.0), "it goes on where it was");
        // It may finish meanwhile, or be deleted.
        d.finishes(id);
        assert!(d.app.player.is_some());
        d.click(t.full_screen);
        assert!(d.app.player.as_ref().unwrap().full && !d.shows(t.settings));
        d.say(Msg::Escape);
        assert!(!d.app.player.as_ref().unwrap().full && d.app.page == Page::Player);
        d.say(Msg::Remove(id));
        assert!(d.app.player.is_none() && d.app.page == Page::Downloads);
    });
}

#[test]
fn any_film_of_this_computer() {
    both(|mut d, t| {
        d.app.width = 1250.0;
        d.click(t.player);
        assert!(d.shows(t.film_title) && d.shows(t.open_film));
        for (template, name) in Template::ALL {
            d.look(|l| l.template = template);
            for wide in [1250.0, 760.0] {
                d.app.width = wide;
                assert!(d.shows(t.film_title) && d.shows(t.play), "{name} {wide}");
                d.picture(&format!("open-{name}-{wide}"));
            }
        }
        d.app.width = 1250.0;
        let dir = d.dir.path().join("my films");
        std::fs::create_dir(&dir).unwrap();
        for n in ["Show s01e01.mkv", "Show s01e02.mkv", "Show s01e03.mkv"] {
            std::fs::write(dir.join(n), "film").unwrap();
        }
        let srt = "1\n00:01:00,000 --> 00:01:05,000\nBeside it\n";
        std::fs::write(dir.join("Show s01e02.srt"), srt).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        // From the menu "Open with" of Windows.
        d.say(Msg::OpenThese(vec![at("Show s01e02.mkv")]));
        let name = |d: &Desk| d.app.player.as_ref().unwrap().name.clone();
        assert_eq!(name(&d), "Show s01e02.mkv");
        assert!(d.app.page == Page::Player && d.app.list.items.is_empty());
        let play = |d: &mut Desk, at: f64, ended: bool| {
            d.app.player.as_mut().unwrap().now = cinema::Now {
                at,
                length: 888.0,
                playing: !ended,
                ended,
                ready: true,
                picture: Some((1280, 720)),
                sound: true,
                ..Default::default()
            };
        };
        play(&mut d, 62.0, false);
        assert!(
            d.shows("Beside it"),
            "subtitles beside the film come by themselves"
        );
        d.picture("own");
        // It stays when nothing is downloaded, and is remembered without being in the list.
        d.say(Msg::Tick);
        d.click(t.next);
        assert_eq!(name(&d), "Show s01e03.mkv");
        assert!(!d.shows(t.next) && d.shows(t.previous));
        d.say(Msg::Other(-1));
        let p = d.app.player.as_ref().unwrap();
        assert_eq!((p.name.as_str(), p.from), ("Show s01e02.mkv", Some(62.0)));
        play(&mut d, 62.0, false);
        d.say(Msg::StopPlaying);
        assert!(
            d.app.player.is_none() && d.shows(t.open_film),
            "ready for another one"
        );
        // Dropped, several at once: the first one plays.
        d.say(Msg::Go(Page::Downloads));
        d.say(Msg::Dropped(dir.join("Show s01e01.mkv")));
        d.say(Msg::Dropped(dir.join("Show s01e03.mkv")));
        assert_eq!(name(&d), "Show s01e01.mkv");
        d.say(Msg::FilmPicked(Some(dir.join("gone.mkv"))));
        assert!(d.shows(t.file_missing) && name(&d) == "Show s01e01.mkv");
        // What was watched goes with the history.
        assert!(!d.app.settings.stopped.is_empty());
        d.say(Msg::ClearHistory);
        assert!(d.app.settings.stopped.is_empty());
        // A link from the page of the player is downloaded and watched.
        d.say(Msg::StopPlaying);
        d.say(Msg::FilmLink("hello".into()));
        d.say(Msg::PlayLink);
        assert!(d.shows(t.not_a_link) && d.app.list.items.is_empty());
        d.say(Msg::FilmLink("https://example.com/film.mp4".into()));
        d.say(Msg::PlayLink);
        assert!(d.app.list.items.len() == 1 && d.app.film_link.is_empty());
    });
}

#[test]
fn the_film_in_a_window_of_its_own() {
    both(|mut d, t| {
        plays(&mut d, t, (1280, 720));
        assert!(d.app.float.id.is_none());
        d.click(t.pop_out);
        let id = d.app.float.id.expect("it is open");
        assert_eq!(d.app.float.size, iced::Size::new(480.0, 270.0));
        assert!(d.shows(t.popped) && !d.shows(t.full_screen));
        d.picture("popped");
        // Quiet until the mouse comes.
        assert!(!d.pane_shows(Pane::Float, t.pop_back));
        d.say(Msg::Float(float::Do::Over(true)));
        assert!(d.pane_shows(Pane::Float, t.pop_back) && d.pane_shows(Pane::Float, "14:48"));
        d.pane_picture(Pane::Float, "float");
        // The rest of Thrust can be used meanwhile, and the keys belong to the film.
        d.say(Msg::Go(Page::Settings));
        d.say(Msg::In(id, Box::new(Msg::Louder(-5))));
        assert_eq!(d.app.settings.volume, 75);
        assert!(d.app.page == Page::Settings && d.app.float.id == Some(id));
        // Where it was and how wide comes back the next time.
        d.say(Msg::In(
            id,
            Box::new(Msg::Placed(iced::Point::new(40.0, 50.0))),
        ));
        let wide = iced::Size::new(640.0, 500.0);
        d.say(Msg::In(id, Box::new(Msg::Resized(wide))));
        let f = d.app.settings.float;
        assert_eq!((f.at, f.width), (Some((40.0, 50.0)), 640.0));
        // The next one of the series stays in that window.
        d.say(Msg::Other(-1));
        assert!(d.app.player.as_ref().unwrap().out && d.app.page == Page::Settings);
        assert_eq!(d.app.float.id, Some(id));
        d.pane_click(Pane::Float, t.pop_back);
        assert!(d.app.float.id.is_none() && d.app.page == Page::Player);
        assert!(!d.app.player.as_ref().unwrap().out);
    });
}

#[test]
fn closing_that_window_loses_nothing() {
    both(|mut d, t| {
        plays(&mut d, t, (720, 1280));
        d.click(t.pop_out);
        let (id, size) = (d.app.float.id.unwrap(), d.app.float.size);
        assert!(size.height > size.width, "a tall film has a tall window");
        d.say(Msg::In(id, Box::new(Msg::AskClose)));
        assert!(d.app.float.id.is_none() && d.app.player.is_some());
        assert!(d.app.page == Page::Player && !d.app.ask_close);
        d.say(Msg::Float(float::Do::Swap));
        assert!(d.app.float.id.is_some());
        d.say(Msg::StopPlaying);
        assert!(d.app.float.id.is_none() && d.app.player.is_none());
    });
}

#[test]
fn subtitles_from_elsewhere() {
    both(|mut d, t| {
        let id = plays(&mut d, t, (1280, 544));
        d.say(Msg::Subtitle(None));
        d.click(t.subtitles);
        // Without a key the site cannot be asked, and the page says why.
        assert!(d.shows(t.subs_about) && !d.shows(t.subs_find));
        d.picture("captions-key");
        d.say(Msg::Captions(caption::Do::Key("two words".into())));
        d.say(Msg::Captions(caption::Do::KeepKey));
        assert!(d.app.settings.subs.key.is_empty());
        d.say(Msg::Captions(caption::Do::Key(" abc123 ".into())));
        d.say(Msg::Captions(caption::Do::KeepKey));
        assert_eq!(d.app.settings.subs.key, "abc123");
        d.click(t.subs_find);
        assert!(d.shows(t.subs_busy));
        let film = d.app.player.as_ref().unwrap().key();
        let one = |name: &str, exact| thrust::subs::Found {
            file: 5,
            name: name.into(),
            language: "ar".into(),
            exact,
            ..Default::default()
        };
        let found = || Ok(vec![one("Sintel exact", true), one("Sintel other", false)]);
        // An answer for a film that is not on any more changes nothing.
        d.say(Msg::Captions(caption::Do::Found(
            "9-9".into(),
            false,
            found(),
        )));
        assert!(!d.shows("Sintel exact"));
        d.say(Msg::Captions(caption::Do::Found(
            film.clone(),
            false,
            found(),
        )));
        assert!(d.shows("Sintel exact") && d.shows("Sintel other"));
        d.picture("captions-found");
        let taken = thrust::subs::Taken {
            bytes: "1\n00:01:00,000 --> 00:01:05,000\nأهلا\n".into(),
            left: Some(4),
        };
        let took = |r| Msg::Captions(caption::Do::Took(film.clone(), one("Sintel", true), r));
        d.say(took(Err(thrust::subs::Why::Limit("5 hours".into()))));
        assert!(d.shows(&format!("{} (5 hours)", t.subs_limit)));
        d.say(took(Ok(taken)));
        assert!(d.shows("أهلا"), "it is shown at once");
        let p = d.app.player.as_ref().unwrap();
        assert!(p.captions.on == Some(0) && p.track.is_none());
        // A file of the person's own, dropped on the window.
        let own = d.dir.path().join("mine.srt");
        std::fs::write(&own, "1\n00:01:00,000 --> 00:01:05,000\nMy own\n").unwrap();
        d.say(Msg::Dropped(own));
        assert!(d.shows("My own"));
        let bad = d.dir.path().join("bad.srt");
        std::fs::write(&bad, "hello").unwrap();
        d.say(Msg::Captions(caption::Do::Files(vec![bad])));
        assert!(d.shows(t.subs_unread) && d.shows("My own"));
        d.say(Msg::Remove(id));
    });
}

#[test]
fn how_the_film_looks() {
    both(|mut d, t| {
        plays(&mut d, t, (1280, 544));
        assert!(!d.shows(t.filters));
        d.click(t.picture);
        for s in [t.filters, t.brightness, t.contrast, t.f_vivid] {
            assert!(d.shows(s), "{s}");
        }
        d.picture("tune");
        d.app.width = 760.0;
        for s in [t.picture, t.pop_out, t.full_screen] {
            assert!(d.shows(s), "{s}");
        }
        d.picture("tune-narrow");
        d.app.width = 1250.0;
        d.click(t.f_grey);
        let look = |d: &Desk| d.app.player.as_ref().unwrap().look;
        assert_eq!(look(&d).saturation, 0.0);
        d.say(Msg::Tune(tune::Do::Set(tune::What::Brightness, 0.3)));
        d.say(Msg::Tune(tune::Do::Turn));
        let l = look(&d);
        assert!(l.brightness == 0.3 && l.turn == 1 && l.saturation == 0.0);
        // The next film of the series looks the same.
        d.say(Msg::Other(-1));
        assert_eq!(look(&d), l);
        d.say(Msg::Tune(tune::Do::Reset));
        assert_eq!(look(&d), cinema::Look::default());
    });
}

#[test]
fn what_can_be_played() {
    both(|mut d, t| {
        let id = d.add("film.mkv");
        d.moves(id, Phase::Downloading, true);
        assert!(!d.shows(t.play), "this server gives no way to look into it");
        d.finishes(id);
        assert!(d.shows(t.play) && !d.shows(t.open));
        d.click(t.more);
        assert!(d.shows(t.open));
        let zip = d.add("a.zip");
        d.finishes(zip);
        assert!(d.item(zip).finished() && !player::can_play(d.item(zip)));
        // What Windows cannot play goes to another player.
        d.say(Msg::Play(id, None));
        d.app.player.as_mut().unwrap().alone = true;
        assert!(d.shows(t.cannot_play) && d.shows(t.other_player));
        d.click(t.stop);
        assert!(d.app.player.is_none());
    });
}
