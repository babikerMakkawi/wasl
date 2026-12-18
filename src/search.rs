//! Searching for torrents. Three free and public collections are built in; any
//! address that speaks Torznab (Jackett, Prowlarr and others) can be added.
//!
//! Two of the collections publish everything they have as one file and ask
//! programs to search in that. It is fetched once a day, and what people look
//! for in it never leaves this computer.

use crate::error::{Error, Result};
use crate::net::Client;
use crate::{torrent, webseed::small_file};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use url::Url;

const MB: u64 = 1 << 20;
const DAY: Duration = Duration::from_secs(24 * 3600);
/// Results shown from one place.
pub const MOST: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Music,
    Book,
    Program,
    Picture,
    Data,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub title: String,
    /// A magnet link, or a link to a torrent file.
    pub link: String,
    /// The page about it, for a browser.
    pub page: Option<String>,
    pub size: Option<u64>,
    /// People who have all of it. None: nobody says.
    pub seeds: Option<u32>,
    /// A web server has it too, so it does not depend on people.
    pub web: bool,
    pub kind: Kind,
    pub year: Option<u32>,
}

/// An address somebody added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub name: String,
    pub url: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// archive.org: films, music, books and programs.
    Archive,
    /// academictorrents.com: data sets, papers and courses.
    Academic,
    /// fosstorrents.com: Linux and other free programs.
    Free,
    Own(Own),
}

impl Place {
    pub fn name(&self) -> &str {
        match self {
            Place::Archive => "Internet Archive",
            Place::Academic => "Academic Torrents",
            Place::Free => "FOSS Torrents",
            Place::Own(o) => &o.name,
        }
    }
}

/// When it was fetched, and what is in it.
type List = (SystemTime, Arc<Vec<Hit>>);

pub struct Finder {
    home: PathBuf,
    lists: Mutex<HashMap<&'static str, List>>,
}

impl Finder {
    pub fn new(home: PathBuf) -> Self {
        Finder {
            home,
            lists: Default::default(),
        }
    }

    /// Best results first. Dropping the future stops the search.
    pub async fn ask(&self, place: &Place, text: &str) -> Result<Vec<Hit>> {
        let words = words(text);
        if words.is_empty() {
            return Ok(vec![]);
        }
        let client = Client::new(Duration::from_secs(15))?;
        match place {
            Place::Archive => {
                let body = small_file(&client, &archive_url(&words), 8 * MB).await?;
                archive_hits(&body)
            }
            Place::Academic => {
                let url = "https://academictorrents.com/database.xml";
                let all = self.list(&client, "academic", url, academic_hits).await?;
                Ok(matching(&all, &words))
            }
            Place::Free => {
                let url = "https://fosstorrents.com/feed/torrents.xml";
                let all = self.list(&client, "free", url, free_hits).await?;
                Ok(matching(&all, &words))
            }
            Place::Own(o) => {
                let url = own_url(o, &[("t", "search"), ("q", text.trim())])?;
                let body = small_file(&client, &url, 16 * MB).await?;
                blocking(move || own_hits(&body)).await
            }
        }
    }

    /// Does this address speak Torznab, and does it know the key?
    pub async fn check(&self, o: &Own) -> Result<()> {
        let client = Client::new(Duration::from_secs(15))?;
        let url = own_url(o, &[("t", "caps")])?;
        let body = small_file(&client, &url, 16 * MB).await?;
        let text = String::from_utf8_lossy(&body);
        let doc = read(&text)?;
        if doc.root_element().has_tag_name("caps") {
            Ok(())
        } else {
            Err(not_a_source())
        }
    }

    /// A collection that comes as one file: from memory, from the disk, or new.
    async fn list(
        &self,
        client: &Client,
        name: &'static str,
        url: &str,
        parse: fn(&[u8]) -> Result<Vec<Hit>>,
    ) -> Result<Arc<Vec<Hit>>> {
        let fresh = |t: &SystemTime| t.elapsed().is_ok_and(|e| e < DAY);
        if let Some((at, l)) = self.lists.lock().unwrap().get(name)
            && fresh(at)
        {
            return Ok(l.clone());
        }
        let file = self.home.join(format!("{name}.xml"));
        let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let old = std::fs::read(&file).ok();
        let (at, body) = match (age.filter(fresh), old) {
            (Some(at), Some(b)) => (at, b),
            (_, old) => {
                let url = Url::parse(url).map_err(|_| not_a_source())?;
                match small_file(client, &url, 64 * MB).await {
                    Ok(b) => {
                        let _ = std::fs::create_dir_all(&self.home);
                        let new = self.home.join(format!("{name}.new"));
                        if std::fs::write(&new, &b).is_ok() {
                            let _ = std::fs::rename(new, &file);
                        }
                        (SystemTime::now(), b)
                    }
                    // Yesterday's list is better than none.
                    Err(e) => (SystemTime::now(), old.ok_or(e)?),
                }
            }
        };
        let hits = blocking(move || parse(&body)).await.inspect_err(|_| {
            let _ = std::fs::remove_file(&file); // ask for a new one next time
        })?;
        let hits = Arc::new(hits);
        let kept = (at, hits.clone());
        self.lists.lock().unwrap().insert(name, kept);
        Ok(hits)
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let r = tokio::task::spawn_blocking(f).await;
    r.map_err(|e| Error::BadServer(e.to_string()))?
}

fn not_a_source() -> Error {
    Error::BadServer("this address does not answer like a search source".into())
}

/// Letters and numbers only, lower case. Nothing else can slip into a question.
fn words(text: &str) -> Vec<String> {
    let w = text.split(|c: char| !c.is_alphanumeric());
    let w = w.filter(|w| !w.is_empty()).take(12);
    w.map(str::to_lowercase).collect()
}

/// All words, anywhere in the title. Titles that begin with them come first.
fn matching(all: &[Hit], words: &[String]) -> Vec<Hit> {
    let score = |h: &&Hit| {
        let t = h.title.to_lowercase();
        let whole = |w: &String| t.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
        words.iter().all(|w| t.contains(w.as_str())).then(|| {
            let full = words.iter().filter(|w| whole(w)).count();
            (!t.starts_with(words[0].as_str()), words.len() - full)
        })
    };
    let mut v: Vec<_> = all.iter().filter_map(|h| Some((score(&h)?, h))).collect();
    v.sort_by_key(|(s, _)| *s); // keeps "newest first" within the same score
    v.into_iter().take(MOST).map(|(_, h)| h.clone()).collect()
}

fn read(text: &str) -> Result<roxmltree::Document<'_>> {
    let doc = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'));
    let doc = doc.map_err(|_| not_a_source())?;
    let root = doc.root_element();
    if root.has_tag_name("error") {
        // Torznab: codes from 100 to 199 are about the key.
        return Err(match root.attribute("code").and_then(|c| c.parse().ok()) {
            Some(100..=199) => Error::LoginRequired,
            _ => Error::BadServer(root.attribute("description").unwrap_or("an error").into()),
        });
    }
    Ok(doc)
}

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn items<'a, 'i>(doc: &'a roxmltree::Document<'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    doc.descendants().filter(|n| n.has_tag_name("item"))
}

fn child<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let c = n.children().find(|c| c.has_tag_name(name))?;
    c.text().map(str::trim).filter(|s| !s.is_empty())
}

/// One line, without invisible signs that could turn the text around.
fn clean(title: &str) -> String {
    let title: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let mut t = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((i, _)) = t.char_indices().nth(300) {
        t.truncate(i);
    }
    t
}

fn web(link: &str) -> Option<String> {
    let u = Url::parse(link).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

// ------------------------------------------------------- Internet Archive

fn archive_url(words: &[String]) -> Url {
    let all = words.join(" AND ");
    // Only things with a torrent, and nothing that is lent or locked.
    let q = format!(
        "(title:({all}) OR creator:({all})) AND format:\"Archive BitTorrent\" \
         AND NOT mediatype:collection AND NOT access-restricted-item:true"
    );
    let rows = MOST.to_string();
    let mut ask = vec![
        ("q", q.as_str()),
        ("rows", &rows),
        ("output", "json"),
        ("sort[]", "downloads desc"),
    ];
    for f in [
        "identifier",
        "title",
        "btih",
        "item_size",
        "mediatype",
        "year",
    ] {
        ask.push(("fl[]", f));
    }
    Url::parse_with_params("https://archive.org/advancedsearch.php", ask).expect("a fixed address")
}

fn archive_hits(body: &[u8]) -> Result<Vec<Hit>> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| not_a_source())?;
    let docs = v["response"]["docs"].as_array().ok_or_else(not_a_source)?;
    // A field with one value is sometimes a list with one entry.
    let text = |d: &serde_json::Value, f: &str| {
        let v = if d[f].is_array() { &d[f][0] } else { &d[f] };
        v.as_str()
            .map(str::to_string)
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    };
    let hit = |d: &serde_json::Value| {
        let id = text(d, "identifier")?;
        let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
        if !id.bytes().all(safe) {
            return None;
        }
        let title = clean(&text(d, "title").unwrap_or_else(|| id.clone()));
        let source = format!("https://archive.org/download/{id}/{id}_archive.torrent");
        Some(Hit {
            link: torrent::magnet(&text(d, "btih")?, &title, &source)?,
            title,
            page: Some(format!("https://archive.org/details/{id}")),
            size: text(d, "item_size").and_then(|s| s.parse().ok()),
            seeds: None,
            web: true,
            kind: match text(d, "mediatype").as_deref() {
                Some("movies") => Kind::Video,
                Some("audio" | "etree") => Kind::Music,
                Some("texts") => Kind::Book,
                Some("software") => Kind::Program,
                Some("image") => Kind::Picture,
                Some("data") => Kind::Data,
                _ => Kind::Other,
            },
            year: text(d, "year").and_then(|y| y.parse().ok()),
        })
    };
    Ok(docs.iter().filter_map(hit).collect())
}

// ------------------------------------------------ collections in one file

fn academic_hits(body: &[u8]) -> Result<Vec<Hit>> {
    let text = String::from_utf8_lossy(body);
    let doc = read(&text)?;
    let hit = |n: Node<'_, '_>| {
        let title = clean(child(n, "title")?);
        let hash = child(n, "infohash")?;
        let source = format!("https://academictorrents.com/download/{hash}.torrent");
        Some(Hit {
            link: torrent::magnet(hash, &title, &source)?,
            title,
            page: child(n, "link").and_then(web),
            size: child(n, "size").and_then(|s| s.parse().ok()),
            seeds: None,
            web: false,
            kind: match child(n, "category") {
                Some("Paper") => Kind::Book,
                Some("Course") => Kind::Video,
                _ => Kind::Data,
            },
            year: None,
        })
    };
    Ok(items(&doc).filter_map(hit).collect())
}

fn free_hits(body: &[u8]) -> Result<Vec<Hit>> {
    let text = String::from_utf8_lossy(body);
    let doc = read(&text)?;
    let hit = |n: Node<'_, '_>| {
        let title = clean(child(n, "title")?);
        Some(Hit {
            title: title.trim_end_matches("()").trim_end().to_string(),
            link: web(child(n, "link")?).filter(|l| l.ends_with(".torrent"))?,
            page: None,
            size: None,
            seeds: None,
            web: false,
            kind: Kind::Program,
            year: None,
        })
    };
    Ok(items(&doc).filter_map(hit).collect())
}

// --------------------------------------------------------------- Torznab

/// People paste what Jackett or Prowlarr show them, with or without `/api`.
fn own_url(o: &Own, ask: &[(&str, &str)]) -> Result<Url> {
    let bad = || Error::InvalidUrl(o.url.chars().take(80).collect());
    let typed = o.url.trim();
    let typed = if typed.contains("://") {
        typed.to_string()
    } else {
        format!("http://{typed}")
    };
    let mut u = Url::parse(&typed).map_err(|_| bad())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err(bad());
    }
    let path = u.path().trim_end_matches('/').to_string();
    let path = if path.ends_with("/api") {
        path
    } else {
        path + "/api"
    };
    u.set_path(&path);
    // The key can be a part of the address already.
    let mut key = o.key.trim().to_string();
    for (k, v) in u.query_pairs() {
        if k == "apikey" && key.is_empty() {
            key = v.into_owned();
        }
    }
    u.set_query(None);
    u.set_fragment(None);
    let mut q = u.query_pairs_mut();
    q.extend_pairs(ask);
    if !key.is_empty() {
        q.append_pair("apikey", &key);
    }
    drop(q);
    Ok(u)
}

fn own_hits(body: &[u8]) -> Result<Vec<Hit>> {
    let text = String::from_utf8_lossy(body);
    let doc = read(&text)?;
    if !doc.root_element().has_tag_name("rss") {
        return Err(not_a_source());
    }
    let hit = |n: Node<'_, '_>| {
        // <torznab:attr name="seeders" value="18"/>, in any namespace.
        let attr = |name: &str| {
            let all = n.children().filter(|c| c.tag_name().name() == "attr");
            let mut all = all.filter(|c| c.attribute("name") == Some(name));
            all.find_map(|c| c.attribute("value"))
        };
        let file = n.children().find(|c| c.has_tag_name("enclosure"));
        let file = |name| file.and_then(|c| c.attribute(name));
        let title = clean(child(n, "title")?);
        let links = [attr("magneturl"), child(n, "link"), file("url")];
        let links = || links.iter().flatten().map(|s| s.trim());
        let magnet = links().find(|l| torrent::hash_of(l).is_some());
        let link = match magnet {
            Some(m) => m.to_string(),
            None => links().find_map(web).or_else(|| {
                let hash = attr("infohash")?;
                torrent::magnet(hash, &title, "")
            })?,
        };
        let number = |s: Option<&str>| s.and_then(|s| s.parse::<u64>().ok());
        let cats = || {
            let all = n.children().filter(|c| c.has_tag_name("category"));
            let all = all.filter_map(|c| c.text()).chain(attr("category"));
            all.filter_map(|c| c.trim().parse::<u32>().ok())
        };
        // Numbers above 100000 are the site's own.
        let kind = cats().find(|c| *c < 100_000).map(|c| c / 1000);
        Some(Hit {
            title,
            link,
            page: child(n, "comments")
                .or(child(n, "guid"))
                .and_then(web)
                .filter(|p| !p.contains("apikey")),
            size: number(child(n, "size"))
                .or(number(attr("size")))
                .or(number(file("length")))
                .filter(|s| *s > 0),
            seeds: number(attr("seeders")).map(|n| n.min(u32::MAX as u64) as u32),
            web: false,
            kind: match kind {
                Some(2 | 5) => Kind::Video,
                Some(3) => Kind::Music,
                Some(7) => Kind::Book,
                Some(1 | 4) => Kind::Program,
                _ => Kind::Other,
            },
            year: number(attr("year")).map(|y| y as u32),
        })
    };
    let mut all: Vec<Hit> = items(&doc).filter_map(hit).collect();
    all.sort_by_key(|h| std::cmp::Reverse(h.seeds));
    all.truncate(MOST);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";

    #[test]
    fn questions_are_harmless() {
        assert_eq!(
            words("  Big-Buck (Bunny): ليل "),
            ["big", "buck", "bunny", "ليل"]
        );
        let u = archive_url(&words("x\") OR identifier:(y*"));
        let q = u
            .query_pairs()
            .find(|(k, _)| k == "q")
            .unwrap()
            .1
            .into_owned();
        assert!(
            q.starts_with("(title:(x AND or AND identifier AND y) OR creator:"),
            "{q}"
        );
    }

    #[test]
    fn the_archive() {
        let body = format!(
            r#"{{"response":{{"docs":[
            {{"identifier":"a.b-c","title":["Night\nof"],"btih":"{HASH}","item_size":5,"mediatype":"movies","year":1968}},
            {{"identifier":"no-hash","title":"x"}},
            {{"identifier":"../evil","title":"x","btih":"{HASH}"}}]}}}}"#
        );
        let h = archive_hits(body.as_bytes()).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(
            (h[0].title.as_str(), h[0].kind, h[0].year),
            ("Night of", Kind::Video, Some(1968))
        );
        assert_eq!(torrent::hash_of(&h[0].link).as_deref(), Some(HASH));
        assert!(h[0].link.contains("a%2Eb%2Dc%5Farchive%2Etorrent") && h[0].web);
        assert!(archive_hits(b"<html>").is_err() && archive_hits(b"{}").is_err());
    }

    #[test]
    fn lists_in_one_file() {
        let x = format!(
            "<rss><channel><item><title>MNIST &amp; more</title><category>Dataset</category>\
             <infohash>{HASH}</infohash><link>https://a.org/1</link><size>12</size></item>\
             <item><title>The mnist</title><infohash>{HASH}</infohash></item>\
             <item><title>bad</title><infohash>zz</infohash></item></channel></rss>"
        );
        let h = academic_hits(x.as_bytes()).unwrap();
        assert_eq!((h.len(), h[0].size), (2, Some(12)));
        let m = matching(&h, &words("MNIST"));
        assert_eq!(m[0].title, "MNIST & more");
        assert_eq!(matching(&h, &words("mnist more")).len(), 1);
        assert!(matching(&h, &words("nothing")).is_empty());
        let f = "<rss><channel><item><title>0 A.D. ()</title><link>https://f.org/a.torrent</link></item>\
                 <item><title>x</title><link>https://f.org/page</link></item></channel></rss>";
        let h = free_hits(f.as_bytes()).unwrap();
        assert_eq!((h.len(), h[0].title.as_str()), (1, "0 A.D."));
    }

    #[test]
    fn torznab() {
        let x = format!(
            r#"<?xml version="1.0"?><rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>
            <item><title>Few</title><link>http://127.0.0.1:9117/dl/x?jackett_apikey=1</link>
              <guid>https://site.example/1</guid><category>2040</category><category>100002</category>
              <enclosure url="http://127.0.0.1:9117/dl/x" length="77"/><torznab:attr name="seeders" value="2"/></item>
            <item><title>Many</title><size>99</size><guid>http://x/?apikey=1</guid>
              <torznab:attr name="seeders" value="40"/><torznab:attr name="magneturl" value="magnet:?xt=urn:btih:{HASH}"/></item>
            <item><title>Only a hash</title><torznab:attr name="infohash" value="{HASH}"/></item>
            <item><title>Nothing to get</title></item></channel></rss>"#
        );
        let h = own_hits(x.as_bytes()).unwrap();
        let t: Vec<_> = h.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(t, ["Many", "Few", "Only a hash"]);
        assert_eq!(
            (h[0].seeds, h[0].size, &h[0].page),
            (Some(40), Some(99), &None)
        );
        assert_eq!((h[1].kind, h[1].size), (Kind::Video, Some(77)));
        assert!(h[1].page.is_some() && h[1].link.starts_with("http://127"));
        assert!(h[2].link.starts_with("magnet:"));
        let no = own_hits(br#"<error code="100" description="Incorrect key"/>"#);
        assert_eq!(no, Err(Error::LoginRequired));
        assert!(own_hits(b"<html><p></html>").is_err() && own_hits(b"<html></html>").is_err());
    }

    #[test]
    fn addresses_people_paste() {
        let ask = |url: &str, key: &str| {
            let o = Own {
                url: url.into(),
                key: key.into(),
                ..Default::default()
            };
            own_url(&o, &[("t", "caps")]).map(|u| u.to_string())
        };
        let jackett = "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab";
        let full = format!("{jackett}/api?t=caps&apikey=k");
        for end in ["", "/", "/api", "/api?apikey=old"] {
            assert_eq!(ask(&format!("{jackett}{end}"), "k").unwrap(), full, "{end}");
        }
        assert_eq!(
            ask(&format!("{jackett}/api?apikey=k&t=search"), "").unwrap(),
            full
        );
        assert_eq!(
            ask("localhost:9696/1/api", "").unwrap(),
            "http://localhost:9696/1/api?t=caps"
        );
        assert!(ask("", "").is_err() && ask("ftp://x/api", "").is_err());
    }
}
