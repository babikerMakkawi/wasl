//! The search for subtitles, against a small server on this computer that answers like
//! OpenSubtitles.com. The real site is never asked here.

use std::sync::{Arc, Mutex};
use thrust::subs::{Site, Title, Why};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const KEY: &str = "my-secret-key";

/// Writes down every request: its first line, whether the key was with it, its body.
type Asked = Arc<Mutex<Vec<(String, bool, String)>>>;

async fn server(download: (u16, &'static str)) -> (String, Asked) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let asked = Asked::default();
    let (all, here) = (asked.clone(), at.clone());
    tokio::spawn(async move {
        loop {
            let (c, _) = l.accept().await.unwrap();
            let (all, here) = (all.clone(), here.clone());
            tokio::spawn(async move {
                let mut c = BufReader::new(c);
                loop {
                    let mut first = String::new();
                    if c.read_line(&mut first).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let (mut key, mut agent, mut size) = (String::new(), false, 0);
                    loop {
                        let mut h = String::new();
                        c.read_line(&mut h).await.unwrap();
                        let h = h.trim().to_string();
                        if h.is_empty() {
                            break;
                        }
                        let (k, v) = h.split_once(':').unwrap();
                        match k.to_lowercase().as_str() {
                            "api-key" => key = v.trim().into(),
                            "user-agent" => agent = v.trim().starts_with("Thrust v"),
                            "content-length" => size = v.trim().parse().unwrap(),
                            _ => {}
                        }
                    }
                    let mut body = vec![0; size];
                    c.read_exact(&mut body).await.unwrap();
                    let path = first.split(' ').nth(1).unwrap().to_string();
                    let body = String::from_utf8(body).unwrap();
                    all.lock().unwrap().push((first, !key.is_empty(), body));
                    let (code, text) = if path.starts_with("/file/") {
                        (200, "1\n00:00:01,000 --> 00:00:02,000\nHi\n".to_string())
                    } else if key != KEY || !agent {
                        (
                            403,
                            r#"{"message":"You cannot consume this service"}"#.into(),
                        )
                    } else if path.starts_with("/v1/subtitles?") {
                        (200, FOUND.into())
                    } else {
                        (download.0, download.1.replace("HERE", &here))
                    };
                    let n = text.len();
                    let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {n}\r\n\r\n");
                    c.write_all(head.as_bytes()).await.unwrap();
                    c.write_all(text.as_bytes()).await.unwrap();
                }
            });
        }
    });
    (format!("{at}/v1"), asked)
}

const FOUND: &str = r#"{"total_pages":1,"data":[
 {"id":"1","attributes":{"language":"en","download_count":900,"release":"Old.Show.WEB","moviehash_match":false,"hearing_impaired":1,"files":[{"file_id":11,"file_name":"a.srt"}]}},
 {"id":"2","attributes":{"language":"ar","download_count":5,"release":"","files":[{"file_id":12,"file_name":"b.srt"}]}},
 {"id":"3","attributes":{"language":"ar","download_count":70,"release":"By a program","ai_translated":true,"files":[{"file_id":13}]}},
 {"id":"4","attributes":{"language":"en","download_count":1,"release":"Exactly this","moviehash_match":true,"files":[{"file_id":14}]}},
 {"id":"5","attributes":{"language":"en","files":[]}}]}"#;

const GOOD: (u16, &str) = (200, r#"{"link":"HERE/file/x.srt","remaining":4}"#);

fn languages() -> Vec<String> {
    vec!["ar".into(), "en".into()]
}

#[tokio::test]
async fn found_and_taken() {
    let (at, asked) = server(GOOD).await;
    let s = Site::at(&at, KEY).unwrap();
    let title = Title::read("Old.Show.S02E05.1080p.mkv");
    let all = s.find(Some("00ff"), &title, &languages()).await.unwrap();
    let order: Vec<u64> = all.iter().map(|f| f.file).collect();
    // For this very file, then Arabic made by a person, by a program, and then English.
    assert_eq!(order, [14, 12, 13, 11]);
    assert!(all[0].exact && all[1].name == "b.srt" && all[2].machine && all[3].sounds);
    let t = s.take(14).await.unwrap();
    assert!(t.bytes.starts_with(b"1\n00:00") && t.left == Some(4));
    let asked = asked.lock().unwrap();
    // Sorted, or the real site sends us somewhere else first.
    let first = "GET /v1/subtitles?episode_number=5&languages=ar%2Cen&moviehash=00ff&query=old+show&season_number=2 HTTP/1.1";
    assert_eq!(asked[0].0.trim(), first);
    assert_eq!(asked[1].2, r#"{"file_id":14,"sub_format":"srt"}"#);
    assert!(asked[0].1 && asked[1].1);
    assert!(!asked[2].1, "the key goes only to the site itself");
}

#[tokio::test]
async fn what_the_site_refuses() {
    let title = Title::read("a.mkv");
    let (at, _) = server(GOOD).await;
    let wrong = Site::at(&at, "wrong").unwrap();
    assert_eq!(wrong.find(None, &title, &languages()).await, Err(Why::Key));
    let cases = [
        (
            (
                406,
                r#"{"message":"no","remaining":-1,"reset_time":"5 hours"}"#,
            ),
            Why::Limit("5 hours".into()),
        ),
        ((401, "{}"), Why::SignIn),
        ((429, ""), Why::Limit("".into())),
        (
            (200, r#"{"link":"file:///C:/x"}"#),
            Why::Site("an unclear answer".into()),
        ),
        ((200, "<html>"), Why::Site("an unclear answer".into())),
    ];
    for (answer, why) in cases {
        let (at, _) = server(answer).await;
        let s = Site::at(&at, KEY).unwrap();
        assert_eq!(s.take(1).await, Err(why));
    }
}
