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
use wasl::torrent::{Setup, hash_of};
use wasl::{Error, Handle, Job, Limiter, Options, Phase, ShareJob, TorrentJob, Torrents, download};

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

async fn wait(h: Handle) -> wasl::Result<wasl::Finished> {
    tokio::time::timeout(Duration::from_secs(40), h.wait())
        .await
        .expect("took too long")
}

async fn until(h: &Handle, f: impl Fn(&wasl::Progress) -> bool) -> wasl::Progress {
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
    let link = h.all.adopt(&s.bytes).unwrap();
    assert_eq!(hash_of(&link), hash_of(&s.link));
    assert!(link.contains("dn=film%2Emkv"), "{link}");
    // The peer is only known from the magnet link here.
    let get = h.get(&s.link, None);
    let f = wait(get).await.unwrap();
    assert_eq!(f.path, h.out().join("film.mkv"));
    same(&h.out(), &files);
    assert_eq!(all_in(&h.out()), ["film.mkv"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_chosen_files() {
    let s = seeder(&FILES, false, None).await;
    let h = here();
    // By name: the order inside a torrent is not ours.
    let t = h.all.adopt(&s.bytes).map(|_| ()).is_ok();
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

    // Forgotten: nothing of it stays in Wasl's own folder.
    h.all.forget(&hash_of(&s.link).unwrap()).await;
    let left = all_in(&h.dir.path().join("home"));
    assert!(left.is_empty(), "{left:?}");
    assert!(f.path.join("zero.bin").exists());
}
