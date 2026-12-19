//! Real torrents between two programs on this computer. Nothing here talks to
//! the internet: no trackers, no search for people, only 127.0.0.1.

use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thrust::torrent::{Setup, hash_of};
use thrust::{
    Error, Handle, Job, Limiter, Options, Phase, ShareJob, TorrentJob, Torrents, download,
};

fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut v = Vec::with_capacity(n + 8);
    while v.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(n);
    v
}

/// Somebody who has the files, with another program.
struct Seeder {
    session: Arc<Session>,
    link: String,
    bytes: Vec<u8>,
    _dir: tempfile::TempDir,
}

const FILES: [(&str, usize); 5] = [
    ("one.bin", 700_000),
    ("sub/two.bin", 1_300_000),
    ("sub/empty.txt", 0),
    ("sub/three.bin", 50_000),
    ("zero.bin", 400_000),
];

async fn session(dir: &Path, upload: Option<u32>) -> Arc<Session> {
    let mut o = SessionOptions {
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions {
            listen_addr: "127.0.0.1:0".parse().unwrap(),
            ipv4_only: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    o.ratelimits.upload_bps = upload.and_then(NonZeroU32::new);
    Session::new_with_opts(dir.into(), o).await.unwrap()
}

/// `files`: one name without a folder makes a torrent of a single file.
async fn seeder(files: &[(&str, usize)], single: bool, upload: Option<u32>) -> Seeder {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Holiday");
    for (i, (name, n)) in files.iter().enumerate() {
        let p = root.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, noise(i as u64 + 1, *n)).unwrap();
    }
    let what = if single { root.join(files[0].0) } else { root };
    let s = session(dir.path(), upload).await;
    let o = CreateTorrentOptions {
        piece_length: Some(64 * 1024),
        ..Default::default()
    };
    let (t, h) = s.create_and_serve_torrent(&what, o).await.unwrap();
    h.wait_until_completed().await.unwrap();
    let link = format!(
        "magnet:?xt=urn:btih:{}&dn=Holiday&x.pe={}",
        t.info_hash().as_string(),
        s.listen_addr().unwrap()
    );
    Seeder {
        session: s,
        link,
        bytes: t.as_bytes().unwrap().to_vec(),
        _dir: dir,
    }
}

struct Here {
    all: Arc<Torrents>,
    dir: tempfile::TempDir,
}

fn here() -> Here {
    let dir = tempfile::tempdir().unwrap();
    let all = Arc::new(torrents(dir.path()));
    Here { all, dir }
}

fn torrents(dir: &Path) -> Torrents {
    let alone = Setup {
        alone: true,
        ..Default::default()
    };
    Torrents::new(dir.join("home"), alone)
}

impl Here {
    fn out(&self) -> PathBuf {
        self.dir.path().join("out")
    }
    fn opts(&self) -> Options {
        Options {
            dir: self.out(),
            torrents: Some(self.all.clone()),
            ..Default::default()
        }
    }
    fn get(&self, link: &str, only: Option<Vec<usize>>) -> Handle {
        self.go(TorrentJob {
            link: link.into(),
            only,
            ..Default::default()
        })
    }
    fn go(&self, j: TorrentJob) -> Handle {
        download(Job::Torrent(j), self.opts())
    }
}

async fn wait(h: Handle) -> thrust::Result<thrust::Finished> {
    tokio::time::timeout(Duration::from_secs(40), h.wait())
        .await
        .expect("took too long")
}

async fn until(h: &Handle, f: impl Fn(&thrust::Progress) -> bool) -> thrust::Progress {
    let mut rx = h.progress.clone();
    let r = tokio::time::timeout(Duration::from_secs(30), rx.wait_for(|p| f(p))).await;
    r.expect("took too long").expect("ended").clone()
}

fn same(root: &Path, files: &[(&str, usize)]) {
    for (i, (name, n)) in files.iter().enumerate() {
        let got = std::fs::read(root.join(name)).unwrap();
        assert!(got == noise(i as u64 + 1, *n), "{name} is wrong");
    }
}

/// Every file below a folder, sorted.
fn all_in(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
                out.push(rel.replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_magnet_link_with_many_files() {
    let s = seeder(&FILES, false, None).await;
    let h = here();
    // A folder of the person with the same name must stay as it is.
    std::fs::create_dir_all(h.out().join("Holiday")).unwrap();
    std::fs::write(h.out().join("Holiday/one.bin"), "mine").unwrap();
    let get = h.get(&s.link, None);
    let p = until(&get, |p| p.path.is_some()).await;
    assert_eq!((p.files.len(), p.name.as_str()), (5, "Holiday (1)"));
    let f = wait(get).await.unwrap();
    assert!(f.verified && f.size == 2_450_000);
    assert_eq!(f.path, h.out().join("Holiday (1)"));
    same(&f.path, &FILES);
    assert_eq!(
        std::fs::read(h.out().join("Holiday/one.bin")).unwrap(),
        b"mine"
    );
    assert_eq!(all_in(&h.out()).len(), 6, "{:?}", all_in(&h.out()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_file_from_a_torrent_file() {
    let files = [("film.mkv", 900_000)];
    let s = seeder(&files, true, None).await;
    let h = here();
    let link = h.all.adopt(&s.bytes, None).unwrap();
    assert_eq!(hash_of(&link), hash_of(&s.link));
    assert!(link.contains("dn=film%2Emkv"), "{link}");
    // The peer is only known from the magnet link here.
    let get = h.get(&s.link, None);
    let f = wait(get).await.unwrap();
    assert_eq!(f.path, h.out().join("film.mkv"));
    assert!(!h.all.online().await, "nothing left to do there");
    same(&h.out(), &files);
    assert_eq!(all_in(&h.out()), ["film.mkv"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_chosen_files() {
    let s = seeder(&FILES, false, None).await;
    let h = here();
    // By name: the order inside a torrent is not ours.
    let t = h.all.adopt(&s.bytes, None).map(|_| ()).is_ok();
    assert!(t);
    let first = h.get(&s.link, Some(vec![0]));
    let p = until(&first, |p| !p.files.is_empty()).await;
    let name = p.files[0].path.clone();
    let f = wait(first).await.unwrap();
    assert_eq!(all_in(&h.out()), [format!("Holiday/{name}")]);
    assert_eq!(f.size, p.files[0].size);

    // More of it later: what is here is not fetched again.
    let more = h.go(TorrentJob {
        link: s.link.clone(),
        target: Some(f.path.clone()),
        only: None,
        more: true,
    });
    let g = wait(more).await.unwrap();
    assert_eq!((g.path.clone(), g.size), (f.path, 2_450_000));
    same(&g.path, &FILES);
    assert!(g.fetched <= g.size - f.size + 70_000, "{}", g.fetched);
    assert_eq!(all_in(&h.out()).len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn choosing_while_it_runs() {
    let s = seeder(&FILES, false, Some(900_000)).await;
    let h = here();
    let get = h.get(&s.link, None);
    let p = until(&get, |p| p.received > 100_000).await;
    let at = |n: &str| p.files.iter().position(|f| f.path == n).unwrap();
    let (one, three) = (at("one.bin"), at("sub/three.bin"));
    h.all.choose(&hash_of(&s.link).unwrap(), &[one, three]);
    let f = wait(get).await.unwrap();
    assert_eq!(f.size, 750_000);
    let got = all_in(&h.out());
    assert_eq!(got, ["Holiday/one.bin", "Holiday/sub/three.bin"]);
    assert!(std::fs::read(f.path.join("one.bin")).unwrap() == noise(1, 700_000));
    assert!(std::fs::read(f.path.join("sub/three.bin")).unwrap() == noise(4, 50_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_continue_and_a_restart_of_the_program() {
    let s = seeder(&FILES, false, Some(800_000)).await;
    let mut h = here();
    let get = h.get(&s.link, None);
    let p = until(&get, |p| p.received > 300_000).await;
    get.pause();
    assert_eq!(wait(get).await, Err(Error::Cancelled));
    assert!(h.all.online().await, "it can go on at once");
    // While unfinished nothing carries the final name.
    assert!(!h.out().join("Holiday").exists() && h.out().join("Holiday.part").exists());

    let again = |target: &Path| TorrentJob {
        link: s.link.clone(),
        target: Some(target.into()),
        ..Default::default()
    };
    let target = p.path.unwrap();
    let get = h.go(again(&target));
    let q = until(&get, |q| {
        q.phase == Phase::Downloading && q.received > 900_000
    })
    .await;
    assert!(q.resumed_from >= 300_000, "{}", q.resumed_from);
    get.pause();
    assert_eq!(wait(get).await, Err(Error::Cancelled));

    // A new start. Somebody damaged a piece that was complete.
    h.all = Arc::new(torrents(h.dir.path()));
    let hurt = h.out().join("Holiday.part/one.bin");
    let mut b = std::fs::read(&hurt).unwrap();
    let at = b.iter().position(|x| *x != 0).unwrap() + 100;
    for x in &mut b[at..at + 50] {
        *x ^= 0xFF;
    }
    std::fs::write(&hurt, b).unwrap();
    let get = h.go(again(&target));
    let q = until(&get, |q| q.phase == Phase::Downloading).await;
    assert!(q.resumed_from >= 700_000, "{}", q.resumed_from);
    let f = wait(get).await.unwrap();
    same(&f.path, &FILES);
    assert_eq!(all_in(&h.out()).len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_name_it_still_continues() {
    let s = seeder(&FILES, false, Some(800_000)).await;
    let mut h = here();
    let get = h.get(&s.link, None);
    until(&get, |p| p.received > 300_000).await;
    get.pause();
    let _ = wait(get).await;
    h.all = Arc::new(torrents(h.dir.path()));
    let f = wait(h.get(&s.link, None)).await.unwrap();
    assert_eq!(f.path, h.out().join("Holiday"));
    same(&f.path, &FILES);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_has_it() {
    let h = here();
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr: SocketAddr = nobody.local_addr().unwrap();
    drop(nobody);
    let link = format!(
        "magnet:?xt=urn:btih:{}&dn=Rare&x.pe={addr}",
        "ab".repeat(20)
    );
    let get = h.get(&link, None);
    let p = until(&get, |p| p.phase == Phase::Searching).await;
    assert_eq!(p.name, "Rare");
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The same torrent twice at once would be two writers.
    let twice = wait(h.get(&link, None)).await;
    assert_eq!(twice, Err(Error::AlreadyRunning));
    let asked = Instant::now();
    get.pause();
    assert_eq!(wait(get).await, Err(Error::Cancelled));
    assert!(asked.elapsed() < Duration::from_secs(2));
    assert!(all_in(&h.out()).is_empty());

    let bad = wait(h.get("magnet:?xt=urn:btih:12", None)).await;
    assert!(matches!(bad, Err(Error::BadTorrent(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_speed_limit_for_everything() {
    let files = [("film.mkv", 3_000_000)];
    let s = seeder(&files, true, None).await;
    let h = here();
    let o = Options {
        limiter: Some(Arc::new(Limiter::new(Some(1_000_000)))),
        ..h.opts()
    };
    let started = Instant::now();
    let job = TorrentJob {
        link: s.link.clone(),
        ..Default::default()
    };
    wait(download(Job::Torrent(job), o)).await.unwrap();
    // One second's worth may come at once.
    let t = started.elapsed().as_secs_f64();
    assert!((1.5..8.0).contains(&t), "{t}");
}

#[tokio::test(flavor = "multi_thread")]
async fn sharing_gives_and_never_writes() {
    let s = seeder(&FILES, false, None).await;
    let h = here();
    let f = wait(h.get(&s.link, None)).await.unwrap();
    drop(s.session);
    let share = |until: Option<u64>| {
        let j = ShareJob {
            link: s.link.clone(),
            path: f.path.clone(),
            only: None,
            until,
        };
        download(Job::Share(j), h.opts())
    };
    // Somebody who lets us connect to them, and has nothing yet.
    let dir = tempfile::tempdir().unwrap();
    let other = session(dir.path(), None).await;
    let add = AddTorrentOptions {
        output_folder: Some(dir.path().join("got").to_string_lossy().into_owned()),
        ..Default::default()
    };
    let theirs = other
        .add_torrent(AddTorrent::from_bytes(s.bytes.clone()), Some(add))
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    let to = |j: &str| {
        j.replace(
            &j[j.find("x.pe=").unwrap()..],
            &format!("x.pe={}", other.listen_addr().unwrap()),
        )
    };
    let give = download(
        Job::Share(ShareJob {
            link: to(&s.link),
            path: f.path.clone(),
            only: None,
            until: Some(2_000_000),
        }),
        h.opts(),
    );
    let done = wait(give).await.unwrap();
    assert_eq!(done.path, f.path);
    drop(theirs);
    same(&f.path, &FILES);

    // Told to stop, it stops.
    let give = share(None);
    until(&give, |p| p.phase == Phase::Sharing).await;
    give.pause();
    assert_eq!(wait(give).await, Err(Error::Cancelled));

    // A file the person changed is not shared and not repaired.
    std::fs::write(f.path.join("one.bin"), "my own text").unwrap();
    assert_eq!(wait(share(None)).await, Err(Error::FileChanged));
    assert_eq!(
        std::fs::read(f.path.join("one.bin")).unwrap(),
        b"my own text"
    );

    // Forgotten: nothing of it stays in Thrust's own folder.
    h.all.forget(&hash_of(&s.link).unwrap()).await;
    let left = all_in(&h.dir.path().join("home"));
    assert!(left.is_empty(), "{left:?}");
    assert!(f.path.join("zero.bin").exists());
}

// ------------------------------------------------------------- web servers

/// A plain web server for what is in `files`; counts the answers.
struct Web {
    at: String,
    files: Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>>,
    most: Arc<std::sync::atomic::AtomicUsize>,
}

async fn web(ranges: bool) -> Web {
    use std::sync::atomic::Ordering::SeqCst;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let w = Web {
        at: format!("http://{}", l.local_addr().unwrap()),
        files: Default::default(),
        most: Default::default(),
    };
    let (files, most) = (w.files.clone(), w.most.clone());
    let open = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (mut c, _) = l.accept().await.unwrap();
            let (files, most, open) = (files.clone(), most.clone(), open.clone());
            tokio::spawn(async move {
                most.fetch_max(open.fetch_add(1, SeqCst) + 1, SeqCst);
                let (r, mut w) = c.split();
                let mut lines = BufReader::new(r).lines();
                'next: loop {
                    let Ok(Some(first)) = lines.next_line().await else {
                        break;
                    };
                    let mut range = None;
                    loop {
                        let Ok(Some(h)) = lines.next_line().await else {
                            break 'next;
                        };
                        if h.is_empty() {
                            break;
                        }
                        if let Some(v) = h.to_lowercase().strip_prefix("range: bytes=") {
                            let (a, b) = v.split_once('-').unwrap();
                            range = Some((a.parse().unwrap(), b.parse::<usize>().ok()));
                        }
                    }
                    let path = first.split(' ').nth(1).unwrap();
                    let body = files.lock().unwrap().get(path).cloned();
                    let (head, body) = match (body, range.filter(|_| ranges)) {
                        (None, _) => ("404 Not Found\r\n".to_string(), vec![]),
                        (Some(b), _) if b.starts_with(b"magnet:") => {
                            let to = String::from_utf8(b).unwrap();
                            (format!("302 Found\r\nLocation: {to}\r\n"), vec![])
                        }
                        (Some(b), Some((x, y))) => {
                            let n = b.len();
                            let y = y.unwrap_or(n - 1);
                            let h = format!("206 Partial\r\nContent-Range: bytes {x}-{y}/{n}\r\n");
                            (h, b[x..=y].to_vec())
                        }
                        (Some(b), None) => ("200 OK\r\n".to_string(), b),
                    };
                    let head = format!("HTTP/1.1 {head}Content-Length: {}\r\n\r\n", body.len());
                    if w.write_all(head.as_bytes()).await.is_err()
                        || w.write_all(&body).await.is_err()
                    {
                        break;
                    }
                }
                open.fetch_sub(1, SeqCst);
            });
        }
    });
    w
}

impl Web {
    /// The torrent of a seeder who is gone; only this server has the files.
    /// Gives a magnet link that says where the torrent file lies.
    async fn takes_over(&self, s: Seeder, files: &[(&str, usize)]) -> String {
        let mut t = s.bytes.clone();
        assert_eq!(t.pop(), Some(b'e'));
        let server = format!("{}/d/", self.at);
        t.extend(format!("8:url-list{}:{server}e", server.len()).bytes());
        let mut all = self.files.lock().unwrap();
        for (i, (name, n)) in files.iter().enumerate() {
            all.insert(format!("/d/Holiday/{name}"), noise(i as u64 + 1, *n));
        }
        all.insert("/t.torrent".into(), t);
        s.session.cancellation_token().cancel();
        let hash = hash_of(&s.link).unwrap();
        thrust::torrent::magnet(&hash, "Holiday", &format!("{}/t.torrent", self.at)).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_web_server_has_it() {
    for ranges in [true, false] {
        let w = web(ranges).await;
        let link = w
            .takes_over(seeder(&FILES, false, None).await, &FILES)
            .await;
        let h = here();
        let get = h.get(&link, None);
        let seen = until(&get, |p| {
            p.phase == Phase::Downloading || p.phase == Phase::Done
        })
        .await;
        assert!(seen.web || seen.phase == Phase::Done);
        assert_eq!(seen.connections, 0, "a web server is not a person");
        let f = wait(get).await.unwrap();
        same(&f.path, &FILES);
        assert_eq!(all_in(&h.out()).len(), 5);
        let most = w.most.load(std::sync::atomic::Ordering::SeqCst);
        assert!(most <= 8, "{most} connections at once");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_on_the_web_server() {
    let w = web(true).await;
    let link = w
        .takes_over(seeder(&FILES, false, None).await, &FILES)
        .await;
    // The same length, other bytes; only the fingerprint can tell.
    let name = "/d/Holiday/one.bin";
    w.files
        .lock()
        .unwrap()
        .insert(name.into(), noise(99, 700_000));
    let h = here();
    let get = h.get(&link, None);
    let p = until(&get, |p| !p.lost.is_empty()).await;
    let one = p.files.iter().position(|f| f.path == "one.bin").unwrap();
    assert!(p.lost.contains(&one), "{:?}", p.lost);
    // Nobody can complete it. Without the lost files the rest is fine.
    let rest: Vec<usize> = (0..5).filter(|i| !p.lost.contains(i)).collect();
    h.all.choose(&hash_of(&link).unwrap(), &rest);
    let f = wait(get).await.unwrap();
    let got = all_in(&f.path);
    assert!(
        got.len() == rest.len() && !got.contains(&"one.bin".to_string()),
        "{got:?}"
    );
    for (i, (name, n)) in FILES.iter().enumerate() {
        if got.contains(&name.to_string()) {
            assert!(std::fs::read(f.path.join(name)).unwrap() == noise(i as u64 + 1, *n));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_leads_to_a_magnet_link() {
    let w = web(true).await;
    let link = format!("magnet:?xt=urn:btih:{}", "ab".repeat(20));
    w.files
        .lock()
        .unwrap()
        .insert("/get".into(), link.clone().into_bytes());
    let h = here();
    let r = wait(download(Job::Get(format!("{}/get", w.at)), h.opts())).await;
    assert_eq!(r, Err(Error::IsMagnet(link)));
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_a_file_of_a_torrent() {
    use thrust::play::{From, Theatre};
    let files = [("a.bin", 3_000_000), ("film.mkv", 6_000_000)];
    let s = seeder(&files, false, Some(2_000_000)).await;
    let h = here();
    let get = h.get(&s.link, None);
    let p = until(&get, |p| p.phase == Phase::Downloading).await;
    let film = p.files.iter().position(|f| f.path == "film.mkv").unwrap();
    let t = Arc::new(Theatre::new().unwrap());
    let hash = hash_of(&s.link).unwrap();
    t.open(
        "f",
        "film.mkv",
        6_000_000,
        From::Torrent(h.all.clone(), hash, film),
    );
    let whole = tokio::spawn({
        let t = t.clone();
        async move { t.whole("f", 10_000_000).await.unwrap() }
    });
    let f = wait(get).await.unwrap();
    t.change("f", From::File(f.path.join("film.mkv")));
    assert!(whole.await.unwrap() == noise(2, 6_000_000));
    assert!(
        t.whole("f", 100).await.is_err(),
        "too long for a small file"
    );
}

/// A torrent called "Holiday" like all others here, but with a film of its own.
async fn namesake(seed: u64) -> Seeder {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Holiday");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("film.bin"), noise(seed, 1_500_000)).unwrap();
    let s = session(dir.path(), Some(1_500_000)).await;
    let o = CreateTorrentOptions {
        piece_length: Some(64 * 1024),
        ..Default::default()
    };
    let (t, h) = s.create_and_serve_torrent(&root, o).await.unwrap();
    h.wait_until_completed().await.unwrap();
    let hash = t.info_hash().as_string();
    let at = s.listen_addr().unwrap();
    Seeder {
        session: s,
        link: format!("magnet:?xt=urn:btih:{hash}&dn=Holiday&x.pe={at}"),
        bytes: t.as_bytes().unwrap().to_vec(),
        _dir: dir,
    }
}

/// Both once wrote into one folder, and one of them was "complete" with wrong bytes.
#[tokio::test(flavor = "multi_thread")]
async fn two_torrents_with_one_name_at_once() {
    let (a, b) = tokio::join!(namesake(71), namesake(72));
    let h = here();
    let (x, y) = (h.get(&a.link, None), h.get(&b.link, None));
    let (x, y) = tokio::join!(wait(x), wait(y));
    for (f, seed) in [(x.unwrap(), 71), (y.unwrap(), 72)] {
        let got = std::fs::read(f.path.join("film.bin")).unwrap();
        assert!(got == noise(seed, 1_500_000), "{:?} is wrong", f.path);
    }
    let all = all_in(&h.out());
    assert_eq!(all, ["Holiday (1)/film.bin", "Holiday/film.bin"]);
}

/// One rests before its first byte came. Its place stays its own, also after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_resting_torrent_keeps_its_place() {
    let (a, b) = tokio::join!(namesake(73), namesake(74));
    let h = here();
    let alone = h.all.adopt(&a.bytes, None).unwrap(); // a link without anybody in it
    let first = h.get(&alone, None);
    let place = until(&first, |p| p.path.is_some()).await.path;
    first.pause();
    assert!(matches!(wait(first).await, Err(Error::Cancelled)));
    let again = torrents(h.dir.path());
    let h = Here {
        all: Arc::new(again),
        dir: h.dir,
    };
    let f = wait(h.get(&b.link, None)).await.unwrap();
    assert_ne!(Some(&f.path), place.as_ref());
    assert!(std::fs::read(f.path.join("film.bin")).unwrap() == noise(74, 1_500_000));
    let f = h.go(TorrentJob {
        link: a.link.clone(),
        target: place.clone(),
        ..Default::default()
    });
    let f = wait(f).await.unwrap();
    assert_eq!(Some(f.path.clone()), place);
    assert!(std::fs::read(f.path.join("film.bin")).unwrap() == noise(73, 1_500_000));
}

/// A torrent of unknown origin names a server in the person's own network.
#[tokio::test(flavor = "multi_thread")]
async fn a_torrent_does_not_lead_to_the_router() {
    let w = web(true).await;
    w.takes_over(seeder(&FILES, false, None).await, &FILES)
        .await;
    let file = w.files.lock().unwrap().get("/t.torrent").cloned().unwrap();
    let h = here();
    let link = h.all.adopt(&file, Some("https://films.example/t.torrent"));
    let get = h.get(&link.unwrap(), None);
    until(&get, |p| p.path.is_some()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    get.pause();
    let _ = wait(get).await;
    let asked = w.most.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(asked, 0, "it was asked");
}

/// Trackers of closed groups have a person's key in their address.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn windows_learns_no_magnet_link() {
    let s = seeder(&FILES, false, None).await;
    let h = here();
    let link = format!(
        "{}&tr=http%3A%2F%2F127.0.0.1%3A9%2Fmy-key%2Fannounce",
        s.link
    );
    let f = wait(h.get(&link, None)).await.unwrap();
    let mut at = f.path.join("sub/two.bin").into_os_string();
    at.push(":Zone.Identifier");
    let mark = std::fs::read_to_string(at).unwrap();
    assert!(mark.contains("ZoneId=3"), "{mark}");
    assert!(
        !mark.contains("magnet") && !mark.contains("my-key"),
        "{mark}"
    );
}
