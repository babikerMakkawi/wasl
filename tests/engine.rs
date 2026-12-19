//! Real downloads from a server that misbehaves on purpose.
//! The rule in every test: either the exact file, or a clear error. Never a
//! wrong file, and never lost progress.

mod common;
use common::{Rules, Server, noise};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};
use thrust::{Error, Finished, Handle, Job, Limiter, Options, Phase, download};

const MB: usize = 1 << 20;

fn opts(dir: &Path) -> Options {
    Options {
        dir: dir.into(),
        connect_timeout: Duration::from_secs(3),
        answer_timeout: Duration::from_secs(5),
        silence_timeout: Duration::from_secs(5),
        longest_pause: Duration::from_secs(1),
        ..Default::default()
    }
}

async fn finish(h: Handle) -> thrust::Result<Finished> {
    tokio::time::timeout(Duration::from_secs(90), h.wait())
        .await
        .expect("stuck")
}

fn leftovers(dir: &Path) -> Vec<String> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn same(f: &Finished, data: &[u8]) {
    assert!(std::fs::read(&f.path).unwrap() == data, "the file differs");
}

/// Wait until some bytes have arrived.
async fn until(h: &mut Handle, bytes: u64) {
    tokio::time::timeout(
        Duration::from_secs(30),
        h.progress.wait_for(|p| p.received >= bytes),
    )
    .await
    .expect("no progress")
    .unwrap();
}

fn sha(d: &[u8]) -> String {
    use sha2::Digest;
    thrust::storage::hex(&sha2::Sha256::digest(d))
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_download() {
    let data = noise(30 * MB + 123, 1);
    let s = Server::start(Rules::new(data.clone())).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(s.url("a%20b.bin")), opts(d.path())))
        .await
        .unwrap();
    same(&f, &data);
    assert_eq!(leftovers(d.path()), ["a b.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_connection_is_cut_again_and_again() {
    let data = noise(12 * MB, 2);
    let mut r = Rules::new(data.clone());
    r.cut_after = Some(700_000);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(s.url("f.bin")), opts(d.path())))
        .await
        .unwrap();
    same(&f, &data);
    assert!(
        f.fetched < data.len() as u64 * 11 / 10,
        "wasted too much: {}",
        f.fetched
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn internet_goes_away_and_comes_back() {
    let data = noise(12 * MB, 3);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 3 * MB as u64).await;
    s.down.store(true, SeqCst);
    tokio::time::timeout(
        Duration::from_secs(15),
        h.progress
            .wait_for(|p| p.phase == Phase::WaitingForInternet),
    )
    .await
    .expect("outage not noticed")
    .unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    s.set(|r| r.rate = None);
    s.down.store(false, SeqCst);
    let back = Instant::now();
    let f = finish(h).await.unwrap();
    same(&f, &data);
    assert!(
        back.elapsed() < Duration::from_secs(6),
        "slow to continue: {:?}",
        back.elapsed()
    );
    assert!(
        f.fetched < data.len() as u64 * 11 / 10,
        "lost progress: {}",
        f.fetched
    );
}

/// Found by watching a real run: an outage must not look like a server limit.
#[tokio::test(flavor = "multi_thread")]
async fn full_speed_again_after_an_outage() {
    let data = noise(30 * MB, 31);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 3 * MB as u64).await;
    s.down.store(true, SeqCst);
    tokio::time::sleep(Duration::from_secs(7)).await;
    s.down.store(false, SeqCst);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let before = s.sent();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let rate = (s.sent() - before) / 2;
    assert!(
        rate > 3 * MB as u64 / 2,
        "only {rate} bytes per second after the outage"
    );
    h.pause();
    let _ = finish(h).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_and_resume_keeps_everything() {
    let data = noise(16 * MB, 4);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 8 * MB as u64).await;
    h.pause();
    assert_eq!(finish(h).await.unwrap_err(), Error::Cancelled);
    assert_eq!(leftovers(d.path()), ["f.bin.part", "f.bin.part.thrust"]);
    s.set(|r| r.rate = None);
    // The same link again is enough; nobody has to know the word "resume".
    let f = finish(download(Job::Get(s.url("f.bin")), opts(d.path())))
        .await
        .unwrap();
    same(&f, &data);
    assert!(
        f.fetched < 10 * MB as u64,
        "downloaded again: {}",
        f.fetched
    );
    assert_eq!(leftovers(d.path()), ["f.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_part_file_is_noticed() {
    let data = noise(8 * MB, 5);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 4 * MB as u64).await;
    h.pause();
    let _ = finish(h).await;
    // Overwrite everything, like a failing disk would.
    let p = d.path().join("f.bin.part");
    std::fs::write(&p, vec![7u8; data.len()]).unwrap();
    s.set(|r| r.rate = None);
    let f = finish(download(
        Job::Resume {
            file: p.clone(),
            new_link: None,
        },
        opts(d.path()),
    ))
    .await
    .unwrap();
    same(&f, &data);
}

#[tokio::test(flavor = "multi_thread")]
async fn temporary_addresses_renew_themselves() {
    let data = noise(10 * MB, 6);
    let mut r = Rules::new(data.clone());
    r.uses_per_token = Some(3);
    r.cut_after = Some(800_000);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(s.url("link")), opts(d.path())))
        .await
        .unwrap();
    same(&f, &data);
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_link_then_a_new_one_from_another_server() {
    let data = noise(10 * MB, 7);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 3); // slow enough to still be running when the link dies
    r.cut_after = Some(400_000);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("link")), opts(d.path()));
    until(&mut h, 5 * MB as u64).await;
    s.set(|r| {
        r.link_dead = true;
        r.uses_per_token = Some(0);
        r.web_page = true;
    });
    assert_eq!(finish(h).await.unwrap_err(), Error::LinkExpired);

    let mut r2 = Rules::new(data.clone());
    r2.etag = Some("\"other-server\"".into());
    r2.modified = None;
    let s2 = Server::start(r2).await;
    let job = Job::Resume {
        file: d.path().join("file.bin"),
        new_link: Some(s2.url("new?key=1")),
    };
    let f = finish(download(job, opts(d.path()))).await.unwrap();
    same(&f, &data);
    assert!(f.fetched < 7 * MB as u64, "started over: {}", f.fetched);
}

/// The new link works exactly once, for one single request.
#[tokio::test(flavor = "multi_thread")]
async fn one_time_link_is_enough_to_resume() {
    let data = noise(8 * MB, 30);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.max_connections = 1;
    let mut h = download(Job::Get(s.url("f.bin")), o.clone());
    until(&mut h, 4 * MB as u64).await;
    h.pause();
    let _ = finish(h).await;
    let mut r = Rules::new(data.clone());
    r.etag = None;
    r.modified = None;
    r.uses_per_token = Some(1);
    let once = Server::start(r).await;
    let link = fresh_token_link(&once).await;
    let job = Job::Resume {
        file: d.path().join("f.bin"),
        new_link: Some(link),
    };
    same(&finish(download(job, o)).await.unwrap(), &data);
}

/// Ask `/link` for a token address without using it.
async fn fresh_token_link(s: &Server) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = tokio::net::TcpStream::connect(("127.0.0.1", s.port))
        .await
        .unwrap();
    c.write_all(b"GET /link HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut b = [0u8; 1024];
    let n = c.read(&mut b).await.unwrap();
    let t = String::from_utf8_lossy(&b[..n]).to_string();
    let path = t
        .split("Location: /")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_string();
    s.url(&path)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_link_to_another_file_is_refused() {
    let data = noise(8 * MB, 8);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 4 * MB as u64).await;
    h.pause();
    let _ = finish(h).await;
    let wrong = Server::start(Rules::new(noise(8 * MB, 99))).await; // same size and tag!
    let job = Job::Resume {
        file: d.path().join("f.bin"),
        new_link: Some(wrong.url("f.bin")),
    };
    assert_eq!(
        finish(download(job, opts(d.path()))).await.unwrap_err(),
        Error::FileChanged
    );
    // The good progress is still there.
    s.set(|r| r.rate = None);
    let job = Job::Resume {
        file: d.path().join("f.bin"),
        new_link: None,
    };
    same(&finish(download(job, opts(d.path()))).await.unwrap(), &data);
}

#[tokio::test(flavor = "multi_thread")]
async fn file_replaced_on_the_server_is_never_mixed() {
    let mut r = Rules::new(noise(10 * MB, 9));
    r.rate = Some(MB);
    r.cut_after = Some(1_000_000);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("f.bin")), opts(d.path()));
    until(&mut h, 3 * MB as u64).await;
    let new = noise(10 * MB, 10);
    s.set(|r| {
        r.data = Arc::new(new.clone());
        r.etag = Some("\"v2\"".into());
        r.modified = Some("Wed, 02 Dec 2026 10:00:00 GMT".into());
        r.rate = None;
    });
    assert_eq!(finish(h).await.unwrap_err(), Error::FileChanged);
    let mut o = opts(d.path());
    o.restart = true;
    same(
        &finish(download(Job::Get(s.url("f.bin")), o)).await.unwrap(),
        &new,
    );
    assert_eq!(leftovers(d.path()), ["f.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_farm_with_a_different_tag_on_every_machine() {
    let data = noise(8 * MB, 11);
    let mut r = Rules::new(data.clone());
    r.rotating_etag = true;
    r.cut_after = Some(1_000_000);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    same(
        &finish(download(Job::Get(s.url("f.bin")), opts(d.path())))
            .await
            .unwrap(),
        &data,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_page_is_not_saved_as_the_file() {
    let mut r = Rules::new(noise(MB, 12));
    r.web_page = true;
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let e = finish(download(Job::Get(s.url("movie.mp4")), opts(d.path())))
        .await
        .unwrap_err();
    assert_eq!(e, Error::GotWebPage);
    // The same page with a misleading type is recognised by its content.
    s.set(|r| {
        r.web_page = false;
        r.data = Arc::new(b"\n<!doctype html><title>login</title>".to_vec());
    });
    let e = finish(download(Job::Get(s.url("app.zip")), opts(d.path())))
        .await
        .unwrap_err();
    assert_eq!(e, Error::GotWebPage);
    assert!(leftovers(d.path()).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn respects_connection_limits() {
    for code in [429, 403, 503, 403, 403] {
        let data = noise(8 * MB, 13);
        let mut r = Rules::new(data.clone());
        r.max_open = Some((2, code));
        r.rate = Some(2 * MB);
        let s = Server::start(r).await;
        let d = tempfile::tempdir().unwrap();
        let f = finish(download(Job::Get(s.url("f.bin")), opts(d.path()))).await;
        same(&f.unwrap_or_else(|e| panic!("{code}: {e}")), &data);
        let n = s.requests.load(SeqCst);
        assert!(n < 40, "{code}: pushed the server with {n} requests");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mirror_takes_over_when_the_main_site_dies() {
    let data = noise(12 * MB, 14);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let main = Server::start(r.clone()).await;
    r.etag = Some("\"mirror\"".into());
    let mirror = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.mirrors = vec![mirror.url("f.bin")];
    let mut h = download(Job::Get(main.url("f.bin")), o);
    until(&mut h, 5 * MB as u64).await;
    main.down.store(true, SeqCst);
    mirror.set(|r| r.rate = None);
    let f = finish(h).await.unwrap();
    same(&f, &data);
    assert!(mirror.sent() > 4 * MB as u64);
    assert!(f.fetched < data.len() as u64 * 5 / 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn mirror_works_when_the_main_site_was_never_up() {
    let data = noise(3 * MB, 15);
    let main = Server::start(Rules::new(vec![])).await;
    main.set(|r| r.fail_every = Some((1, 404)));
    let mirror = Server::start(Rules::new(data.clone())).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.mirrors = vec![mirror.url("f.bin")];
    same(
        &finish(download(Job::Get(main.url("f.bin")), o))
            .await
            .unwrap(),
        &data,
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mirror_with_another_file_is_rejected() {
    let data = noise(10 * MB, 16);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    let main = Server::start(r).await;
    let mirror = Server::start(Rules::new(noise(10 * MB, 17))).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.mirrors = vec![mirror.url("f.bin")];
    let h = download(Job::Get(main.url("f.bin")), o);
    let p = h.progress.clone();
    same(&finish(h).await.unwrap(), &data);
    assert!(mirror.sent() < 100_000);
    assert!(
        p.borrow()
            .note
            .as_deref()
            .unwrap_or("")
            .contains("different file")
    );
}

/// The mirror passes the samples and lies afterwards. With a fingerprint the
/// lie is found, and only the mirror's pieces are fetched again.
#[tokio::test(flavor = "multi_thread")]
async fn lying_mirror_is_caught_and_repaired() {
    let data = noise(40 * MB, 18);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let main = Server::start(r.clone()).await;
    r.lie_above = Some(40_000);
    let mirror = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.mirrors = vec![mirror.url("f.bin")];
    o.sha256 = Some(sha(&data));
    let f = finish(download(Job::Get(main.url("f.bin")), o))
        .await
        .unwrap();
    same(&f, &data);
    assert!(
        f.verified && mirror.sent() > 5 * MB as u64,
        "the mirror was never used: {} main {}",
        mirror.sent(),
        main.sent()
    );
    assert!(
        main.sent() < data.len() as u64 * 5 / 4,
        "fetched everything again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mirrors_and_fingerprint_published_by_the_site() {
    use base64::Engine as _;
    use sha2::Digest;
    let data = noise(40 * MB, 19);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let mirror = Server::start(r.clone()).await;
    let b64 = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(&data));
    r.headers = vec![
        (
            "Link".into(),
            format!("<{}>; rel=duplicate", mirror.url("f.bin")),
        ),
        ("Repr-Digest".into(), format!("sha-256=:{b64}:")),
    ];
    let main = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(main.url("f.bin")), opts(d.path())))
        .await
        .unwrap();
    same(&f, &data);
    assert!(f.verified);
    assert!(
        mirror.sent() > 5 * MB as u64,
        "published mirror not used: {} main {}",
        mirror.sent(),
        main.sent()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_fingerprint_is_never_published() {
    let s = Server::start(Rules::new(noise(2 * MB, 20))).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.sha256 = Some("0".repeat(64));
    let e = finish(download(Job::Get(s.url("f.bin")), o))
        .await
        .unwrap_err();
    assert!(matches!(e, Error::HashMismatch { .. }));
    assert!(!d.path().join("f.bin").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_without_resume() {
    let data = noise(3 * MB, 21);
    for (length, kind) in [(true, "length"), (false, "no length")] {
        let mut r = Rules::new(data.clone());
        r.ranges = false;
        r.send_length = length;
        let s = Server::start(r).await;
        let d = tempfile::tempdir().unwrap();
        let h = download(Job::Get(s.url("f.bin")), opts(d.path()));
        let p = h.progress.clone();
        let f = finish(h).await.unwrap_or_else(|e| panic!("{kind}: {e}"));
        same(&f, &data);
        assert!(!p.borrow().can_resume);
        assert_eq!(leftovers(d.path()), ["f.bin"]);
    }
    // A short answer must be an error, not a short file.
    let mut r = Rules::new(data);
    r.ranges = false;
    r.cut_after = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let e = finish(download(Job::Get(s.url("f.bin")), opts(d.path())))
        .await
        .unwrap_err();
    assert!(matches!(e, Error::BadServer(_)));
    assert!(leftovers(d.path()).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn empty_and_tiny_files() {
    for n in [0, 1, 1000, 256 * 1024, 256 * 1024 + 1] {
        let data = noise(n, 22);
        let s = Server::start(Rules::new(data.clone())).await;
        let d = tempfile::tempdir().unwrap();
        let f = finish(download(Job::Get(s.url("f.bin")), opts(d.path()))).await;
        same(&f.unwrap_or_else(|e| panic!("{n}: {e}")), &data);
        assert_eq!(leftovers(d.path()), ["f.bin"], "{n}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_name_stays_in_the_folder() {
    let mut r = Rules::new(noise(1000, 23));
    r.headers = vec![(
        "Content-Disposition".into(),
        r#"attachment; filename="../../../evil.sh""#.into(),
    )];
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(s.url("x")), opts(d.path())))
        .await
        .unwrap();
    assert_eq!(f.path, d.path().join("evil.sh"));
}

#[tokio::test(flavor = "multi_thread")]
async fn arabic_names_survive() {
    let mut r = Rules::new(noise(1000, 24));
    r.headers = vec![(
        "Content-Disposition".into(),
        "attachment; filename=\"تقرير.pdf\"".into(),
    )];
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let f = finish(download(Job::Get(s.url("x")), opts(d.path())))
        .await
        .unwrap();
    assert_eq!(f.path.file_name().unwrap().to_str().unwrap(), "تقرير.pdf");
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_files_are_never_overwritten() {
    let s = Server::start(Rules::new(noise(1000, 25))).await;
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("f.tar.gz"), "precious").unwrap();
    let f = finish(download(Job::Get(s.url("f.tar.gz")), opts(d.path())))
        .await
        .unwrap();
    assert_eq!(f.path, d.path().join("f (1).tar.gz"));
    assert_eq!(
        std::fs::read(d.path().join("f.tar.gz")).unwrap(),
        b"precious"
    );
}

/// Cookies must not travel to a redirect target or to a mirror.
/// Two files with the same name, from two places, at the same moment.
#[tokio::test(flavor = "multi_thread")]
async fn one_name_for_two_at_once() {
    for ranges in [true, false] {
        let (a, b) = (noise(5 * MB, 71), noise(5 * MB + 9, 72));
        let rules = |data: &Vec<u8>| Rules {
            ranges,
            ..Rules::new(data.clone())
        };
        let one = Server::start(rules(&a)).await;
        let two = Server::start(rules(&b)).await;
        for _ in 0..8 {
            let d = tempfile::tempdir().unwrap();
            let go = |s: &Server| download(Job::Get(s.url("same.bin")), opts(d.path()));
            let (x, y) = (go(&one), go(&two));
            let (x, y) = tokio::join!(finish(x), finish(y));
            same(&x.unwrap(), &a);
            same(&y.unwrap(), &b);
            assert_eq!(leftovers(d.path()), ["same (1).bin", "same.bin"]);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cookies_stay_at_home() {
    let data = noise(9 * MB, 26);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    r.cut_after = Some(900_000);
    let cdn = Server::start(r.clone()).await;
    let mirror = Server::start(r.clone()).await;
    r.redirect = Some(cdn.url("f.bin"));
    let home = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.session.headers = vec![
        ("Cookie".into(), "secret=1".into()),
        ("X-Api-Key".into(), "secret".into()),
    ];
    o.mirrors = vec![mirror.url("f.bin")];
    let mut h = download(Job::Get(home.url("f.bin")), o.clone());
    until(&mut h, 4 * MB as u64).await;
    h.pause();
    let _ = finish(h).await;
    same(
        &finish(download(Job::Get(home.url("f.bin")), o))
            .await
            .unwrap(),
        &data,
    );
    assert!(
        home.heads
            .lock()
            .unwrap()
            .iter()
            .all(|h| h.contains("secret=1"))
    );
    for s in [&cdn, &mirror] {
        let heads = s.heads.lock().unwrap();
        assert!(!heads.is_empty() && heads.iter().all(|h| !h.contains("secret")));
    }
    // Nothing secret on disk either.
    let mut h = download(
        Job::Get(home.url("g.bin")),
        Options {
            session: Default::default(),
            ..opts(d.path())
        },
    );
    until(&mut h, MB as u64).await;
    h.pause();
    let _ = finish(h).await;
    let j = leftovers(d.path())
        .into_iter()
        .find(|n| n.ends_with(".thrust"))
        .unwrap();
    let j = std::fs::read_to_string(d.path().join(j)).unwrap();
    assert!(!j.contains("secret"));
}

/// Asked for the plain file, the server packs it anyway. Saving that under the
/// plain name would be a wrong file.
#[tokio::test(flavor = "multi_thread")]
async fn packed_answers_are_not_saved_as_the_file() {
    let data = noise(MB, 32);
    for ranges in [true, false] {
        let mut r = Rules::new(data.clone());
        r.ranges = ranges;
        r.headers = vec![("Content-Encoding".into(), "gzip".into())];
        let s = Server::start(r).await;
        let d = tempfile::tempdir().unwrap();
        let e = finish(download(Job::Get(s.url("table.csv")), opts(d.path()))).await;
        assert!(matches!(e, Err(Error::BadServer(_))), "{e:?}");
        assert!(leftovers(d.path()).is_empty());
        // A .tar.gz is packed by nature; the header is only a common mistake.
        let f = finish(download(Job::Get(s.url("a.tar.gz")), opts(d.path()))).await;
        same(&f.unwrap(), &data);
    }
}

/// The first answer was plain, a later one is packed: its bytes are not the file's.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_begins_to_pack_in_the_middle() {
    let data = noise(24 * MB, 33);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB);
    r.cut_after = Some(MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("table.csv")), opts(d.path()));
    until(&mut h, MB as u64).await;
    let other = noise(24 * MB, 34);
    s.set(|r| {
        r.headers = vec![("Content-Encoding".into(), "br".into())];
        r.data = std::sync::Arc::new(other);
    });
    tokio::time::sleep(Duration::from_millis(2500)).await;
    s.set(|r| {
        r.headers.clear();
        r.data = std::sync::Arc::new(data.clone());
        (r.rate, r.cut_after) = (None, None);
    });
    same(&finish(h).await.unwrap(), &data);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_can_be_sorted_into_folders() {
    let data = noise(3 * MB, 33);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.folder_for = Some(|n| n.ends_with(".mkv").then(|| "../Video".into()));
    let mut h = download(Job::Get(s.url("film.mkv")), o.clone());
    until(&mut h, MB as u64).await;
    let path = h.progress.borrow().path.clone().unwrap();
    assert_eq!(path.parent().unwrap().parent().unwrap(), d.path());
    h.pause();
    let _ = finish(h).await;
    let job = Job::Resume {
        file: path.clone(),
        new_link: None,
    };
    let f = finish(download(job, o.clone())).await.unwrap();
    same(&f, &data);
    assert_eq!(f.path, path);
    let f = finish(download(Job::Get(s.url("other.zip")), o.clone())).await;
    assert_eq!(f.unwrap().path.parent().unwrap(), d.path());
    // A kind with a folder of its own goes there instead.
    let home = d.path().join("my/films");
    o.homes.kind = o.folder_for;
    o.homes.at.insert("../Video".into(), home.clone());
    let f = finish(download(Job::Get(s.url("film.mkv")), o)).await;
    assert_eq!(f.unwrap().path, home.join("film.mkv"));
}

/// Another folder was chosen while it was running.
#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_after_moving() {
    let data = noise(8 * MB, 43);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut h = download(Job::Get(s.url("a.zip")), opts(d.path()));
    until(&mut h, 3 * MB as u64).await;
    let from = h.progress.borrow().path.clone().unwrap();
    h.pause();
    let _ = finish(h).await;
    let to = thrust::storage::relocate(&from, &d.path().join("there/b.zip")).unwrap();
    let job = Job::Resume {
        file: to.clone(),
        new_link: None,
    };
    let f = finish(download(job, opts(d.path()))).await.unwrap();
    same(&f, &data);
    assert!(f.path == to && f.fetched < 7 * MB as u64, "{}", f.fetched);
    let files = |p: &std::path::Path| std::fs::read_dir(p).unwrap().count();
    // Only the new folder, and in it only the file.
    assert_eq!((files(d.path()), files(to.parent().unwrap())), (1, 1));
}

/// What every connection does is shown, and one download can have a limit of
/// its own below the one for all.
#[tokio::test(flavor = "multi_thread")]
async fn connections_are_shown_and_a_limit_of_its_own() {
    let data = noise(12 * MB, 41);
    let s = Server::start(Rules::new(data.clone())).await;
    let d = tempfile::tempdir().unwrap();
    let all = Arc::new(Limiter::new(None));
    let own = Arc::new(Limiter::below(all.clone(), Some(MB as u64)));
    let mut o = opts(d.path());
    o.limiter = Some(own.clone());
    let a = download(Job::Get(s.url("a.bin")), o.clone());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let p = a.progress.borrow().clone();
    assert!(
        (MB as u64..5 * MB as u64).contains(&p.received),
        "{}",
        p.received
    );
    assert!(!p.lanes.is_empty());
    for l in &p.lanes {
        assert!(
            l.from <= l.at && l.at <= l.to && l.to <= 12 * MB as u64,
            "{l:?}"
        );
    }
    assert!(p.lanes.iter().any(|l| l.host.is_some()));
    // The limit for all holds for this one too.
    own.set(None);
    all.set(Some(MB as u64));
    let before = a.progress.borrow().received;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = a.progress.borrow().received;
    assert!(now - before < 5 * MB as u64, "{}", now - before);
    all.set(None);
    same(&finish(a).await.unwrap(), &data);
}

/// One dead connection must not hold the whole download at 99%.
#[tokio::test(flavor = "multi_thread")]
async fn no_waiting_at_99_percent() {
    let data = noise(8 * MB, 27);
    let mut r = Rules::new(data.clone());
    r.hang = vec![2, 3];
    r.rate = Some(4 * MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.silence_timeout = Duration::from_secs(60); // recovery must not rely on this
    let t = Instant::now();
    same(
        &finish(download(Job::Get(s.url("f.bin")), o)).await.unwrap(),
        &data,
    );
    assert!(t.elapsed() < Duration::from_secs(12), "{:?}", t.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn speed_limit_is_kept() {
    let data = noise(4 * MB, 28);
    let s = Server::start(Rules::new(data.clone())).await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.limit = Some(MB as u64);
    let t = Instant::now();
    same(
        &finish(download(Job::Get(s.url("f.bin")), o)).await.unwrap(),
        &data,
    );
    let t = t.elapsed().as_secs_f64();
    assert!((3.0..6.5).contains(&t), "{t}");
}

/// A window has one speed limit for everything, and it can change at any time.
#[tokio::test(flavor = "multi_thread")]
async fn one_limit_for_all_downloads_that_can_change() {
    let data = noise(4 * MB, 31);
    let s = Server::start(Rules::new(data.clone())).await;
    let d = tempfile::tempdir().unwrap();
    let limiter = Arc::new(Limiter::new(Some(MB as u64)));
    let mut o = opts(d.path());
    o.limiter = Some(limiter.clone());
    let t = Instant::now();
    let a = download(Job::Get(s.url("a.bin")), o.clone());
    let b = download(Job::Get(s.url("b.bin")), o);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let so_far = a.progress.borrow().received + b.progress.borrow().received;
    assert!(
        (MB as u64..5 * MB as u64).contains(&so_far),
        "together they must keep 1 MB/s, got {so_far} in 3 s"
    );
    limiter.set(None);
    same(&finish(a).await.unwrap(), &data);
    same(&finish(b).await.unwrap(), &data);
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn more_connections_only_where_they_help() {
    let data = noise(24 * MB, 29);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 3);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    same(
        &finish(download(Job::Get(s.url("f.bin")), opts(d.path())))
            .await
            .unwrap(),
        &data,
    );
    let peak = s.peak.load(SeqCst);
    assert!((6..=9).contains(&peak), "peak {peak}");
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_errors_for_bad_links() {
    let d = tempfile::tempdir().unwrap();
    for (link, code) in [
        ("hello", "invalid_url"),
        ("ftp://x/y", "invalid_url"),
        ("magnet:?xt=1", "bad_torrent"),
    ] {
        let e = finish(download(Job::Get(link.into()), opts(d.path())))
            .await
            .unwrap_err();
        assert_eq!(e.code(), code);
    }
    let s = Server::start(Rules::new(vec![1])).await;
    for (status, code) in [
        (404, "not_found"),
        (401, "login_required"),
        (403, "refused"),
    ] {
        s.set(|r| r.fail_every = Some((1, status)));
        let e = finish(download(Job::Get(s.url("f")), opts(d.path())))
            .await
            .unwrap_err();
        assert_eq!(e.code(), code);
    }
    let loops = Server::start(Rules::new(vec![1])).await;
    let to = loops.url("again");
    loops.set(|r| r.redirect = Some(to));
    let e = finish(download(Job::Get(loops.url("f")), opts(d.path())))
        .await
        .unwrap_err();
    assert_eq!(e.code(), "bad_server");
}

/// Everything at once: cuts, errors, hangs, slow connections, random pauses.
#[tokio::test(flavor = "multi_thread")]
async fn total_chaos() {
    // THRUST_SEEDS=40 cargo test total_chaos   runs a longer soak.
    let seeds = std::env::var("THRUST_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    // Each seed has its own server and folder, so a few can run side by side.
    let room = Arc::new(tokio::sync::Semaphore::new(6));
    let mut all = tokio::task::JoinSet::new();
    for seed in 0..seeds {
        let room = room.clone();
        all.spawn(async move {
            let _turn = room.acquire().await.unwrap();
            chaos(seed).await;
        });
    }
    while let Some(r) = all.join_next().await {
        r.unwrap();
    }
}

async fn chaos(seed: u64) {
    let data = noise(6 * MB + seed as usize * 77_777, 100 + seed);
    let mut r = Rules::new(data.clone());
    r.cut_after = Some(200_000 + seed as usize * 90_000);
    r.fail_every = Some((3 + seed % 4, if seed.is_multiple_of(2) { 500 } else { 502 }));
    r.hang = vec![4 + seed, 9];
    r.rotating_etag = seed.is_multiple_of(3);
    r.uses_per_token = Some(2 + seed % 5);
    r.rate = Some(3 * MB);
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let mut rounds = 0;
    let f = loop {
        rounds += 1;
        assert!(rounds < 30, "seed {seed}: no end");
        let mut o = opts(d.path());
        o.silence_timeout = Duration::from_secs(2);
        o.longest_pause = Duration::from_millis(600);
        let h = download(Job::Get(s.url("link")), o);
        let stop = h.stopper();
        if rounds < 4 {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(400 + 150 * (seed % 5))).await;
                stop.cancel();
            });
        }
        match finish(h).await {
            Ok(f) => break f,
            Err(Error::Cancelled) => {}
            Err(e) => panic!("seed {seed}: {e}"),
        }
    };
    same(&f, &data);
    assert_eq!(leftovers(d.path()).len(), 1, "seed {seed}");
}

/// A player reads the end first, then from the beginning, while it downloads.
#[tokio::test(flavor = "multi_thread")]
async fn playing_while_it_downloads() {
    use std::io::{Read, Write};
    let data = noise(24 * MB, 77);
    let mut r = Rules::new(data.clone());
    r.rate = Some(MB / 2); // each connection
    let s = Server::start(r).await;
    let d = tempfile::tempdir().unwrap();
    let h = download(Job::Get(s.url("film.mp4")), opts(d.path()));
    let mut rx = h.progress.clone();
    let p = rx.wait_for(|p| p.view.is_some()).await.unwrap().clone();
    let t = Arc::new(thrust::play::Theatre::new().unwrap());
    tokio::spawn(t.clone().serve());
    let size = data.len() as u64;
    let url = t.open(
        "1",
        "film.mp4",
        size,
        thrust::play::From::Web(p.view.unwrap()),
    );
    let part = move |from: u64, to: u64| {
        let url = url.clone();
        tokio::task::spawn_blocking(move || {
            let rest = url.strip_prefix("http://").unwrap();
            let (host, path) = rest.split_once('/').unwrap();
            let mut c = std::net::TcpStream::connect(host).unwrap();
            let last = to - 1;
            write!(
                c,
                "GET /{path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes={from}-{last}\r\n\r\n"
            )
            .unwrap();
            let mut head = vec![];
            let mut one = [0u8];
            while !head.ends_with(b"\r\n\r\n") {
                c.read_exact(&mut one).unwrap();
                head.push(one[0]);
            }
            let mut got = vec![0; (to - from) as usize];
            c.read_exact(&mut got).unwrap();
            got
        })
    };
    let at = std::time::Instant::now();
    let end = part(size - 300_000, size).await.unwrap();
    assert!(end == data[data.len() - 300_000..]);
    assert!(at.elapsed() < Duration::from_secs(4), "{:?}", at.elapsed());
    let first = part(0, 3 * MB as u64).await.unwrap();
    assert!(first == data[..3 * MB]);
    let got = rx.borrow().received;
    assert!(got < size * 3 / 4, "it waited for nearly everything: {got}");
    // The file gets its final name in the middle of the film.
    let rest = part(3 * MB as u64, size);
    let f = finish(h).await.unwrap();
    t.change("1", thrust::play::From::File(f.path.clone()));
    assert!(rest.await.unwrap() == data[3 * MB..]);
    same(&f, &data);
}
