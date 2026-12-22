use super::*;

const HASH: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";

#[test]
fn magnets() {
    let m = Magnet::parse(&format!(
        "magnet:?xt=urn:btih:{}&dn=Big+Buck%20Bunny&tr=udp%3A%2F%2Fa.com%3A80&x.pe=1.2.3.4:5&ws=x",
        HASH.to_uppercase()
    ))
    .unwrap();
    assert_eq!(m.hash, HASH);
    assert_eq!(m.name.as_deref(), Some("Big Buck Bunny"));
    assert_eq!(m.trackers, ["udp://a.com:80"]);
    assert_eq!(m.peers, ["1.2.3.4:5".parse().unwrap()]);
    let back = Magnet::parse(&m.link()).unwrap();
    assert_eq!((back.hash, back.name), (m.hash, m.name));
    // The short way of writing the same fingerprint.
    let short = "magnet:?xt=urn:btih:BCW2LJ5GDA5K4HQJ3AY56Z2I2VTASWQQ";
    assert_eq!(hash_of(short).as_deref(), Some(HASH));
    for bad in [
        "magnet:?dn=x",
        "magnet:?xt=urn:btih:123",
        "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e",
        "https://a.com",
    ] {
        assert!(
            matches!(Magnet::parse(bad), Err(Error::BadTorrent(_))),
            "{bad}"
        );
    }
    assert!(is_magnet("MAGNET:?x") && !is_magnet("http://magnet:") && !is_magnet("مغناطيس"));
}

/// A torrent by hand, so that it can be a nasty one.
fn torrent(name: &str, files: &[(&[&str], u64)]) -> Vec<u8> {
    let s = |s: &str| format!("{}:{s}", s.len());
    let list: String = files
        .iter()
        .map(|(path, n)| {
            let p: String = path.iter().map(|c| s(c)).collect();
            format!("d6:lengthi{n}e4:pathl{p}ee")
        })
        .collect();
    let total: u64 = files.iter().map(|f| f.1).sum();
    let pieces = total.div_ceil(16384) as usize * 20;
    format!(
        "d4:infod5:filesl{list}e4:name{}12:piece lengthi16384e6:pieces{pieces}:{}ee",
        s(name),
        "x".repeat(pieces)
    )
    .into_bytes()
}

#[test]
fn web_servers_in_the_file() {
    let t = |s: &str| url_list(format!("d8:announce3:abc4:infod1:ai5ee{s}e").as_bytes());
    assert_eq!(t("8:url-list11:http://a.b/"), ["http://a.b/"]);
    assert_eq!(
        t("8:url-listl11:http://a.b/9:ftp://a.b12:https://a.b/e1:zi3e"),
        ["http://a.b/", "https://a.b/"]
    );
    for bad in [
        "",
        "8:url-list",
        "8:url-listl",
        "8:url-list99999999999:x",
        "8:url-listi5e",
    ] {
        assert!(t(bad).is_empty(), "{bad}");
    }
    assert!(url_list(b"").is_empty() && url_list(&[b'l'; 5000]).is_empty());
    assert!(url_list(format!("d1:a{}", "l".repeat(100_000)).as_bytes()).is_empty());
}

#[test]
fn notes_of_the_archive() {
    let files = |names: &[&str]| -> Vec<TorrentFile> {
        let f = |n: &&str| TorrentFile {
            path: n.to_string(),
            size: 1,
            pad: *n == "pad",
        };
        names.iter().map(f).collect()
    };
    let f = files(&[
        "film.mp4",
        "pad",
        "x_meta.xml",
        "x_files.xml",
        "sub/y_meta.xml",
    ]);
    assert_eq!(usual(&f), [0, 4]);
    // Without the first note it is somebody else's torrent.
    assert_eq!(usual(&files(&["a", "x_files.xml"])), [0, 1]);
    assert_eq!(usual(&files(&["x_meta.xml"])), [0]);
}

#[test]
fn names_are_made_safe() {
    let t = torrent(
        "a:b?",
        &[
            (&["CON", "nul.txt"], 5),
            (&["x<y>.mp4"], 5),
            (&["X_Y_.mp4"], 5),
            (&["file.txt:hidden"], 5),
            (&["c:"], 5),
        ],
    );
    let p = Plan::read(&t).unwrap();
    assert_eq!(p.name, "a_b_");
    let names: Vec<_> = p.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        names,
        [
            "_CON/_nul.txt",
            "x_y_.mp4",
            "X_Y_ (1).mp4",
            "file.txt_hidden",
            "c_"
        ]
    );
    assert!(names.iter().all(|n| below(n).is_some()));
    for bad in ["..", "a/b", "a\\b"] {
        assert!(Plan::read(&torrent("t", &[(&[bad, "x"], 5)])).is_err());
    }
    assert!(Plan::read(b"hello").is_err() && Plan::read(b"").is_err());
}

#[test]
fn wiping_leaves_what_is_not_ours() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("T");
    let part = storage::part_path(&target);
    std::fs::create_dir_all(part.join("a/b")).unwrap();
    for f in ["a/b/1", "a/2", "a/mine.txt", "../outside"] {
        std::fs::write(part.join(f), "x").unwrap();
    }
    let files = ["a/b/1", "a/2", "../outside", "gone"].map(|p| TorrentFile {
        path: p.into(),
        size: 1,
        pad: false,
    });
    wipe(&part, &files);
    assert!(part.join("a/mine.txt").exists() && d.path().join("outside").exists());
    assert!(!part.join("a/b").exists() && !part.join("a/2").exists());
    std::fs::remove_file(part.join("a/mine.txt")).unwrap();
    wipe(&part, &files);
    assert!(!part.exists());
}

#[test]
fn links_from_outside_lead_to_no_router() {
    let hash = "a".repeat(40);
    let at = |rest: &str| from_outside(&format!("magnet:?xt=urn:btih:{hash}{rest}"));
    let same = "&dn=A%20B&tr=http%3A%2F%2F10.0.0.1%2Fa&xs=https%3A%2F%2Fx.org%2Fa.torrent";
    assert!(at(same).ends_with(same));
    for bad in [
        "&xs=http%3A%2F%2F192.168.1.1%2Freboot",
        "&XS=http://192.168.1.1/",
        "&ws.1=http%3A%2F%2Flocalhost%3A9%2F&as=http://router/",
        "&ws=http://[::1]/",
    ] {
        assert_eq!(at(&format!("{bad}&dn=x")), at("&dn=x"), "{bad}");
    }
    assert_eq!(
        from_outside("http://nas/a?xs=http://nas/"),
        "http://nas/a?xs=http://nas/"
    );
}

/// A piece is being written in the moment when its file is chosen after all.
#[test]
fn a_write_while_files_are_chosen() {
    let plan = Plan::read(&torrent("t", &[(&["a"], 9)])).unwrap();
    let d = tempfile::tempdir().unwrap();
    let s = Store::new(&plan, d.path().join("t.part"), d.path().join("rest"), false);
    s.with(0, true, |f| f.write_at(&[7; 5], 0)).unwrap(); // it waits in "rest"
    let (begun, wait) = std::sync::mpsc::channel();
    std::thread::scope(|all| {
        let s = &s;
        all.spawn(move || {
            let slowly = |f: &PartFile| {
                begun.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                f.write_at(&[7; 4], 5)
            };
            s.with(0, true, slowly).unwrap();
        });
        wait.recv().unwrap();
        s.choose(&BTreeSet::from([0])).unwrap();
    });
    s.finish().unwrap();
    assert_eq!(std::fs::read(d.path().join("t.part/a")).unwrap(), [7; 9]);
}

#[test]
fn what_was_finished_comes_back() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("T");
    let part = storage::part_path(&target);
    std::fs::create_dir_all(part.join("new")).unwrap();
    for f in ["old", "new/half"] {
        std::fs::write(part.join(f), "x").unwrap();
    }
    let files = ["new/half", "old"].map(|p| TorrentFile {
        path: p.into(),
        size: 9,
        pad: false,
    });
    put_back(&target, &files, &[1]);
    assert!(target.join("old").exists() && !target.join("new").exists());
    assert!(!part.exists());
    put_back(&target, &files, &[1]); // nothing to do is fine too
    assert!(target.join("old").exists());
}

#[test]
fn maps() {
    assert_eq!(map_of(64, |i| i < 32), "9".repeat(32) + &"0".repeat(32));
    assert_eq!(map_of(1, |_| true), "9".repeat(64));
    assert_eq!(map_of(640, |i| i % 10 == 0), "1".repeat(64));
    assert_eq!(map_of(0, |_| true), "");
}

#[test]
fn only_our_files_are_deleted() {
    let d = tempfile::tempdir().unwrap();
    let at = d.path().join("Series");
    std::fs::create_dir_all(at.join("s1")).unwrap();
    let ours = at.join("s1").join("1.mkv");
    std::fs::write(&ours, "x").unwrap();
    let file = |p: &str| TorrentFile {
        path: p.into(),
        size: 1,
        pad: false,
    };
    let files = [file("s1/1.mkv"), file("s1/2.mkv")];
    assert_eq!(belongings(&at, &files), std::slice::from_ref(&at));
    std::fs::write(at.join("my notes.txt"), "mine").unwrap();
    assert_eq!(belongings(&at, &files), std::slice::from_ref(&ours));
    assert_eq!(belongings(&ours, &files[..1]), [ours]);
}
