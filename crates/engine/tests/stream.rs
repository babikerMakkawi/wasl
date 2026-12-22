//! Streamed films from a server that makes trouble. The pieces are real ones,
//! see tests/media/README.md.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thrust::film::mp4;
use thrust::{Error, Finished, Job, Options, Phase, download};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
    let sizes = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=640x360,CODECS=\"avc1.4d401e\"\na\n\
        #EXT-X-STREAM-INF:BANDWIDTH=90,RESOLUTION=1920x1080,CODECS=\"hvc1.1\"\nb\n\
        #EXT-X-STREAM-INF:BANDWIDTH=70,RESOLUTION=1280x720,CODECS=\"hvc1.1\"\nc\n\
        #EXT-X-STREAM-INF:BANDWIDTH=50,RESOLUTION=1280x720,CODECS=\"avc1.4d401e\"\nd\n";
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",DEFAULT=YES,URI=\"sound.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=90000,RESOLUTION=128x72,AUDIO=\"a\"\nboth.m3u8\n";
    for no_ranges in [false, true] {
        let (a, b, both, sound) = (a.clone(), b.clone(), both.clone(), sound.clone());
        let s = Site::new(move |p, _, _| {
            let r = match p {
                "/master.m3u8" => ok(master),
                "/sizes.m3u8" => ok(sizes),
                "/both.m3u8" => ok(a.clone()),
                "/sound.m3u8" => ok(b.clone()),
                "/both.mp4" => ok(both.clone()),
                _ => ok(sound.clone()),
            };
            Reply { no_ranges, ..r }
        })
        .await;
        let d = tempfile::tempdir().unwrap();
        let o = opts(d.path());
        let all = thrust::sizes(&s.url("/sizes.m3u8"), &o).await.unwrap();
        let all: Vec<_> = all.iter().map(|s| (s.height, s.common)).collect();
        assert_eq!(all, [(1080, false), (720, true), (360, true)]);
        // A list without sizes has nothing to choose.
        assert_eq!(thrust::sizes(&s.url("/both.m3u8"), &o).await, Ok(vec![]));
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

// --------------------------------- films without a link, as large sites do it

/// Adds an index, as files for streaming have one. Gives the file, where the
/// beginning and the index end, and the seconds.
fn with_index(b: &[u8]) -> (Vec<u8>, usize, usize, f64) {
    let tops = mp4::tops(b);
    let moov = tops.iter().find(|t| &t.0 == b"moov").unwrap().2 as usize;
    let start = mp4::read_start(&b[..moov]).unwrap();
    let at: Vec<usize> = tops
        .iter()
        .filter(|t| &t.0 == b"moof")
        .map(|t| t.1 as usize)
        .collect();
    let scale = start[0].about.scale;
    let mut x = vec![];
    for v in [1u32, scale, 0, 0, at.len() as u32] {
        x.extend(v.to_be_bytes());
    }
    let mut all = 0u32;
    for (i, a) in at.iter().enumerate() {
        let end = at.get(i + 1).copied().unwrap_or(b.len());
        let samples = mp4::read_piece(&b[*a..end], &start, 0).unwrap().remove(0);
        let ticks: u32 = samples.iter().map(|s| s.ticks).sum();
        all += ticks;
        for v in [(end - a) as u32, ticks, 0x9000_0000] {
            x.extend(v.to_be_bytes());
        }
    }
    let x = mp4::full(b"sidx", 0, 0, &x);
    let whole = [&b[..moov], &x[..], &b[at[0]..]].concat();
    (whole, moov, moov + x.len(), all as f64 / scale as f64)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_written_in_the_page() {
    let (v, v1, v2, seconds) = with_index(&media("only-picture.mp4"));
    let (a, a1, a2, _) = with_index(&media("only-sound.mp4"));
    let (film, sound) = (v.clone(), a.clone());
    let s = Site::new(move |p, _, _| match p.split('?').next().unwrap() {
        "/v/high.mp4" | "/v/low.mp4" => ok(film.clone()),
        "/v/sound.mp4" => ok(sound.clone()),
        _ => ok("<!doctype html><html>a page</html>"),
    })
    .await;
    let form = |id: &str, height: u32, codec: &str, file: &str, a: usize, b: usize| {
        format!(
            "<Representation id=\"{id}\" bandwidth=\"9000\" height=\"{height}\" codecs=\"{codec}\" \
             mimeType=\"{}/mp4\"><BaseURL>{}</BaseURL><SegmentBase indexRange=\"{a}-{}\">\
             <Initialization range=\"0-{}\"/></SegmentBase></Representation>",
            if height > 0 { "video" } else { "audio" },
            s.url(file).replace('&', "&amp;"),
            b - 1,
            a - 1
        )
    };
    let manifest = format!(
        "<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" mediaPresentationDuration=\"PT{seconds}S\"><Period>\
         <AdaptationSet>{}{}</AdaptationSet><AdaptationSet>{}</AdaptationSet></Period></MPD>",
        form("1", 1080, "avc1.64", "/v/high.mp4?a=1&b=2", v1, v2),
        form("2", 360, "avc1.64", "/v/low.mp4", v1, v2),
        form("3", 0, "mp4a.40.2", "/v/sound.mp4", a1, a2),
    );
    let given = |manifest: &str| {
        Some(thrust::film::parts::Given {
            manifest: Some(manifest.into()),
            ..Default::default()
        })
    };
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    (o.given, o.name) = (given(&manifest), Some("She survived".into()));
    o.session.headers = vec![("Cookie".into(), "id=secret".into())];
    // What there is to choose can be asked before, without a trace.
    let all = thrust::sizes(&s.url("/watch/1#film-1"), &o).await.unwrap();
    let size = |height, common| thrust::Size { height, common };
    assert_eq!(all, [size(1080, true), size(360, true)]);
    assert!(s.seen.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    let mut h = download(Job::Get(s.url("/watch/1#film-1")), o.clone());
    let sizes = loop {
        h.progress.changed().await.unwrap();
        let p = h.progress.borrow().clone();
        if p.stream {
            break p.qualities.iter().map(|q| q.height).collect::<Vec<_>>();
        }
    };
    assert_eq!(sizes, [1080, 360]);
    let f = h.wait().await.unwrap();
    assert_eq!(f.path.file_name().unwrap(), "She survived.mp4");
    let n = samples(&f.path);
    assert!(n.len() == 2 && n[0] > 25 && n[1] > 60, "{n:?}");
    assert_eq!((s.asked("/watch"), s.asked("low")), (0, 0));
    // The smaller one.
    o.quality = Some(480);
    let f = get(s.url("/watch/1#film-1"), o.clone()).await.unwrap();
    assert!(s.asked("low") > 1 && samples(&f.path) == n);
    // A list that speaks of protection is refused.
    o.given = given(&manifest.replace("<AdaptationSet>", "<AdaptationSet><ContentProtection/>"));
    let r = get(s.url("/watch/1#film-1"), o).await;
    assert_eq!(r.unwrap_err(), Error::Protected);
}

#[tokio::test(flavor = "multi_thread")]
async fn loose_ends_of_a_page() {
    let (v, _, _, seconds) = with_index(&media("only-picture.mp4"));
    let (a, ..) = with_index(&media("only-sound.mp4"));
    let (other, ..) = with_index(&media("sound.mp4"));
    let whole = media("both.mp4");
    let s = Site::new(move |p, _, before| match p {
        "/picture.mp4" => ok(v.clone()),
        "/sound.mp4" => ok(a.clone()),
        "/other.mp4" => ok(other.clone()),
        "/both.mp4" => ok(whole.clone()),
        "/flaky.mp4" if before == 0 => no(503),
        "/flaky.mp4" => ok("not a film at all"),
        _ => no(403),
    })
    .await;
    let given = |files: &[&str], seconds: f64| {
        Some(thrust::film::parts::Given {
            files: files.iter().map(|f| s.url(f)).collect(),
            seconds,
            ..Default::default()
        })
    };
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    o.name = Some("Loose".into());
    let files = [
        "/other.mp4",
        "/gone.mp4",
        "/sound.mp4",
        "/flaky.mp4",
        "/picture.mp4",
    ];
    o.given = given(&files, seconds);
    let f = get(s.url("/page"), o.clone()).await.unwrap();
    let n = samples(&f.path);
    assert!(
        n.len() == 2 && n[0] > 25 && (60..200).contains(&n[1]),
        "{n:?}"
    );
    only_the_film(d.path(), &f);
    // Not this film: an answer, and no file.
    o.given = given(&files, 500.0);
    let r = get(s.url("/page"), o.clone()).await;
    assert_eq!(r.unwrap_err().code(), "bad_stream");
    // All addresses are too old: the page has to be opened again.
    o.given = given(&["/gone.mp4"], 0.0);
    assert_eq!(
        get(s.url("/page"), o).await.unwrap_err(),
        Error::LinkExpired
    );
}

/// A list on the web may not send us to a router at home.
#[tokio::test]
async fn no_way_into_the_home_network() {
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    for manifest in [
        Some("<MPD><Period><AdaptationSet><Representation mimeType=\"video/mp4\"><BaseURL>http://192.168.1.1/reboot</BaseURL></Representation></AdaptationSet></Period></MPD>".to_string()),
        None,
    ] {
        o.given = Some(thrust::film::parts::Given {
            files: vec!["http://127.0.0.1:9/x.mp4".into()],
            manifest,
            ..Default::default()
        });
        let r = get("https://films.example/watch".into(), o.clone()).await;
        let e = r.unwrap_err();
        assert!(e.code() == "bad_server" && e.to_string().contains("private"), "{e}");
    }
}

/// The list has only a format that many computers lack, and beside it there is
/// an ordinary file.
#[tokio::test(flavor = "multi_thread")]
async fn what_plays_everywhere_comes_first() {
    let (v, v1, v2, seconds) = with_index(&media("only-picture.mp4"));
    let (a, ..) = with_index(&media("only-sound.mp4"));
    let ready: Arc<Mutex<Vec<u8>>> = Default::default();
    let hd = ready.clone();
    let s = Site::new(move |p, _, _| match p {
        "/v.mp4" => ok(v.clone()),
        "/a.mp4" => ok(a.clone()),
        "/hd.mp4" => ok(hd.lock().unwrap().clone()),
        _ => no(404),
    })
    .await;
    let d = tempfile::tempdir().unwrap();
    let mut o = opts(d.path());
    let given = |manifest: Option<String>, files: &[&str]| {
        Some(thrust::film::parts::Given {
            manifest,
            files: files.iter().map(|f| s.url(f)).collect(),
            seconds,
            kept: None,
        })
    };
    // Our own joined film is such an ordinary file.
    o.given = given(None, &["/v.mp4", "/a.mp4"]);
    let f = get(s.url("/page"), o.clone()).await.unwrap();
    *ready.lock().unwrap() = std::fs::read(&f.path).unwrap();
    let form = |height: u32| {
        format!(
            "<Representation id=\"{height}\" height=\"{height}\" width=\"2000\" codecs=\"vp09.00\" \
             mimeType=\"video/mp4\"><BaseURL>{}</BaseURL><SegmentBase indexRange=\"{v1}-{}\">\
             <Initialization range=\"0-{}\"/></SegmentBase></Representation>",
            s.url("/v.mp4"),
            v2 - 1,
            v1 - 1
        )
    };
    let list = |h: u32| {
        let inside = form(h) + &form(36);
        format!("<MPD><Period><AdaptationSet>{inside}</AdaptationSet></Period></MPD>")
    };
    let fetch = |list: String, quality: Option<u32>| {
        let mut o = o.clone();
        let d = tempfile::tempdir().unwrap();
        (o.dir, o.quality) = (d.path().into(), quality);
        o.given = given(Some(list), &["/gone.mp4", "/hd.mp4"]);
        let link = s.url("/page#film-1");
        async move {
            let mut h = download(Job::Get(link), o);
            let mut p = h.progress.borrow().clone();
            while h.progress.changed().await.is_ok() {
                p = h.progress.borrow().clone();
            }
            let f = h.wait().await.unwrap();
            let sizes: Vec<_> = p.qualities.iter().map(|q| q.height).collect();
            (p.stream, sizes, p.quality, samples(&f.path).len())
        }
    };
    // The file counts as a size, and is the only one that every player knows.
    let mut ask = o.clone();
    ask.given = given(Some(list(100)), &["/gone.mp4", "/hd.mp4"]);
    let all = thrust::sizes(&s.url("/page#film-1"), &ask).await.unwrap();
    let all: Vec<_> = all.iter().map(|s| (s.height, s.common)).collect();
    assert_eq!(all, [(100, false), (72, true), (36, false)]);
    ask.given = given(None, &["/v.mp4", "/a.mp4"]);
    let all = thrust::sizes(&s.url("/page#film-1"), &ask).await.unwrap();
    assert_eq!((all.len(), all[0].height), (1, 72));
    // The file has 72 lines, the list 100: near enough, and it plays.
    let (stream, sizes, height, tracks) = fetch(list(100), None).await;
    assert_eq!(
        (stream, sizes, height, tracks),
        (false, vec![100, 72, 36], 72, 2)
    );
    // Who asks for the higher one gets it. Too small a file is no bargain.
    assert!(fetch(list(100), Some(100)).await.0);
    assert!(fetch(list(1080), None).await.0);
    assert!(!fetch(list(100), Some(80)).await.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn kept_while_it_played() {
    let d = tempfile::tempdir().unwrap();
    let folder = d.path().join("kept");
    let keep = |name: &str, b: &[u8]| {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), b).unwrap();
    };
    let to = d.path().join("films");
    let mut o = opts(&to);
    o.name = Some("A film: فيلم".into());
    let given = |seconds: f64| {
        Some(thrust::film::parts::Given {
            seconds,
            kept: Some(thrust::film::kept::Kept {
                id: "x".into(),
                folder: folder.clone(),
                picture: vec!["v".into()],
                sound: vec!["a".into()],
            }),
            ..Default::default()
        })
    };
    keep("v", &media("only-picture.mp4"));
    keep("a", &media("only-sound.mp4"));
    // Not all of it came: no film, and what was kept stays.
    o.given = given(60.0);
    let link = "https://www.example.com/watch?v=1";
    let e = get(link.into(), o.clone()).await.unwrap_err();
    assert!(e.code() == "bad_stream" && folder.exists(), "{e}");
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
    o.given = given(3.3);
    let f = get(link.into(), o).await.unwrap();
    assert_eq!(f.path.file_name().unwrap(), "A film_ فيلم.mp4");
    assert!(samples(&f.path).len() == 2 && !folder.exists());
    only_the_film(&to, &f);
}
