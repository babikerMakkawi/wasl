//! Streamed films from a server that makes trouble. The pieces are real ones,
//! see tests/media/README.md.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wasl::mp4;
use wasl::{Error, Finished, Job, Options, Phase, download};

type Say = dyn Fn(&str, &str, usize) -> Reply + Send + Sync;

/// What the server does with one request.
#[derive(Clone, Default)]
struct Reply {
    code: u16,
    body: Vec<u8>,
    /// Stop in the middle.
    cut: bool,
    slow: Option<Duration>,
    /// It does not know parts of files.
    no_ranges: bool,
}

fn ok(body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        code: 200,
        body: body.into(),
        ..Default::default()
    }
}
fn no(code: u16) -> Reply {
    Reply {
        code,
        ..Default::default()
    }
}

struct Site {
    port: u16,
    /// Path and head of every request.
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

impl Site {
    /// `say`: path, head, and how often this path was asked for before.
    async fn new(say: impl Fn(&str, &str, usize) -> Reply + Send + Sync + 'static) -> Self {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<(String, String)>>> = Default::default();
        let (say, log): (Arc<Say>, _) = (Arc::new(say), seen.clone());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let (say, log) = (say.clone(), log.clone());
                tokio::spawn(async move {
                    loop {
                        let (mut head, mut b) = (vec![], [0u8; 4096]);
                        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                            match c.read(&mut b).await {
                                Ok(n) if n > 0 => head.extend(&b[..n]),
                                _ => return,
                            }
                        }
                        let head = String::from_utf8_lossy(&head).into_owned();
                        let path = head.split(' ').nth(1).unwrap().to_string();
                        let before = {
                            let mut l = log.lock().unwrap();
                            let n = l.iter().filter(|x| x.0 == path).count();
                            l.push((path.clone(), head.clone()));
                            n
                        };
                        let r = say(&path, &head, before);
                        if let Some(t) = r.slow {
                            tokio::time::sleep(t).await;
                        }
                        let all = r.body.len();
                        let part = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("range: bytes=")
                                    .map(str::to_string)
                            })
                            .filter(|_| r.code == 200 && !r.no_ranges && all > 0)
                            .map(|l| {
                                let (a, b) = l.split_once('-').unwrap();
                                let b = b.parse().map_or(all, |b: usize| b + 1).min(all);
                                (a.parse::<usize>().unwrap(), b)
                            });
                        let (code, body, more) = match part {
                            Some((a, b)) => (
                                206,
                                &r.body[a..b],
                                format!("Content-Range: bytes {a}-{}/{all}\r\n", b - 1),
                            ),
                            None => (r.code, &r.body[..], String::new()),
                        };
                        let h = format!(
                            "HTTP/1.1 {code} X\r\nContent-Length: {}\r\n{more}\r\n",
                            body.len()
                        );
                        let _ = c.write_all(h.as_bytes()).await;
                        let n = if r.cut { body.len() / 2 } else { body.len() };
                        if c.write_all(&body[..n]).await.is_err() || r.cut {
                            return;
                        }
                    }
                });
            }
        });
        Site { port, seen }
    }
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn asked(&self, what: &str) -> usize {
        let l = self.seen.lock().unwrap();
        l.iter().filter(|x| x.0.contains(what)).count()
    }
}

fn media(name: &str) -> Vec<u8> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read(here.join("tests/media").join(name)).unwrap()
}
fn piece(n: usize) -> Vec<u8> {
    media(&format!("seg-00{n}.ts"))
}
const LENGTHS: [&str; 5] = ["1.99", "2.00", "2.00", "1.98", "0.50"];

/// The list of the five pieces. `tag`: before each, `name`: of each.
fn list(tag: impl Fn(usize) -> String, name: impl Fn(usize) -> String) -> String {
    let mut s = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:1\n".to_string();
    for n in 1..=5 {
        s += &format!("{}#EXTINF:{},\n{}\n", tag(n), LENGTHS[n - 1], name(n));
    }
    s + "#EXT-X-ENDLIST\n"
}
fn number(path: &str) -> usize {
    let digits = path.split(['.', '?']).next().unwrap();
    digits
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap()
}

fn opts(d: &Path) -> Options {
    Options {
        dir: d.into(),
        longest_pause: Duration::from_millis(300),
        silence_timeout: Duration::from_secs(5),
        ..Default::default()
    }
}
async fn get(link: String, o: Options) -> Result<Finished, Error> {
    let h = download(Job::Get(link), o);
    tokio::time::timeout(Duration::from_secs(40), h.wait())
        .await
        .expect("it hangs")
}

/// The boxes of a finished film: how many samples each track has.
fn samples(p: &Path) -> Vec<usize> {
    fn find<'a>(b: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
        let all = mp4::boxes(b).unwrap();
        all.into_iter().find(|x| x.0 == *name).unwrap().2
    }
    let b = std::fs::read(p).unwrap();
    let moov = find(&b, b"moov");
    let traks = mp4::boxes(moov)
        .unwrap()
        .into_iter()
        .filter(|x| &x.0 == b"trak");
    let count = |t: &[u8]| {
        let stbl = find(find(find(t, b"mdia"), b"minf"), b"stbl");
        u32::from_be_bytes(find(stbl, b"stsz")[8..12].try_into().unwrap()) as usize
    };
    traks.map(|t| count(t.2)).collect()
}
fn only_the_film(d: &Path, f: &Finished) {
    let all: Vec<_> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(
        all,
        std::slice::from_ref(&f.path),
        "nothing else may be left"
    );
}

const MASTER: &str = "#EXTM3U\n\
    #EXT-X-STREAM-INF:BANDWIDTH=90000,RESOLUTION=256x108\nlow/list.m3u8\n\
    #EXT-X-STREAM-INF:BANDWIDTH=180000,RESOLUTION=1920x1080\nhigh/list.m3u8\n";

#[tokio::test(flavor = "multi_thread")]
async fn pause_resume_and_one_ordinary_file() {
    let s = Site::new(|p, _, _| match p {
        "/film/master.m3u8" => ok(MASTER),
        p if p.ends_with("list.m3u8") => ok(list(|_| "".into(), |n| format!("{n}.ts"))),
        p => Reply {
            slow: Some(Duration::from_millis(250)),
            ..ok(piece(number(p.rsplit('/').next().unwrap())))
        },
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.per_server = 1;
    let mut h = download(Job::Get(s.url("/film/master.m3u8")), o.clone());
    let p = loop {
        h.progress.changed().await.unwrap();
        let p = h.progress.borrow().clone();
        if p.map.starts_with("9999999999999999999999999") {
            break p;
        }
    };
    assert_eq!(p.phase, Phase::Downloading);
    assert!(p.can_resume && p.size.unwrap() > p.received && !p.lanes.is_empty());
    let sizes: Vec<_> = p.qualities.iter().map(|q| q.height).collect();
    assert_eq!((sizes, p.quality), (vec![1080, 108], 1080));
    let path = p.path.clone().unwrap();
    assert_eq!(path.file_name().unwrap(), "film.mp4");
    h.pause();
    assert_eq!(h.wait().await, Err(Error::Cancelled));

    let before = s.asked(".ts");
    let job = Job::Resume {
        file: path.clone(),
        new_link: None,
    };
    let f = download(job, o.clone()).wait().await.unwrap();
    assert_eq!(f.path, path);
    assert!(
        s.asked(".ts") - before < 5,
        "finished pieces come only once"
    );
    assert_eq!(s.asked("low/"), 0);
    let n = samples(&f.path);
    assert!(n.len() == 2 && (90..110).contains(&n[0]), "{n:?}");
    only_the_film(d.path(), &f);
    // The smaller one, under a name that the browser knows.
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    (o.quality, o.name) = (Some(480), Some("Sintel: فيلم".into()));
    let f = get(s.url("/film/master.m3u8"), o).await.unwrap();
    assert_eq!(f.path.file_name().unwrap(), "Sintel_ فيلم.mp4");
    assert!(s.asked("low/") > 5 && samples(&f.path) == n);
}

fn lock(b: &[u8], key: &[u8; 16], iv: [u8; 16]) -> Vec<u8> {
    use aws_lc_rs::cipher::*;
    let mut b = b.to_vec();
    let k = UnboundCipherKey::new(&AES_128, key).unwrap();
    let k = PaddedBlockEncryptingKey::cbc_pkcs7(k).unwrap();
    k.less_safe_encrypt(&mut b, EncryptionContext::Iv128(iv.into()))
        .unwrap();
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_that_the_list_hands_out() {
    let (one, two) = ([7u8; 16], [9u8; 16]);
    let s = Site::new(move |p, _, _| match p {
        "/list.m3u8" => ok(list(
            |n| match n {
                1 => "#EXT-X-KEY:METHOD=AES-128,URI=\"one.key\"\n".into(),
                3 => "#EXT-X-KEY:METHOD=AES-128,URI=\"two.key\",IV=0x0a\n".into(),
                5 => "#EXT-X-KEY:METHOD=NONE\n".into(),
                _ => "".into(),
            },
            |n| format!("{n}.ts"),
        )),
        "/one.key" => ok(one),
        "/two.key" => ok(two),
        p => {
            let n = number(p);
            ok(match n {
                1 | 2 => lock(&piece(n), &one, (n as u128).to_be_bytes()),
                3 | 4 => lock(&piece(n), &two, 10u128.to_be_bytes()),
                _ => piece(n),
            })
        }
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let f = get(s.url("/list.m3u8"), opts(d.path())).await.unwrap();
    assert!((90..110).contains(&samples(&f.path)[0]));
    assert_eq!((s.asked("one.key"), s.asked("two.key")), (1, 1));

    // A key that does not fit gives an error, never a film of noise.
    let s = Site::new(move |p, _, _| match p {
        "/list.m3u8" => ok(list(
            |_| "#EXT-X-KEY:METHOD=AES-128,URI=\"k.key\"\n".into(),
            |n| format!("{n}.ts"),
        )),
        "/k.key" => ok(two),
        p => ok(lock(&piece(number(p)), &one, [0; 16])),
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let r = get(s.url("/list.m3u8"), opts(d.path())).await;
    assert!(matches!(r, Err(Error::BadStream(_))), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_of_one_file_and_separate_sound() {
    // Where each fragment of a file begins and ends, as a list says it.
    let cut = |b: &[u8], name: &str| {
        let top = mp4::boxes(b).unwrap();
        let at: Vec<usize> = top
            .iter()
            .filter(|x| &x.0 == b"moof")
            .map(|x| x.1 - 8)
            .collect();
        let mut s = format!(
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-MAP:URI=\"{name}\",BYTERANGE=\"{}@0\"\n",
            at[0]
        );
        for (i, a) in at.iter().enumerate() {
            let end = at.get(i + 1).copied().unwrap_or(b.len());
            s += &format!("#EXT-X-BYTERANGE:{}@{a}\n#EXTINF:1,\n{name}\n", end - a);
        }
        s + "#EXT-X-ENDLIST\n"
    };
    let (both, sound) = (media("both.mp4"), media("sound.mp4"));
    let (a, b) = (cut(&both, "both.mp4"), cut(&sound, "sound.mp4"));
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",DEFAULT=YES,URI=\"sound.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=90000,RESOLUTION=128x72,AUDIO=\"a\"\nboth.m3u8\n";
    for no_ranges in [false, true] {
        let (a, b, both, sound) = (a.clone(), b.clone(), both.clone(), sound.clone());
        let s = Site::new(move |p, _, _| {
            let r = match p {
                "/master.m3u8" => ok(master),
                "/both.m3u8" => ok(a.clone()),
                "/sound.m3u8" => ok(b.clone()),
                "/both.mp4" => ok(both.clone()),
                _ => ok(sound.clone()),
            };
            Reply { no_ranges, ..r }
        })
        .await;
        let d = tempfile::tempdir().unwrap();
        let alone = get(s.url("/both.m3u8"), opts(d.path())).await.unwrap();
        let alone = samples(&alone.path);
        let f = get(s.url("/master.m3u8"), opts(d.path())).await.unwrap();
        let n = samples(&f.path);
        // Its pictures, but the sound from the other list.
        assert_eq!((n.len(), n[0]), (2, alone[0]));
        assert!(
            n[0] > 40 && n[1] != alone[1] && n[1] > 100,
            "{n:?} {alone:?}"
        );
        // Only sound is a film for the ears.
        let f = get(s.url("/sound.m3u8"), opts(d.path())).await.unwrap();
        assert_eq!(f.path.file_name().unwrap(), "sound.m4a");
        assert_eq!(samples(&f.path), [n[1]]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_makes_trouble() {
    let s = Site::new(|p, _, before| match p {
        "/list.m3u8" => ok(list(|_| "".into(), |n| format!("{n}.ts"))),
        p => {
            let good = ok(piece(number(p)));
            match (number(p), before) {
                (1, 0) => Reply { cut: true, ..good },
                (2, 0 | 1) => no(503),
                (3, 0) => no(500),
                (4, 0) => no(429),
                _ => good,
            }
        }
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let f = get(s.url("/list.m3u8"), opts(d.path())).await.unwrap();
    assert!((90..110).contains(&samples(&f.path)[0]));
    only_the_film(d.path(), &f);
}

#[tokio::test(flavor = "multi_thread")]
async fn addresses_that_expire() {
    // Every list hands out new addresses; each set is good for two pieces.
    let round = Arc::new(Mutex::new((0usize, 0usize)));
    let r = round.clone();
    let s = Site::new(move |p, _, _| {
        let mut r = r.lock().unwrap();
        if p == "/list.m3u8" {
            *r = (r.0 + 1, 0);
            return ok(list(|_| "".into(), |n| format!("{n}.ts?round={}", r.0)));
        }
        r.1 += 1;
        match p.ends_with(&format!("round={}", r.0)) && r.1 <= 2 {
            true => ok(piece(number(p))),
            false => no(403),
        }
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.per_server = 2;
    let f = get(s.url("/list.m3u8"), o).await.unwrap();
    assert!((90..110).contains(&samples(&f.path)[0]));
    assert!(round.lock().unwrap().0 >= 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_errors_and_never_half_a_film() {
    let with = |tag: &'static str, missing: usize| async move {
        let s = Site::new(move |p, _, _| match p {
            "/list.m3u8" => ok(list(|_| tag.into(), |n| format!("{n}.ts"))),
            p if number(p) == missing => no(404),
            p => ok(piece(number(p))),
        })
        .await;
        let d = tempfile::tempdir().unwrap();
        let r = get(s.url("/list.m3u8"), opts(d.path())).await;
        let files = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().path());
        assert!(
            files
                .into_iter()
                .all(|f| !f.to_string_lossy().ends_with(".mp4"))
        );
        r.unwrap_err().code()
    };
    let drm = "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\"\n";
    assert_eq!(with(drm, 0).await, "protected");
    assert_eq!(with("", 3).await, "bad_server");

    let s = Site::new(|p, _, _| match p {
        "/live.m3u8" => ok("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n1.ts\n"),
        "/songs.m3u8" => ok("#EXTM3U\n#EXTINF:2,A song\nhttp://a.com/song.mp3\n"),
        "/other.m3u8" => ok(MASTER),
        _ => no(403),
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let r = get(s.url("/live.m3u8"), opts(d.path())).await;
    assert_eq!(r.unwrap_err(), Error::LiveStream);
    let r = get(s.url("/other.m3u8"), opts(d.path())).await;
    assert_eq!(r.unwrap_err(), Error::LinkExpired);
    // A list of songs is a file like any other.
    let f = get(s.url("/songs.m3u8"), opts(d.path())).await.unwrap();
    assert!(std::fs::read_to_string(f.path).unwrap().contains("A song"));
}

#[tokio::test(flavor = "multi_thread")]
async fn cookies_only_for_their_own_site() {
    let other = Site::new(|p, _, _| ok(piece(number(p)))).await;
    let port = other.port;
    let s = Site::new(move |_, _, _| {
        ok(list(
            |_| "".into(),
            |n| format!("http://127.0.0.1:{port}/{n}.ts"),
        ))
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.session.headers = vec![
        ("Cookie".into(), "id=secret".into()),
        ("Referer".into(), "https://films.example/watch?me=1".into()),
    ];
    let f = get(s.url("/list.m3u8"), o).await.unwrap();
    assert!(f.size > 0);
    let home = s.seen.lock().unwrap().clone();
    assert!(home.iter().all(|x| x.1.contains("id=secret")));
    let away = other.seen.lock().unwrap().clone();
    assert!(away.len() >= 5);
    for (_, head) in away {
        assert!(!head.contains("secret") && !head.contains("me=1"), "{head}");
        assert!(head.contains("https://films.example/"), "{head}");
    }
}
