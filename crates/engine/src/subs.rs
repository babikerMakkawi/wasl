//! Subtitles from OpenSubtitles.com, asked the way its makers want to be asked: over
//! their official address, with a key, and within the limits they set. A film is looked
//! for by its fingerprint first (then the times surely fit) and by its name.
//!
//! The site hears the fingerprint and the name of the film, so it is asked only when the
//! person wants it. The key goes nowhere else.

use crate::web::net::{self, Client, Opened, Session};
use serde_json::Value;
use std::time::Duration;
use url::Url;

pub const HOME: &str = "https://api.opensubtitles.com/api/v1";
/// Where a person gets a key, for nothing.
pub const KEYS: &str = "https://www.opensubtitles.com/en/consumers";
const WAIT: Duration = Duration::from_secs(20);
/// No subtitle is as large as this.
const LARGEST: usize = 8 << 20;
/// The fingerprint is made of this much at both ends of the film.
pub const ENDS: u64 = 64 << 10;

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// The site does not know the key.
    Key,
    /// It gives subtitles only to people who have signed in there.
    SignIn,
    /// No more for today. The text says when it goes on, if the site has said so.
    Limit(String),
    Site(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub file: u64,
    pub name: String,
    /// "ar", "en", "pt-br"
    pub language: String,
    pub count: u64,
    /// Made for exactly this file.
    pub exact: bool,
    /// With sounds written down, for people who do not hear them.
    pub sounds: bool,
    /// Translated by a program.
    pub machine: bool,
}

/// One subtitle, and how many more there are today.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub bytes: Vec<u8>,
    pub left: Option<i64>,
}

/// What the name of a film says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Title {
    pub words: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

impl Title {
    /// "Old.Show.S02E05.1080p.WEB.x264-GRP.mkv" -> Old Show, 2, 5
    pub fn read(name: &str) -> Self {
        let stem = match name.rsplit_once('.') {
            Some((a, b)) if (2..=4).contains(&b.len()) => a,
            _ => name,
        };
        let parts = stem.split(|c: char| c.is_whitespace() || "._-+[](){}".contains(c));
        let mut t = Title::default();
        let mut words: Vec<&str> = vec![];
        for p in parts.filter(|p| !p.is_empty()) {
            let low = p.to_ascii_lowercase();
            if let Some((s, e)) = episode(&low) {
                (t.season, t.episode) = (Some(s), Some(e));
                break;
            }
            let year = low.parse().ok().filter(|y| (1900..2100).contains(y));
            if let Some(y) = year.filter(|_| !words.is_empty()) {
                t.year = Some(y);
                break;
            }
            let lines = low.strip_suffix('p').or(low.strip_suffix('i'));
            let size = lines.is_some_and(|l| l.len() >= 3 && l.parse::<u32>().is_ok());
            let noise = [
                "4k", "uhd", "bluray", "brrip", "bdrip", "webrip", "web", "dvdrip", "hdtv", "x264",
                "x265", "h264", "h265", "hevc", "remux",
            ];
            if !words.is_empty() && (size || noise.contains(&low.as_str())) {
                break;
            }
            words.push(p);
        }
        t.words = words.join(" ");
        t
    }
}

/// "s02e05" or "2x05"
fn episode(s: &str) -> Option<(u32, u32)> {
    let (a, b) = match s.strip_prefix('s') {
        Some(rest) => rest.split_once('e')?,
        None => s.split_once('x')?,
    };
    let number = |s: &str| {
        let ok = (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        ok.then(|| s.parse().ok()).flatten()
    };
    Some((number(a)?, number(b)?))
}

/// The fingerprint that this site uses: the size, and all numbers of 8 bytes in the
/// first and the last 64 KB, added up. None: the file is too small for one.
pub fn fingerprint(size: u64, first: &[u8], last: &[u8]) -> Option<String> {
    if size < ENDS * 2 || first.len() as u64 != ENDS || last.len() as u64 != ENDS {
        return None;
    }
    let all = first
        .as_chunks::<8>()
        .0
        .iter()
        .chain(last.as_chunks::<8>().0);
    let sum = all.fold(size, |sum, c| sum.wrapping_add(u64::from_le_bytes(*c)));
    Some(format!("{sum:016x}"))
}

pub struct Site {
    base: String,
    client: Client,
    session: Session,
}

impl Site {
    pub fn new(key: &str) -> crate::Result<Self> {
        Self::at(HOME, key)
    }

    /// `base`: for tests, a server on this computer.
    pub fn at(base: &str, key: &str) -> crate::Result<Self> {
        Ok(Site {
            base: base.into(),
            client: Client::new(Duration::from_secs(15))?,
            session: Session {
                headers: vec![("Api-Key".into(), key.trim().into())],
                user_agent: Some(concat!("Thrust v", env!("CARGO_PKG_VERSION")).into()),
            },
        })
    }

    /// The best ones first: made for this file, then in the order of `languages`, then
    /// what most people took.
    pub async fn find(
        &self,
        hash: Option<&str>,
        title: &Title,
        languages: &[String],
    ) -> Result<Vec<Found>, Why> {
        let mut u = Url::parse(&format!("{}/subtitles", self.base)).map_err(|_| odd())?;
        {
            // In the order of the alphabet and in small letters, or the site sends us
            // somewhere else first.
            let mut q = u.query_pairs_mut();
            if let Some(e) = title.episode {
                q.append_pair("episode_number", &e.to_string());
            }
            let mut all: Vec<_> = languages.iter().map(|l| l.to_lowercase()).collect();
            all.sort();
            q.append_pair("languages", &all.join(","));
            if let Some(h) = hash {
                q.append_pair("moviehash", h);
            }
            if !title.words.is_empty() {
                q.append_pair("query", &title.words.to_lowercase());
            }
            if let Some(s) = title.season {
                q.append_pair("season_number", &s.to_string());
            }
            if let Some(y) = title.year {
                q.append_pair("year", &y.to_string());
            }
        }
        let o = self.client.get(&u, Some(&self.session), None, None, WAIT);
        let o = o.await.map_err(|t| match t {
            net::Trouble::Denied(401 | 403) => Why::Key,
            net::Trouble::Busy(_) => Why::Limit(String::new()),
            t => Why::Site(t.into_error().to_string()),
        })?;
        let body = whole(o).await?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| odd())?;
        let mut all: Vec<Found> = v["data"]
            .as_array()
            .ok_or_else(odd)?
            .iter()
            .filter_map(read)
            .collect();
        let place = |f: &Found| {
            let here = languages
                .iter()
                .position(|l| l.eq_ignore_ascii_case(&f.language));
            here.unwrap_or(usize::MAX)
        };
        all.sort_by_key(|f| (!f.exact, place(f), f.machine, std::cmp::Reverse(f.count)));
        Ok(all)
    }

    pub async fn take(&self, file: u64) -> Result<Taken, Why> {
        let u = Url::parse(&format!("{}/download", self.base)).map_err(|_| odd())?;
        let body = format!(r#"{{"file_id":{file},"sub_format":"srt"}}"#);
        let (code, body) = self
            .client
            .post(&u, &self.session, body, WAIT, LARGEST)
            .await
            .map_err(|e| Why::Site(e.to_string()))?;
        let v: Value = serde_json::from_slice(&body).unwrap_or_default();
        let said = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let link = match code {
            200 => Url::parse(&said("link")).map_err(|_| odd())?,
            401 => return Err(Why::SignIn),
            403 => return Err(Why::Key),
            // Makers of other programs have seen both.
            406 | 407 | 429 => return Err(Why::Limit(said("reset_time"))),
            c => return Err(Why::Site(format!("{c} {}", said("message")))),
        };
        let home = Url::parse(&self.base).map_err(|_| odd())?;
        let web = matches!(link.scheme(), "http" | "https");
        if !web || (net::is_public(&home) && !net::is_public(&link)) {
            return Err(odd());
        }
        // Another server, and it does not need the key.
        let o = self.client.get(&link, None, None, None, WAIT).await;
        let o = o.map_err(|t| Why::Site(t.into_error().to_string()))?;
        Ok(Taken {
            bytes: whole(o).await?,
            left: v["remaining"].as_i64(),
        })
    }
}

fn odd() -> Why {
    Why::Site("an unclear answer".into())
}

async fn whole(mut o: Opened) -> Result<Vec<u8>, Why> {
    let cut = || Why::Site("the connection was cut".into());
    let mut all = vec![];
    while let Some(b) = tokio::time::timeout(WAIT, o.resp.chunk())
        .await
        .map_err(|_| cut())?
        .map_err(|_| cut())?
    {
        all.extend_from_slice(&b);
        if all.len() > LARGEST {
            return Err(odd());
        }
    }
    Ok(all)
}

fn read(v: &Value) -> Option<Found> {
    let a = &v["attributes"];
    let file = &a["files"][0];
    // Some answers have 0 and 1, others false and true.
    let yes = |v: &Value| v.as_bool().unwrap_or(v.as_i64().unwrap_or(0) != 0);
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let name = text(&a["release"]).or_else(|| text(&file["file_name"]));
    Some(Found {
        file: file["file_id"].as_u64()?,
        name: name.unwrap_or_default(),
        language: text(&a["language"])?,
        count: a["download_count"].as_u64().unwrap_or(0),
        exact: yes(&a["moviehash_match"]),
        sounds: yes(&a["hearing_impaired"]),
        machine: yes(&a["machine_translated"]) || yes(&a["ai_translated"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_films() {
        let t = |n: &str| {
            let t = Title::read(n);
            (t.words, t.year, t.season, t.episode)
        };
        let w = |s: &str| s.to_string();
        assert_eq!(
            t("Old.Show.S02E05.1080p.WEB.x264-GRP.mkv"),
            (w("Old Show"), None, Some(2), Some(5))
        );
        assert_eq!(
            t("Old Show 2x05.avi"),
            (w("Old Show"), None, Some(2), Some(5))
        );
        assert_eq!(
            t("The.Big.Film.(1968).720p.mkv"),
            (w("The Big Film"), Some(1968), None, None)
        );
        assert_eq!(
            t("1917.2019.BluRay.mp4"),
            (w("1917"), Some(2019), None, None)
        );
        assert_eq!(t("Sintel 4k.mkv"), (w("Sintel"), None, None, None));
        assert_eq!(t("فيلم قديم.mp4"), (w("فيلم قديم"), None, None, None));
        assert_eq!(t("").0, "");
    }

    #[test]
    fn fingerprints() {
        let zero = vec![0u8; ENDS as usize];
        let size = ENDS * 3;
        assert_eq!(fingerprint(size, &zero, &zero).unwrap(), "0000000000030000");
        let mut one = zero.clone();
        (one[0], one[8], one[15]) = (1, 2, 0x80);
        // The sum runs over without stopping.
        assert_eq!(fingerprint(size, &one, &one).unwrap(), "0000000000030006");
        assert_eq!(fingerprint(100, &zero, &zero), None);
        assert_eq!(fingerprint(size, &zero[1..], &zero), None);
    }
}
