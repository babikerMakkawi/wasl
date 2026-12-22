//! Torrents: their files, sharing, and being alone.

use super::*;

#[test]
fn a_magnet_link_and_its_files() {
    both(|mut d, t| {
        let l = d.app.settings.lang;
        d.say(Msg::Typed(magnet()));
        d.click(t.download);
        let id = d.app.list.items[0].id;
        assert!(d.shows("Sintel"));
        // The same torrent, written in another way.
        d.say(Msg::Typed(format!(
            "magnet:?xt=urn:btih:{}",
            HASH.to_uppercase()
        )));
        d.click(t.download);
        assert!(d.shows(t.already) && d.app.list.items.len() == 1);
        d.say(Msg::Progress(
            id,
            Progress {
                phase: Phase::Searching,
                ..Default::default()
            },
        ));
        assert!(d.shows(t.searching));

        d.swarm(id, Phase::Downloading);
        assert!(d.shows(&i18n::people(l, 23)) && d.shows(&i18n::files_of(l, 4, 4)));
        d.click(t.more);
        assert!(!d.shows(t.open_in_browser) && !d.shows(t.check));
        d.click(t.choose_files);
        d.click("poster.jpg");
        d.click("Extras/making-of.mp4");
        d.picture("torrent");
        assert_eq!(d.item(id).torrent.as_ref().unwrap().only, Some(vec![0, 2]));
        assert_eq!(d.item(id).size, Some((700 << 20) + (60 << 10)));
        d.click("Sintel.mkv");
        d.click("Subtitles/Sintel.ar.srt");
        assert!(d.shows(t.one_file));
        d.click(t.all_files);
        assert_eq!(d.item(id).torrent.as_ref().unwrap().only, None);
        // It survives a restart of the program, choice and all.
        d.click("poster.jpg");
        let saved = store::load(&d.app.home).1;
        let s = saved.get(id).unwrap().torrent.as_ref().unwrap();
        assert_eq!((s.files.len(), s.only.clone()), (4, Some(vec![0, 1, 2])));
        assert_eq!(s.given, 30 << 20);

        // Finished: one more file can still be fetched.
        d.finishes(id);
        assert!(d.shows(t.done) && !d.shows(t.sharing));
        d.click("Sintel.mkv");
        assert!(d.shows(t.file_is_here) && d.item(id).finished());
        d.click("poster.jpg");
        let i = d.item(id);
        assert_eq!(i.status, Status::Running);
        assert_eq!(i.torrent.as_ref().unwrap().had, [0, 1, 2]);
        let thrust::Job::Torrent(j) = i.job() else {
            panic!("not a torrent")
        };
        assert!(j.more && j.only.is_none() && j.target.is_some());

        // Not any more: the new file goes, the finished ones stay.
        let part = d.dir.path().join("Sintel.part");
        std::fs::create_dir_all(&part).unwrap();
        for f in ["Sintel.mkv", "poster.jpg"] {
            std::fs::write(part.join(f), "x").unwrap();
        }
        d.say(Msg::Remove(id));
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty() && !part.exists());
        let back = d.dir.path().join("Sintel");
        assert!(back.join("Sintel.mkv").exists() && !back.join("poster.jpg").exists());
    });
}

#[test]
fn sharing_is_a_choice() {
    both(|mut d, t| {
        d.say(Msg::Pasted {
            text: Some(magnet()),
            in_box: false,
        });
        let id = d.app.list.items[0].id;
        d.swarm(id, Phase::Downloading);
        d.finishes(id);
        assert!(d.item(id).sharing.is_none(), "not without being asked");
        d.click(t.more);
        d.click(t.share);
        assert!(d.item(id).sharing.is_some() && d.shows(t.checking));
        let p = Progress {
            phase: Phase::Sharing,
            uploaded: 10 << 20,
            ..Default::default()
        };
        d.say(Msg::Shared(id, p));
        let gave = i18n::gave(d.app.settings.lang, "40.0 MB");
        assert!(d.shows(t.sharing) && d.shows(&gave), "30 before and 10 now");
        d.picture("sharing");
        assert_eq!(d.app.list.running(), 0, "it takes nobody's place");
        d.click(t.more);
        d.click(t.stop_sharing);
        let stop = &d.item(id).sharing.as_ref().unwrap().stop;
        assert!(stop.is_cancelled());
        d.say(Msg::ShareEnded(id, Err(Error::Cancelled)));
        assert!(d.item(id).sharing.is_none() && !d.shows(t.sharing));

        // "Always" in the settings leaves this one alone: the person stopped it.
        d.say(Msg::Go(Page::Settings));
        d.click(t.torrents);
        d.picture("torrent-settings");
        d.click(t.always);
        assert!(d.item(id).sharing.is_none());
        d.app
            .list
            .get_mut(id)
            .unwrap()
            .torrent
            .as_mut()
            .unwrap()
            .share = None;
        d.click(t.as_much);
        assert!(d.item(id).sharing.is_none(), "enough was given already");
        d.click(t.always);
        assert!(d.item(id).sharing.is_some());
        d.say(Msg::ShareEnded(id, Err(Error::FileChanged)));
        assert!(d.item(id).sharing.is_none(), "no endless tries");
        d.click("1 MB/s");
        assert_eq!(d.app.settings.upload, Some(1024));
    });
}

#[test]
fn torrent_files_from_everywhere() {
    both(|mut d, t| {
        let file = d.dir.path().join("a.torrent");
        std::fs::write(&file, torrent_file()).unwrap();
        // Dropped on the window, opened from Windows, or twice.
        d.say(Msg::Dropped(file.clone()));
        let i = &d.app.list.items[0];
        assert_eq!(
            (i.name.as_str(), i.status.clone()),
            ("Holiday", Status::Running)
        );
        assert!(i.link.starts_with("magnet:") && file.exists());
        let (reply, _answer) = Reply::new();
        let what = vec![file.to_string_lossy().into_owned()];
        d.say(Msg::Bridge(Ask::Open { what }, reply));
        assert!(d.app.list.items.len() == 1 && d.shows(t.already));
        let id = d.app.list.items[0].id;
        d.say(Msg::Remove(id));
        d.ends(id, Error::Cancelled);
        assert!(d.app.list.items.is_empty() && d.app.list.gone.is_empty());

        // A link to one: the small file comes first, then what it stands for.
        let id = d.add("b.torrent");
        let small = d.dir.path().join("b.torrent");
        std::fs::write(&small, torrent_file()).unwrap();
        d.finishes(id);
        let i = d.item(id);
        assert_eq!(
            (i.name.as_str(), i.status.clone()),
            ("Holiday", Status::Running)
        );
        assert!(i.torrent.is_some() && !small.exists() && d.app.history.is_empty());

        // Something else with that name is just a file.
        let id = d.add("c.torrent");
        std::fs::write(d.dir.path().join("c.torrent"), "hello").unwrap();
        d.finishes(id);
        assert!(d.item(id).finished() && d.item(id).torrent.is_none());
        d.say(Msg::OpenThese(vec!["c:/nothing/here.torrent".into()]));
        assert!(d.shows(t.bad_torrent));
    });
}

#[test]
fn a_lonely_torrent_keeps_nobody_waiting() {
    let mut d = Desk::new(Lang::En);
    d.app.settings.at_once = 1;
    d.say(Msg::Pasted {
        text: Some(magnet()),
        in_box: false,
    });
    let film = d.add("film.mkv");
    assert_eq!(d.item(film).status, Status::Queued);
    let id = d.app.list.items[0].id;
    d.say(Msg::Progress(
        id,
        Progress {
            phase: Phase::Searching,
            ..Default::default()
        },
    ));
    d.say(Msg::Pause(0)); // anything that looks at the list again
    assert_eq!(d.item(film).status, Status::Running);
}

#[test]
fn a_link_that_turns_out_to_be_a_magnet() {
    let mut d = Desk::new(Lang::En);
    let id = d.add("download.php");
    d.ends(id, Error::IsMagnet(magnet()));
    let i = d.item(id);
    assert_eq!(
        (i.name.as_str(), i.status.clone()),
        ("Sintel", Status::Running)
    );
    assert_eq!(i.torrent.as_ref().unwrap().hash, HASH);
}
