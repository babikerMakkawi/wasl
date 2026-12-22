//! Searching, and shelves to look around on. Four free and public collections are
//! built in. People can add addresses of their own: `detect` finds out whether one is
//! a feed, a source that speaks Torznab (Jackett, Prowlarr and others), an address to
//! put the words into, or a PeerTube site.
//!
//! Two of the collections publish everything they have as one file and ask
//! programs to search in that. It is fetched once a day, and what people look
//! for in it never leaves this computer.

use crate::error::{Error, Result};
use crate::torrent;
use crate::torrent::webseed::small_file;
use crate::web::net::Client;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Music,
    Book,
    Program,
    Picture,
    Data,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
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
    /// The address of a small picture.
    pub picture: Option<String>,
    /// `link` is only the page of a film on a PeerTube site; `Finder::film` knows more.
    pub film: bool,
}

/// What an address turned out to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaks {
    #[default]
    Torznab,
    /// RSS or Atom, with files or torrents in it. With `{q}` in the address, the site
    /// itself searches.
    Feed,
    Peertube,
}

/// An address somebody added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub name: String,
    pub url: String,
    pub key: String,
    pub speaks: Speaks,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// archive.org: films, music, books and programs.
    Archive,
    /// academictorrents.com: data sets, papers and courses.
    Academic,
    /// fosstorrents.com: Linux and other free programs.
    Free,
    /// video.blender.org: the films of the Blender Studio, all of them open.
    Films,
    Own(Own),
}

/// Something to look around on, before anybody has typed a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    OpenFilms,
    /// Old films that are marked as free for everybody.
    OldFilms,
    Cartoons,
    Music,
    AudioBooks,
    Books,
    Programs,
}

impl Shelf {
    pub const ALL: [Shelf; 7] = [
        Shelf::OpenFilms,
        Shelf::OldFilms,
        Shelf::Cartoons,
        Shelf::Music,
        Shelf::AudioBooks,
        Shelf::Books,
        Shelf::Programs,
    ];
    /// Who is asked for it.
    pub fn place(self) -> Place {
        match self {
            Shelf::OpenFilms => Place::Films,
            Shelf::Programs => Place::Free,
            _ => Place::Archive,
        }
    }
}

impl Place {
    pub fn name(&self) -> &str {
        match self {
            Place::Archive => "Internet Archive",
            Place::Academic => "Academic Torrents",
            Place::Free => "FOSS Torrents",
            Place::Films => "Blender Studio",
            Place::Own(o) => &o.name,
        }
    }
}

/// When it was fetched, and what is in it.
type List = (SystemTime, Arc<Vec<Hit>>);

pub struct Finder {
    home: PathBuf,
    lists: Mutex<HashMap<&'static str, List>>,
    /// What people's own feeds said, for some minutes.
    feeds: Mutex<HashMap<String, List>>,
}

const BLENDER: &str = "https://video.blender.org";

impl Finder {
    pub fn new(home: PathBuf) -> Self {
        Finder {
            home,
            lists: Default::default(),
            feeds: Default::default(),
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
                let url = archive_url(&archive_words(&words), "downloads desc", MOST);
                archive_hits(&small_file(&client, &url, 8 * MB).await?)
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
            Place::Films => {
                let url = peertube_url(BLENDER, Some(text.trim()), 50)?;
                peertube_hits(BLENDER, &small_file(&client, &url, 8 * MB).await?)
            }
            Place::Own(o) => match o.speaks {
                Speaks::Torznab => {
                    let url = own_url(o, &[("t", "search"), ("q", text.trim())])?;
                    let body = small_file(&client, &url, 16 * MB).await?;
                    blocking(move || own_hits(&body)).await
                }
                Speaks::Peertube => {
                    let url = peertube_url(&o.url, Some(text.trim()), 50)?;
                    peertube_hits(&o.url, &small_file(&client, &url, 8 * MB).await?)
                }
                Speaks::Feed if asks(&o.url) => {
                    let url = with_words(&o.url, text.trim())?;
                    let body = small_file(&client, &url, 16 * MB).await?;
                    let hits = blocking(move || feed_hits(&body)).await?;
                    Ok(hits.1.into_iter().take(MOST).collect())
                }
                Speaks::Feed => {
                    // "linux" finds everything in a feed that is called Arch Linux.
                    let name = o.name.to_lowercase();
                    let rest: Vec<_> = words
                        .into_iter()
                        .filter(|w| !name.contains(w.as_str()))
                        .collect();
                    let all = self.feed(&client, &o.url).await?;
                    Ok(matching(&all, &rest))
                }
            },
        }
    }

    /// What lies on a shelf: what many people took this month, or the newest.
    pub async fn shelf(&self, shelf: Shelf) -> Result<Vec<Hit>> {
        let client = Client::new(Duration::from_secs(20))?;
        let what = match shelf {
            Shelf::OpenFilms => {
                let url = peertube_url(BLENDER, Some("Blender Open Movie"), 40)?;
                let mut all = peertube_hits(BLENDER, &small_file(&client, &url, 8 * MB).await?)?;
                // The films themselves before talks about them.
                all.retain(|h| !h.title.contains("LIVE"));
                all.sort_by_key(|h| !h.title.ends_with("Blender Open Movie"));
                for h in &mut all {
                    let name = h.title.trim_end_matches("Blender Open Movie");
                    let name = name.trim_end_matches([' ', '-', '–', '|']);
                    if !name.is_empty() {
                        h.title = name.to_string();
                    }
                }
                return Ok(all);
            }
            Shelf::Programs => {
                let url = "https://fosstorrents.com/feed/torrents.xml";
                let all = self.list(&client, "free", url, free_hits).await?;
                return Ok(all.iter().take(60).cloned().collect());
            }
            Shelf::OldFilms => "collection:feature_films AND licenseurl:*publicdomain*",
            Shelf::Cartoons => "collection:classic_cartoons",
            Shelf::Music => "collection:netlabels AND licenseurl:*creativecommons*",
            Shelf::AudioBooks => "collection:librivoxaudio",
            Shelf::Books => "collection:gutenberg",
        };
        // Not the packs of a thousand films in one.
        let what = format!("{what} AND item_size:[1 TO 30000000000]");
        let url = archive_url(&what, "month desc", 60);
        archive_hits(&small_file(&client, &url, 8 * MB).await?)
    }

    /// Where the film of a PeerTube page is: a file, or the list of a stream.
    pub async fn film(&self, page: &str) -> Result<String> {
        let gone = || Error::BadServer("this page has no film to fetch".into());
        let u = Url::parse(page).map_err(|_| gone())?;
        let id = u.path_segments().and_then(|mut s| s.next_back());
        let id = id
            .filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        let ask = u.join(&format!("/api/v1/videos/{}", id.ok_or_else(gone)?));
        let client = Client::new(Duration::from_secs(20))?;
        let body = small_file(&client, &ask.map_err(|_| gone())?, 4 * MB).await?;
        film_in(&body).ok_or_else(gone)
    }

    /// A small picture, as it comes. The caller decodes it.
    pub async fn picture(&self, url: &str) -> Result<Vec<u8>> {
        let u = Url::parse(url).map_err(|_| not_a_source())?;
        small_file(&Client::new(Duration::from_secs(20))?, &u, 3 * MB).await
    }

    /// Finds out what an address is that somebody has pasted, and how it is called.
    pub async fn detect(&self, o: &Own) -> Result<Own> {
        let mut o = o.clone();
        o.url = with_scheme(&o.url);
        let client = Client::new(Duration::from_secs(15))?;
        let named = |mut o: Own, name: &str| {
            if o.name.trim().is_empty() {
                let host = Url::parse(&o.url).ok();
                let host = host.and_then(|u| u.host_str().map(str::to_string));
                let name = clean(name).chars().take(40).collect::<String>();
                o.name = Some(name)
                    .filter(|n| !n.is_empty())
                    .or(host)
                    .unwrap_or_default();
            }
            o
        };
        if asks(&o.url) {
            let body = small_file(&client, &with_words(&o.url, "free")?, 16 * MB).await?;
            o.speaks = Speaks::Feed;
            let (name, _) = blocking(move || feed_hits(&body)).await?;
            return Ok(named(o, &name));
        }
        match self.check(&o).await {
            Ok(()) => {
                o.speaks = Speaks::Torznab;
                return Ok(named(o, ""));
            }
            Err(Error::LoginRequired) => return Err(Error::LoginRequired),
            Err(_) => {}
        }
        let url = Url::parse(&o.url).map_err(|_| Error::InvalidUrl(String::new()))?;
        let page = small_file(&client, &url, 16 * MB).await?;
        if let Some(home) = url.join("/").ok().filter(|_| !is_feed(&page))
            && let Ok(config) = home.join("/api/v1/config")
            && let Ok(body) = small_file(&client, &config, 4 * MB).await
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body)
            && let Some(name) = v["instance"]["name"].as_str()
        {
            (o.url, o.speaks) = (home.to_string(), Speaks::Peertube);
            return Ok(named(o, name));
        }
        // The address of a feed, or of a page that names its feed.
        let mut tries = vec![(url.clone(), Some(page.clone()))];
        tries.extend(feeds_of(&url, &page).into_iter().take(3).map(|u| (u, None)));
        for (u, body) in tries {
            let body = match body {
                Some(b) => b,
                None => match small_file(&client, &u, 16 * MB).await {
                    Ok(b) => b,
                    Err(_) => continue,
                },
            };
            if let Ok((name, hits)) = blocking(move || feed_hits(&body)).await
                && !hits.is_empty()
            {
                (o.url, o.speaks) = (u.to_string(), Speaks::Feed);
                return Ok(named(o, &name));
            }
        }
        Err(not_a_source())
    }

    async fn feed(&self, client: &Client, url: &str) -> Result<Arc<Vec<Hit>>> {
        const A_WHILE: Duration = Duration::from_secs(15 * 60);
        if let Some((at, l)) = self.feeds.lock().unwrap().get(url)
            && at.elapsed().is_ok_and(|e| e < A_WHILE)
        {
            return Ok(l.clone());
        }
        let u = Url::parse(url).map_err(|_| not_a_source())?;
        let body = small_file(client, &u, 16 * MB).await?;
        let hits = Arc::new(blocking(move || feed_hits(&body)).await?.1);
        let kept = (SystemTime::now(), hits.clone());
        self.feeds.lock().unwrap().insert(url.into(), kept);
        Ok(hits)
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
            let first = words.first().is_none_or(|w| t.starts_with(w.as_str()));
            (!first, words.len() - full)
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

fn archive_words(words: &[String]) -> String {
    let all = words.join(" AND ");
    format!("(title:({all}) OR creator:({all}))")
}

fn archive_url(what: &str, sort: &str, rows: usize) -> Url {
    // Only things with a torrent, and nothing that is lent or locked.
    let q = format!(
        "{what} AND format:\"Archive BitTorrent\" \
         AND NOT mediatype:collection AND NOT access-restricted-item:true"
    );
    let rows = rows.to_string();
    let mut ask = vec![
        ("q", q.as_str()),
        ("rows", &rows),
        ("output", "json"),
        ("sort[]", sort),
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
            picture: Some(format!("https://archive.org/services/img/{id}")),
            film: false,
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
            ..Default::default()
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
            ..Default::default()
        })
    };
    Ok(items(&doc).filter_map(hit).collect())
}

// -------------------------------------------------------------- PeerTube

fn peertube_url(home: &str, text: Option<&str>, count: usize) -> Result<Url> {
    let u = Url::parse(home).map_err(|_| not_a_source())?;
    let mut u = u
        .join("/api/v1/search/videos")
        .map_err(|_| not_a_source())?;
    u.query_pairs_mut()
        .append_pair("search", text.unwrap_or_default())
        .append_pair("searchTarget", "local")
        .append_pair("nsfw", "false")
        .append_pair("count", &count.to_string());
    Ok(u)
}

fn peertube_hits(home: &str, body: &[u8]) -> Result<Vec<Hit>> {
    let home = Url::parse(home).map_err(|_| not_a_source())?;
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| not_a_source())?;
    let all = v["data"].as_array().ok_or_else(not_a_source)?;
    let hit = |d: &serde_json::Value| {
        let id = d["uuid"].as_str()?;
        let fine = id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !fine || d["isLive"] == true || d["nsfw"] == true {
            return None;
        }
        // Built here, so that it cannot lead anywhere else.
        let page = home.join(&format!("/videos/watch/{id}")).ok()?.to_string();
        let picture = d["thumbnailPath"].as_str().filter(|p| p.starts_with('/'));
        let when = d["originallyPublishedAt"]
            .as_str()
            .or(d["publishedAt"].as_str());
        Some(Hit {
            title: clean(d["name"].as_str()?),
            link: page.clone(),
            page: Some(page),
            web: true,
            kind: Kind::Video,
            year: when.and_then(|w| w.get(..4)?.parse().ok()),
            picture: picture.and_then(|p| Some(home.join(p).ok()?.to_string())),
            film: true,
            ..Default::default()
        })
    };
    Ok(all.iter().filter_map(hit).collect())
}

/// The best file up to 1080 lines, or else the list of a stream.
fn film_in(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let lines = |f: &serde_json::Value| f["resolution"]["id"].as_u64().unwrap_or(0);
    let files = v["files"].as_array().into_iter().flatten();
    let files = files.filter_map(|f| Some((lines(f), web(f["fileUrl"].as_str()?)?)));
    let best = files.max_by_key(|(n, _)| if *n <= 1080 { *n as i64 } else { -(*n as i64) });
    best.map(|b| b.1)
        .or_else(|| web(v["streamingPlaylists"][0]["playlistUrl"].as_str()?))
}

// ----------------------------------------------------------------- feeds

/// Where the words go in an address, as people know it from browsers and feeds.
const WORDS: [&str; 4] = ["{q}", "{searchTerms}", "%s", "%7Bq%7D"];

fn asks(url: &str) -> bool {
    WORDS.iter().any(|w| url.contains(w))
}

fn with_words(url: &str, text: &str) -> Result<Url> {
    let safe: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    let url = WORDS
        .iter()
        .fold(url.to_string(), |u, w| u.replace(w, &safe));
    Url::parse(&url).map_err(|_| not_a_source())
}

/// People leave out the beginning. Programs at home speak http, sites https.
fn with_scheme(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") {
        return typed.to_string();
    }
    let home =
        Url::parse(&format!("http://{typed}")).is_ok_and(|u| !crate::web::net::is_public(&u));
    format!("{}://{typed}", if home { "http" } else { "https" })
}

/// `<link rel="alternate" type="application/rss+xml" href="...">`
fn feeds_of(page: &Url, body: &[u8]) -> Vec<Url> {
    let text = String::from_utf8_lossy(&body[..body.len().min(400_000)]);
    let value = |tag: &str, name: &str| -> Option<String> {
        let low = tag.to_ascii_lowercase();
        let at = low.find(&format!("{name}="))? + name.len() + 1;
        let rest = &tag[at..];
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let v = match quote {
            Some(q) => rest[1..].split(q).next()?,
            None => rest.split([' ', '>']).next()?,
        };
        Some(v.trim().replace("&amp;", "&"))
    };
    let tags = text
        .split('<')
        .filter(|t| t.get(..5).is_some_and(|b| b.eq_ignore_ascii_case("link ")));
    let feeds = tags.filter(|t| {
        value(t, "type").is_some_and(|t| t.ends_with("rss+xml") || t.ends_with("atom+xml"))
    });
    let to = feeds.filter_map(|t| page.join(&value(t, "href")?).ok());
    to.filter(|u| matches!(u.scheme(), "http" | "https"))
        .collect()
}

fn is_feed(body: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&body[..body.len().min(2000)]);
    ["<rss", "<feed", "<rdf:RDF"]
        .iter()
        .any(|t| start.contains(t))
}

/// Its name, and everything in it that can be fetched: torrents, and files like the
/// episodes of a podcast. Links that lead to pages only are left out.
fn feed_hits(body: &[u8]) -> Result<(String, Vec<Hit>)> {
    let text = String::from_utf8_lossy(body);
    let how = roxmltree::ParsingOptions {
        allow_dtd: true, // old feeds begin with one; nothing is loaded for it
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(
        text.trim_start_matches('\u{feff}').trim_start(),
        how,
    );
    let doc = doc.map_err(|_| not_a_source())?;
    let root = doc.root_element();
    // Names without their namespace: RSS 1 and 2 and Atom differ in that.
    let is = |n: &Node<'_, '_>, name: &str| n.tag_name().name() == name;
    if !["rss", "RDF", "feed"].contains(&root.tag_name().name()) {
        return Err(not_a_source());
    }
    let first = |n: Node<'_, '_>, name: &str| -> Option<String> {
        let c = n.children().find(|c| is(c, name))?;
        c.text()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let top = if is(&root, "feed") {
        Some(root)
    } else {
        root.children().find(|c| is(c, "channel"))
    };
    let name = top.and_then(|t| first(t, "title")).unwrap_or_default();
    let hit = |n: Node<'_, '_>| {
        let title = clean(&first(n, "title")?);
        let mut links: Vec<(String, String, Option<u64>)> = vec![];
        for c in n.children().filter(|c| c.is_element()) {
            let a = |k: &str| c.attribute(k).unwrap_or_default().trim().to_string();
            let long = c.attribute("length").and_then(|l| l.parse().ok());
            match c.tag_name().name() {
                "enclosure" | "content" if !a("url").is_empty() => {
                    links.push((a("url"), a("type"), long))
                }
                "link" if a("rel") == "enclosure" => links.push((a("href"), a("type"), long)),
                "link" if !a("href").is_empty() => links.push((a("href"), String::new(), None)),
                "link" | "guid" => links.push((
                    c.text().unwrap_or_default().trim().into(),
                    String::new(),
                    None,
                )),
                "magnetURI" => links.push((
                    c.text().unwrap_or_default().trim().into(),
                    String::new(),
                    None,
                )),
                _ => {}
            }
        }
        let path = |l: &str| {
            Url::parse(l)
                .map(|u| u.path().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let magnet = links.iter().find(|l| torrent::hash_of(&l.0).is_some());
        let file = links
            .iter()
            .find(|l| l.1.contains("bittorrent") || path(&l.0).ends_with(".torrent"));
        let media = links.iter().find(|l| {
            l.1.starts_with("audio/")
                || l.1.starts_with("video/")
                || l.1.starts_with("application/")
        });
        let (link, mime, size) = magnet.or(file).or(media)?;
        let link = if magnet.is_some() {
            link.clone()
        } else {
            web(link)?
        };
        let page = links
            .iter()
            .find(|l| l.1.is_empty() && l.0 != link && !path(&l.0).ends_with(".torrent"));
        let torrent = magnet.is_some() || file.is_some();
        Some(Hit {
            kind: match mime.split('/').next() {
                Some("audio") => Kind::Music,
                Some("video") => Kind::Video,
                _ => Kind::Other,
            },
            size: size.filter(|s| *s > 0 && !torrent), // of a torrent it is that small file
            page: page.and_then(|p| web(&p.0)),
            web: !torrent,
            title,
            link,
            ..Default::default()
        })
    };
    let all = doc
        .descendants()
        .filter(|n| is(n, "item") || is(n, "entry"));
    Ok((name, all.filter_map(hit).collect()))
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
            ..Default::default()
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
        let u = archive_url(
            &archive_words(&words("x\") OR identifier:(y*")),
            "downloads desc",
            9,
        );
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

    #[test]
    fn films_of_a_peertube_site() {
        let home = "https://films.example/";
        let body = br#"{"total":3,"data":[
            {"uuid":"a1-b2","name":"Spring\n- Open Movie","publishedAt":"2019-04-04T10:00:00Z","thumbnailPath":"/lazy/x.jpg"},
            {"uuid":"a2","name":"Not for everybody","nsfw":true},
            {"uuid":"../../x","name":"evil"}]}"#;
        let h = peertube_hits(home, body).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].link, "https://films.example/videos/watch/a1-b2");
        assert_eq!(
            (h[0].title.as_str(), h[0].year, h[0].film),
            ("Spring - Open Movie", Some(2019), true)
        );
        assert_eq!(
            h[0].picture.as_deref(),
            Some("https://films.example/lazy/x.jpg")
        );
        let f = |n: u32| {
            format!(r#"{{"resolution":{{"id":{n}}},"fileUrl":"https://f.example/{n}.mp4"}}"#)
        };
        let of = |files: &str| {
            film_in(format!(r#"{{"files":[{files}],"streamingPlaylists":[{{"playlistUrl":"https://f.example/m.m3u8"}}]}}"#).as_bytes())
        };
        assert_eq!(
            of(&[f(480), f(2160), f(1080)].join(",")).unwrap(),
            "https://f.example/1080.mp4"
        );
        assert_eq!(of(&f(2160)).unwrap(), "https://f.example/2160.mp4");
        assert_eq!(of("").unwrap(), "https://f.example/m.m3u8");
        assert!(film_in(br#"{"files":[{"fileUrl":"file:///c:/x"}]}"#).is_none());
        assert!(peertube_hits(home, b"<html>").is_err());
    }

    #[test]
    fn feeds_of_many_kinds() {
        let rss = format!(
            r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY x "y">]><rss version="2.0"><channel><title> My  list </title>
            <item><title>A talk</title><link>https://a.org/talk</link><enclosure url="https://a.org/t.mp3" type="audio/mpeg" length="77"/></item>
            <item><title>Linux</title><link>https://a.org/linux</link><enclosure url="https://a.org/l.torrent" type="application/x-bittorrent" length="9"/></item>
            <item><title>By magnet</title><link>magnet:?xt=urn:btih:{HASH}</link></item>
            <item><title>Only a page</title><link>https://a.org/page</link></item>
            <item><title>evil</title><enclosure url="file:///c:/x" type="audio/mpeg"/></item></channel></rss>"#
        );
        let (name, h) = feed_hits(rss.as_bytes()).unwrap();
        assert_eq!(clean(&name), "My list");
        let t: Vec<_> = h.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(t, ["A talk", "Linux", "By magnet"]);
        assert_eq!(
            (h[0].kind, h[0].size, h[0].web),
            (Kind::Music, Some(77), true)
        );
        assert_eq!(h[0].page.as_deref(), Some("https://a.org/talk"));
        assert_eq!((h[1].size, h[1].web), (None, false));
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>F</title><entry><title>E</title>
            <link href="https://a.org/e"/><link rel="enclosure" type="video/mp4" href="https://a.org/e.mp4"/></entry></feed>"#;
        let (_, h) = feed_hits(atom.as_bytes()).unwrap();
        assert_eq!(
            (h[0].link.as_str(), h[0].kind),
            ("https://a.org/e.mp4", Kind::Video)
        );
        assert!(feed_hits(b"<html></html>").is_err() && feed_hits(b"{}").is_err());
        // A few bytes that grow into gigabytes.
        let bomb = format!(
            "<!DOCTYPE rss [<!ENTITY a \"{}\">{}]><rss><channel><title>&j;</title></channel></rss>",
            "x".repeat(1000),
            "bcdefghij"
                .chars()
                .zip("abcdefghi".chars())
                .map(|(n, o)| format!("<!ENTITY {n} \"{}\">", format!("&{o};").repeat(10)))
                .collect::<String>()
        );
        assert!(feed_hits(bomb.as_bytes()).is_err());
    }

    #[test]
    fn what_people_paste() {
        assert!(
            asks("https://a.org/rss?q={q}")
                && asks("https://a.org/?s=%s")
                && !asks("https://a.org/%20")
        );
        assert_eq!(
            with_words("https://a.org/rss?q={q}&x=1", "big & ليل")
                .unwrap()
                .as_str(),
            "https://a.org/rss?q=big+%26+%D9%84%D9%8A%D9%84&x=1"
        );
        assert_eq!(with_scheme("a.org/feed"), "https://a.org/feed");
        assert_eq!(with_scheme("localhost:9117/x"), "http://localhost:9117/x");
        assert_eq!(with_scheme("192.168.1.5:9696"), "http://192.168.1.5:9696");
        let page = Url::parse("https://a.org/blog/").unwrap();
        let html = br#"<head><LINK rel=alternate type="application/rss+xml" title="x" href="../feed?a=1&amp;b=2"><link rel="stylesheet" href="x.css"><link type='application/atom+xml' href='/atom'></head>"#;
        let f: Vec<_> = feeds_of(&page, html).iter().map(Url::to_string).collect();
        assert_eq!(f, ["https://a.org/feed?a=1&b=2", "https://a.org/atom"]);
    }

    /// Answers with what lies under an address, and "not found" to the rest.
    async fn small_site(pages: &'static [(&'static str, &'static str)]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut b = vec![0; 8192];
                    let n = c.read(&mut b).await.unwrap_or(0);
                    let asked = String::from_utf8_lossy(&b[..n]).into_owned();
                    let path = asked.split(' ').nth(1).unwrap_or("/").to_string();
                    let found = pages
                        .iter()
                        .find(|p| path.starts_with(p.0) && (p.0 != "/" || path == "/"));
                    let (code, body) = found.map_or(("404 Not Found", ""), |p| ("200 OK", p.1));
                    let head = format!(
                        "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = c.write_all((head + body).as_bytes()).await;
                });
            }
        });
        at
    }

    #[tokio::test]
    async fn an_address_says_what_it_is() {
        const FEED: &str = "<rss><channel><title>Talks of the week</title><item><title>One</title>\
            <enclosure url='https://a.example/1.mp3' type='audio/mpeg' length='5'/></item></channel></rss>";
        let d = tempfile::tempdir().unwrap();
        let f = Finder::new(d.path().into());
        let detect = async |url: String| {
            f.detect(&Own {
                url,
                ..Default::default()
            })
            .await
        };

        let blog = small_site(&[
            (
                "/blog",
                "<html><link rel='alternate' type='application/rss+xml' href='/talks.xml'></html>",
            ),
            ("/talks.xml", FEED),
            ("/find?w=", FEED),
            ("/", "<html>hello</html>"),
        ])
        .await;
        // A page that names its feed, the feed itself, and one that searches by itself.
        let o = detect(format!("{blog}/blog")).await.unwrap();
        assert_eq!(
            (o.speaks, o.name.as_str()),
            (Speaks::Feed, "Talks of the week")
        );
        assert_eq!(o.url, format!("http://{blog}/talks.xml"));
        let place = Place::Own(o);
        assert_eq!(f.ask(&place, "one").await.unwrap().len(), 1);
        assert_eq!(
            f.ask(&place, "talks").await.unwrap().len(),
            1,
            "its own name"
        );
        assert!(f.ask(&place, "nothing").await.unwrap().is_empty());
        assert_eq!(
            detect(format!("http://{blog}/talks.xml"))
                .await
                .unwrap()
                .speaks,
            Speaks::Feed
        );
        let o = detect(format!("http://{blog}/find?w={{q}}")).await.unwrap();
        assert!(o.url.ends_with("{q}") && f.ask(&Place::Own(o), "any").await.unwrap().len() == 1);
        assert!(detect(blog).await.is_err(), "a page with nothing in it");

        let films = small_site(&[
            ("/api/v1/config", r#"{"instance":{"name":"Our films"}}"#),
            (
                "/api/v1/search/videos",
                r#"{"data":[{"uuid":"a-1","name":"Walk"}]}"#,
            ),
            (
                "/api/v1/videos/a-1",
                r#"{"files":[{"resolution":{"id":720},"fileUrl":"https://a.example/w.mp4"}]}"#,
            ),
            (
                "/",
                "<html><link rel='alternate' type='application/rss+xml' href='/feeds.xml'></html>",
            ),
            ("/feeds.xml", FEED),
        ])
        .await;
        let o = detect(films).await.unwrap();
        assert_eq!((o.speaks, o.name.as_str()), (Speaks::Peertube, "Our films"));
        let h = f.ask(&Place::Own(o), "walk").await.unwrap();
        assert!(h[0].film);
        assert_eq!(f.film(&h[0].link).await.unwrap(), "https://a.example/w.mp4");
        assert!(
            f.film("https://a.example/videos/watch/..%2fx")
                .await
                .is_err()
        );

        let jackett = small_site(&[("/all/api?t=caps", "<caps></caps>")]).await;
        let o = detect(format!("{jackett}/all")).await.unwrap();
        assert_eq!(o.speaks, Speaks::Torznab);
        let locked = small_site(&[("/all/api", "<error code='100' description='key'/>")]).await;
        assert_eq!(
            detect(format!("{locked}/all")).await,
            Err(Error::LoginRequired)
        );
    }
}
