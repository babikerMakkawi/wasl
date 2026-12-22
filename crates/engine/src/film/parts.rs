//! Films of which a browser has seen only loose ends: files with the picture
//! alone, files with the sound alone, of this film and of others on the page.
//! Each file says itself what is in it and how long it is, so the right two can
//! be found without knowing the site.

use crate::error::{Error, Result};
use crate::film::hls::{Piece, Place};
use crate::film::mp4::{self, Kind, Track};
use crate::web::Options;
use crate::web::net::{Client, Session, Trouble};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use url::Url;

/// What the browser knows about a film that has no link of its own.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Given {
    /// A list that was written in the page.
    pub manifest: Option<String>,
    /// Files that its player has loaded.
    pub files: Vec<String>,
    /// How long the film is. 0: not known.
    pub seconds: f64,
    /// It was kept while it played.
    pub kept: Option<crate::film::kept::Kept>,
}

impl Given {
    pub fn is_empty(&self) -> bool {
        self.manifest.is_none() && self.files.is_empty() && self.kept.is_none()
    }
}

/// One file, judged by its first bytes.
#[derive(Debug)]
pub(crate) struct Found {
    pub url: Url,
    tracks: Vec<Track>,
    pub seconds: f64,
    /// Its pieces, if it is made for streaming.
    pub pieces: Option<Vec<Piece>>,
}

impl Found {
    fn has(&self, k: Kind) -> bool {
        self.tracks.iter().any(|t| t.about.kind == k)
    }
    /// The lines of the picture, as people name it: 720 also if it stands.
    pub fn height(&self) -> u32 {
        let v = self.tracks.iter().map(|t| &t.about);
        let v = v.map(|a| lines(a.width as u32, a.height as u32));
        v.max().unwrap_or(0)
    }
    /// A whole film that plays everywhere, about this long.
    pub fn is_ready(&self, seconds: f64) -> bool {
        self.pieces.is_none()
            && self.has(Kind::Video)
            && self.has(Kind::Audio)
            && self.common()
            && seconds > 0.0
            && near(self.seconds, seconds)
    }
    /// How much there is of it, as far as its index says. At the same size and
    /// length, more is better to look at and to listen to.
    fn bytes(&self) -> u64 {
        let of = |p: &Piece| p.place.range.map_or(0, |(a, b)| b.saturating_sub(a));
        self.pieces.iter().flatten().map(of).sum()
    }
    /// The picture of a film of this length, with or without its sound.
    pub fn shows(&self, seconds: f64) -> bool {
        self.has(Kind::Video) && (seconds <= 0.0 || near(self.seconds, seconds))
    }
    pub fn common(&self) -> bool {
        let known = [b"avc1", b"avc3", b"mp4a"];
        let name = |t: &Track| t.about.entry.get(4..8).map(|n| n.to_vec());
        let all = self.tracks.iter().filter_map(name);
        all.into_iter().all(|n| known.iter().any(|k| n == *k))
    }
}

/// A film that stands upright is named by its shorter side, too.
pub(crate) fn lines(width: u32, height: u32) -> u32 {
    match width {
        0 => height,
        w => w.min(height),
    }
}

/// Two lengths in seconds that can be of the same film.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= (b * 0.02).clamp(0.6, 3.0)
}

/// Bytes `from` to `to` of a file, or fewer if it ends before.
pub(crate) async fn bytes(
    client: &Client,
    session: &Session,
    u: &Url,
    (from, to): (u64, u64),
    opts: &Options,
    stop: &CancellationToken,
) -> Result<Vec<u8>> {
    let mut tries = 0;
    loop {
        let r = tokio::select! {
            _ = stop.cancelled() => return Err(Error::Cancelled),
            r = once(client, session, u, (from, to), opts) => r,
        };
        tries += 1;
        match r {
            Ok(b) => return Ok(b),
            Err(Trouble::Fatal(e)) => return Err(e),
            // For addresses like these every "no" means: too old.
            Err(Trouble::Denied(403 | 404 | 410)) => return Err(Error::LinkExpired),
            Err(t) if tries >= 5 => return Err(t.into_error()),
            Err(_) => tokio::time::sleep(Duration::from_millis(300 << tries)).await,
        }
    }
}

async fn once(
    client: &Client,
    session: &Session,
    u: &Url,
    (from, to): (u64, u64),
    opts: &Options,
) -> std::result::Result<Vec<u8>, Trouble> {
    let range = Some((from, Some(to)));
    let wait = opts.answer_timeout;
    let mut o = client.get(u, Some(session), range, None, wait).await?;
    // A server that knows no parts begins at the beginning.
    let mut skip = if o.status.as_u16() == 206 { 0 } else { from };
    let want = (to - from) as usize;
    let mut b = vec![];
    while b.len() < want {
        let c = tokio::time::timeout(opts.silence_timeout, o.resp.chunk()).await;
        let Ok(Ok(c)) = c else {
            return Err(Trouble::Cut);
        };
        let Some(c) = c else { break };
        let cut = skip.min(c.len() as u64);
        skip -= cut;
        b.extend(&c[cut as usize..]);
    }
    b.truncate(want);
    Ok(b)
}

/// The pieces of a file, by its index. `at`: where the index is in the file.
pub(crate) fn by_index(
    b: &[u8],
    at: u64,
    url: &Url,
    start: (u64, u64),
    jump: u32,
) -> Result<Option<Vec<Piece>>> {
    let Some(all) = mp4::read_index(b, at)? else {
        return Ok(None);
    };
    let place = |range| Place {
        url: url.clone(),
        range: Some(range),
        key: None,
    };
    let start = Arc::new(place(start));
    let one = |(from, to, seconds)| Piece {
        place: place((from, to)),
        seconds,
        start: Some(start.clone()),
        jump,
    };
    Ok(Some(all.into_iter().map(one).collect()))
}

/// Read as much of the beginning as is needed to know what it is.
pub(crate) async fn look(
    client: &Client,
    session: &Session,
    url: Url,
    jump: u32,
    opts: &Options,
    stop: &CancellationToken,
) -> Result<Found> {
    const FIRST: u64 = 48 << 10;
    /// The table of contents of a long ordinary film has a few megabytes.
    const MOST: u64 = 32 << 20;
    let mut b = bytes(client, session, &url, (0, FIRST), opts, stop).await?;
    let mut tops = mp4::tops(&b);
    let moov = tops.iter().find(|t| &t.0 == b"moov").map(|t| t.2);
    // The index, if there is one, comes right behind it.
    let need = moov.map(|end| end + (64 << 10)).unwrap_or(0);
    if moov.is_some_and(|end| end > b.len() as u64) && need <= MOST {
        b = bytes(client, session, &url, (0, need), opts, stop).await?;
        tops = mp4::tops(&b);
    }
    // Many ordinary files have it at the end, behind all the data.
    if moov.is_none()
        && let Some(end) = tops.last().filter(|t| &t.0 == b"mdat").map(|t| t.2)
    {
        b = bytes(
            client,
            session,
            &url,
            (end, end.saturating_add(MOST)),
            opts,
            stop,
        )
        .await?;
        tops = mp4::tops(&b);
    }
    let part = |t: &([u8; 4], u64, u64)| b.get(t.1 as usize..t.2 as usize);
    let moov = tops.iter().find(|t| &t.0 == b"moov");
    let Some((top, moov)) = moov.and_then(|t| Some((t, part(t)?))) else {
        return Err(Error::BadStream("it does not say what it is".into()));
    };
    let tracks = mp4::read_start(moov)?;
    let seconds = mp4::length(moov)?;
    let whole = |range, seconds| Piece {
        place: Place {
            url: url.clone(),
            range,
            key: None,
        },
        seconds,
        start: None,
        jump,
    };
    let mut found = Found {
        seconds,
        pieces: None,
        tracks,
        url: url.clone(),
    };
    if !mp4::in_fragments(moov)? {
        return Ok(found); // an ordinary film, to be fetched as it is
    }
    let start = (0, top.2);
    let index = tops.iter().find(|t| &t.0 == b"sidx");
    if let Some(i) = index
        && let Some(x) = part(i)
        && let Some(p) = by_index(x, i.1, &url, start, jump)?
    {
        found.seconds = p.iter().map(|p| p.seconds).sum();
        found.pieces = Some(p);
        return Ok(found);
    }
    // Without an index it has to come in one go.
    let mut one = whole(None, seconds);
    one.start = Some(Arc::new(Place {
        range: Some(start),
        ..one.place.clone()
    }));
    found.pieces = Some(vec![one]);
    Ok(found)
}

/// The picture and the sound that belong together.
pub(crate) fn pair(
    mut all: Vec<Found>,
    seconds: f64,
    height: Option<u32>,
) -> Result<(Found, Option<Found>)> {
    let pictures = || all.iter().filter(|f| f.has(Kind::Video));
    let many = pictures().any(|a| pictures().any(|b| !near(a.seconds, b.seconds)));
    let mine = |f: &Found| seconds <= 0.0 || near(f.seconds, seconds);
    if seconds <= 0.0 && many {
        return Err(Error::BadStream(
            "there are several on the page, and it is not clear which one".into(),
        ));
    }
    let fits = |f: &Found| height.is_none_or(|h| f.height() <= h);
    let worth = |f: &Found| {
        // Sound in the same file is worth more than a few lines.
        let sound = f.has(Kind::Audio);
        (fits(f), f.height(), f.common(), sound, f.bytes())
    };
    let best = (0..all.len())
        .filter(|i| all[*i].has(Kind::Video) && mine(&all[*i]))
        .max_by_key(|i| worth(&all[*i]));
    let Some(best) = best else {
        // Perhaps it is something to hear.
        let sound = all.iter().position(|f| mine(f) && seconds > 0.0);
        let i = sound.ok_or(Error::BadStream(
            "none of the files of this page is the film".into(),
        ))?;
        return Ok((all.swap_remove(i), None));
    };
    let picture = all.swap_remove(best);
    if picture.has(Kind::Audio) {
        return Ok((picture, None));
    }
    let sound = (0..all.len())
        .filter(|i| !all[*i].has(Kind::Video) && near(all[*i].seconds, picture.seconds))
        // Not the first one that came: players begin with the weakest.
        .max_by_key(|i| (all[*i].common(), all[*i].bytes(), *i));
    match sound {
        Some(i) => {
            let s = all.swap_remove(i);
            Ok((picture, Some(s)))
        }
        None => Ok((picture, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(name: &str, kinds: &[Kind], height: u16, codec: &[u8; 4], seconds: f64) -> Found {
        let track = |k: &Kind| {
            let entry = match k {
                Kind::Audio => b"mp4a",
                Kind::Video => codec,
            };
            Track::plain(*k, if *k == Kind::Video { height } else { 0 }, entry)
        };
        Found {
            url: Url::parse(&format!("https://a.com/{name}")).unwrap(),
            tracks: kinds.iter().map(track).collect(),
            seconds,
            pieces: Some(vec![]),
        }
    }
    const V: &[Kind] = &[Kind::Video];
    const A: &[Kind] = &[Kind::Audio];

    #[test]
    fn the_right_two_of_a_page_full() {
        let page = || {
            vec![
                film("other-360", V, 360, b"avc1", 12.0),
                film("other-sound", A, 0, b"mp4a", 12.0),
                film("mine-360", V, 360, b"avc1", 44.4),
                film("mine-1080", V, 1080, b"vp09", 44.478),
                film("mine-sound", A, 0, b"mp4a", 44.51),
                film("long-720", V, 720, b"avc1", 300.0),
            ]
        };
        let name = |f: &Found| f.url.path()[1..].to_string();
        let two = |r: Result<(Found, Option<Found>)>| {
            let (p, s) = r.unwrap();
            (name(&p), s.map(|s| name(&s)))
        };
        let sound = || Some("mine-sound".to_string());
        assert_eq!(
            two(pair(page(), 44.48, None)),
            ("mine-1080".into(), sound())
        );
        assert_eq!(
            two(pair(page(), 44.48, Some(480))),
            ("mine-360".into(), sound())
        );
        // A film without sound is one, too.
        assert_eq!(two(pair(page(), 300.4, None)), ("long-720".into(), None));
        // Never just any of them.
        assert!(pair(page(), 0.0, None).is_err() && pair(page(), 99.0, None).is_err());
        let both = vec![
            film("both", &[Kind::Video, Kind::Audio], 720, b"avc1", 9.0),
            film("sound", A, 0, b"mp4a", 9.0),
        ];
        assert_eq!(two(pair(both, 0.0, None)), ("both".into(), None));
        // Players begin with the weakest sound, and take a better one later.
        let sized = |mut f: Found, bytes: u64| {
            let place = Place {
                url: f.url.clone(),
                range: Some((100, 100 + bytes)),
                key: None,
            };
            let (seconds, start, jump) = (f.seconds, None, 0);
            f.pieces = Some(vec![Piece {
                place,
                seconds,
                start,
                jump,
            }]);
            f
        };
        let mut page = [
            film("picture", V, 720, b"avc1", 9.0),
            sized(film("middle", A, 0, b"mp4a", 9.0), 70_000),
            sized(film("best", A, 0, b"mp4a", 9.0), 140_000),
            sized(film("weak", A, 0, b"mp4a", 9.0), 50_000),
        ];
        for _ in 0..4 {
            page.rotate_left(1);
            let page = page.iter().map(|f| Found {
                url: f.url.clone(),
                tracks: f.tracks.clone(),
                seconds: f.seconds,
                pieces: f.pieces.clone(),
            });
            let best = Some("best".to_string());
            assert_eq!(
                two(pair(page.collect(), 9.0, None)),
                ("picture".into(), best)
            );
        }
    }
}
