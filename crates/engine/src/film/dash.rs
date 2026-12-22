//! Reads the other kind of list for streamed films (MPEG-DASH, `.mpd`). Some
//! sites give it as a file, others write it into their page.
//!
//! Only complete films, and only such that everybody may read: a list that
//! speaks of protection is refused.

use crate::error::{Error, Result};
use crate::film::hls::{Piece, Place, is_common};
use crate::film::parts::lines;
use roxmltree::{Document, Node};
use std::sync::Arc;
use url::Url;

/// One size of the picture, or one kind of sound.
#[derive(Clone, Debug)]
pub struct Form {
    pub height: u32,
    pub rate: u64,
    /// Plays everywhere.
    pub common: bool,
    pub source: Source,
}

#[derive(Clone, Debug)]
pub enum Source {
    Pieces(Vec<Piece>),
    /// One file. Its own index says where the pieces are.
    Whole {
        url: Url,
        start: Option<(u64, u64)>,
        index: Option<(u64, u64)>,
    },
}

/// A stretch of the film. Most have one; more if something is put in between.
#[derive(Clone, Debug, Default)]
pub struct Stretch {
    pub pictures: Vec<Form>,
    pub sounds: Vec<Form>,
}

pub fn is_list(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    let head: String = t.chars().take(2000).collect();
    t.starts_with('<') && head.contains("<MPD")
}

fn bad(s: &str) -> Error {
    Error::BadServer(format!("its list is broken: {s}"))
}

/// `PT1H2M3.5S` in seconds.
fn seconds(s: &str) -> Option<f64> {
    let (days, time) = s.strip_prefix('P')?.split_once('T')?;
    let mut all = match days.strip_suffix('D') {
        Some(d) => d.parse::<f64>().ok()? * 86_400.0,
        None => 0.0,
    };
    let mut number = String::new();
    for c in time.chars() {
        let unit = match c {
            'H' => 3600.0,
            'M' => 60.0,
            'S' => 1.0,
            _ => {
                number.push(c);
                continue;
            }
        };
        all += std::mem::take(&mut number).parse::<f64>().ok()? * unit;
    }
    (all.is_finite() && all >= 0.0).then_some(all)
}

/// `0-798`: the last byte counts.
fn range(s: &str) -> Option<(u64, u64)> {
    let (a, b) = s.split_once('-')?;
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse::<u64>().ok()?);
    (a <= b).then_some((a, b.checked_add(1)?))
}

fn kids<'a>(n: Node<'a, 'a>, name: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    n.children().filter(move |c| c.has_tag_name_here(name))
}

trait Named {
    fn has_tag_name_here(&self, name: &str) -> bool;
}
impl Named for Node<'_, '_> {
    /// Whatever name space the list claims.
    fn has_tag_name_here(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

fn base(at: &Url, n: Node) -> Result<Url> {
    let said = kids(n, "BaseURL").next().and_then(|b| b.text());
    match said {
        Some(b) => link(at, b),
        None => Ok(at.clone()),
    }
}

fn link(at: &Url, s: &str) -> Result<Url> {
    let u = at.join(s.trim()).map_err(|_| bad("a bad address"))?;
    match u.scheme() {
        "http" | "https" => Ok(u),
        _ => Err(bad("an address that is not on the web")),
    }
}

/// `at`: where the list came from, or the page it was written in.
pub fn read(text: &str, at: &Url) -> Result<Vec<Stretch>> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let doc = Document::parse(text).map_err(|_| bad("it is not readable"))?;
    let mpd = doc.root_element();
    if !mpd.has_tag_name_here("MPD") {
        return Err(bad("it is something else"));
    }
    if doc
        .descendants()
        .any(|n| n.has_tag_name_here("ContentProtection"))
    {
        return Err(Error::Protected);
    }
    if mpd.attribute("type") == Some("dynamic") {
        return Err(Error::LiveStream);
    }
    let whole = mpd.attribute("mediaPresentationDuration").and_then(seconds);
    let at = base(at, mpd)?;
    let periods: Vec<Node> = kids(mpd, "Period").collect();
    let mut out = vec![];
    for (i, p) in periods.iter().enumerate() {
        let begin = p.attribute("start").and_then(seconds);
        let next = periods.get(i + 1);
        let next = next.and_then(|n| n.attribute("start")).and_then(seconds);
        let long = p
            .attribute("duration")
            .and_then(seconds)
            .or_else(|| Some(next.or(whole)? - begin.unwrap_or(0.0)))
            .filter(|l| *l > 0.0);
        let at = base(&at, *p)?;
        let mut s = Stretch::default();
        for set in kids(*p, "AdaptationSet") {
            let at = base(&at, set)?;
            for r in kids(set, "Representation") {
                let get = |k: &str| r.attribute(k).or_else(|| set.attribute(k));
                let side = |k| get(k).and_then(|v| v.parse().ok()).unwrap_or(0);
                let mime = get("mimeType").unwrap_or("");
                let what = get("contentType").unwrap_or("");
                let video = mime.starts_with("video/") || (mime.is_empty() && what == "video");
                let audio = mime.starts_with("audio/") || (mime.is_empty() && what == "audio");
                // WebM would need a writer of its own.
                if !(video || audio) || mime.ends_with("/webm") {
                    continue;
                }
                let from = [Some(*p), Some(set), Some(r)];
                let form = Form {
                    height: lines(side("width"), side("height")),
                    rate: get("bandwidth").and_then(|b| b.parse().ok()).unwrap_or(0),
                    common: get("codecs").is_none_or(|c| c.split(',').all(is_common)),
                    source: source(&base(&at, r)?, &from, r, long, i as u32)?,
                };
                if video {
                    s.pictures.push(form);
                } else {
                    s.sounds.push(form);
                }
            }
        }
        if !s.pictures.is_empty() || !s.sounds.is_empty() {
            out.push(s);
        }
    }
    if out.is_empty() {
        return Err(Error::BadStream(
            "there is nothing in it that fits an MP4".into(),
        ));
    }
    Ok(out)
}

/// Where the pieces of one form are. What is said further outside holds too.
fn source(
    at: &Url,
    from: &[Option<Node>],
    r: Node,
    long: Option<f64>,
    jump: u32,
) -> Result<Source> {
    let all = |name: &'static str| -> Vec<Node> {
        let inner = from.iter().rev().flatten();
        inner.filter_map(|n| kids(*n, name).next()).collect()
    };
    let templates = all("SegmentTemplate");
    let lists = all("SegmentList");
    let get = |of: &[Node], k: &str| -> Option<String> {
        of.iter().find_map(|n| n.attribute(k)).map(str::to_string)
    };
    if templates.is_empty() && lists.is_empty() {
        let b = all("SegmentBase");
        let begin = b.iter().find_map(|n| kids(*n, "Initialization").next());
        let begin = begin.and_then(|i| i.attribute("range")).and_then(range);
        return Ok(Source::Whole {
            url: at.clone(),
            start: begin,
            index: get(&b, "indexRange").as_deref().and_then(range),
        });
    }
    let of = if templates.is_empty() {
        &lists
    } else {
        &templates
    };
    let number = |k: &str, usual: u64| -> Result<u64> {
        match get(of, k) {
            Some(v) => v.trim().parse().map_err(|_| bad("a bad number")),
            None => Ok(usual),
        }
    };
    let scale = number("timescale", 1)?.max(1) as f64;
    let each = number("duration", 0)?;
    let first = number("startNumber", 1)?;
    let fill = |pattern: &str, n: u64, time: u64| -> String {
        let mut out = String::new();
        let mut rest = pattern;
        while let Some((before, after)) = rest.split_once('$') {
            out += before;
            let Some((name, after)) = after.split_once('$') else {
                out.push('$');
                rest = after;
                continue;
            };
            let (name, width) = name.split_once("%0").unwrap_or((name, ""));
            let width = width.trim_end_matches('d').parse().unwrap_or(1).min(20);
            match name {
                "" => out.push('$'),
                "RepresentationID" => out += r.attribute("id").unwrap_or(""),
                "Bandwidth" => out += r.attribute("bandwidth").unwrap_or(""),
                "Number" => out += &format!("{n:0width$}"),
                "Time" => out += &format!("{time:0width$}"),
                _ => {}
            }
            rest = after;
        }
        out + rest
    };
    // The pieces: when each begins and how long it is.
    let mut times: Vec<(u64, u64)> = vec![];
    const MOST: usize = 200_000;
    let line = of.iter().find_map(|n| kids(*n, "SegmentTimeline").next());
    if let Some(line) = line {
        let mut now = 0u64;
        for s in kids(line, "S") {
            let v = |k: &str| s.attribute(k).and_then(|v| v.trim().parse::<i64>().ok());
            now = v("t").map_or(now, |t| t.max(0) as u64);
            let d = v("d").filter(|d| *d > 0).ok_or(bad("a bad length"))? as u64;
            let again = match v("r").unwrap_or(0) {
                r if r >= 0 => r as u64,
                // As often as it fits.
                _ => {
                    let end = long.ok_or(bad("it has no end"))? * scale;
                    ((end - now as f64) / d as f64).ceil().max(1.0) as u64 - 1
                }
            };
            for _ in 0..=again {
                times.push((now, d));
                now = now.checked_add(d).ok_or(bad("a bad length"))?;
                if times.len() > MOST {
                    return Err(bad("it has no end"));
                }
            }
        }
    } else if each > 0 && !templates.is_empty() {
        let end = long.ok_or(bad("it has no end"))? * scale;
        let n = (end / each as f64 - 1e-6).ceil().max(1.0);
        if n > MOST as f64 {
            return Err(bad("it has no end"));
        }
        times = (0..n as u64).map(|i| (i * each, each)).collect();
    }
    let place = |url: Url, range| Place {
        url,
        range,
        key: None,
    };
    let piece = |place: Place, ticks: u64, start: &Option<Arc<Place>>| Piece {
        place,
        seconds: ticks as f64 / scale,
        start: start.clone(),
        jump,
    };
    if !templates.is_empty() {
        let media = get(&templates, "media").ok_or(bad("pieces without an address"))?;
        let start = match get(&templates, "initialization") {
            Some(p) => Some(Arc::new(place(link(at, &fill(&p, 0, 0))?, None))),
            None => None,
        };
        if times.is_empty() {
            return Err(bad("it has no pieces"));
        }
        let one = |(i, (t, d)): (usize, &(u64, u64))| {
            let u = link(at, &fill(&media, first + i as u64, *t))?;
            Ok(piece(place(u, None), *d, &start))
        };
        let all: Result<Vec<Piece>> = times.iter().enumerate().map(one).collect();
        return Ok(Source::Pieces(all?));
    }
    let near = lists[0];
    let part = |n: Node, url: &str, bytes: &str| -> Result<Place> {
        let u = match n.attribute(url) {
            Some(u) => link(at, u)?,
            None => at.clone(),
        };
        Ok(place(u, n.attribute(bytes).and_then(range)))
    };
    let start = lists.iter().find_map(|l| kids(*l, "Initialization").next());
    let start = match start {
        Some(i) => Some(Arc::new(part(i, "sourceURL", "range")?)),
        None => None,
    };
    let urls = kids(near, "SegmentURL").enumerate();
    let all: Result<Vec<Piece>> = urls
        .map(|(i, n)| {
            let d = times.get(i).map_or(each, |t| t.1);
            Ok(piece(part(n, "media", "mediaRange")?, d, &start))
        })
        .collect();
    let all = all?;
    if all.is_empty() {
        return Err(bad("it has no pieces"));
    }
    Ok(Source::Pieces(all))
}

/// The best one that is not higher than asked; at the same size the one that
/// plays everywhere.
pub fn choose(all: &[Form], height: Option<u32>) -> Option<&Form> {
    let rest = |f: &&Form| (f.common, f.rate);
    let fits = |f: &&Form| height.is_none_or(|h| f.height <= h);
    all.iter()
        .filter(fits)
        .max_by_key(|f| (f.height, rest(f)))
        .or_else(|| {
            all.iter()
                .max_by_key(|f| (std::cmp::Reverse(f.height), rest(f)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> Url {
        Url::parse("https://a.com/films/one/list.mpd?x=1").unwrap()
    }
    fn mpd(inside: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" type=\"static\" \
             mediaPresentationDuration=\"PT0H1M10.5S\">{inside}</MPD>"
        )
    }
    fn pieces(f: &Form) -> Vec<(String, f64)> {
        match &f.source {
            Source::Pieces(p) => {
                let path = |p: &Piece| (p.place.url.path().to_string(), p.seconds);
                p.iter().map(path).collect()
            }
            s => panic!("{s:?}"),
        }
    }

    /// As large video sites write it into their pages.
    #[test]
    fn whole_files_with_an_index() {
        let t = mpd("<Period><AdaptationSet contentType=\"video\">\
             <Representation id=\"1\" bandwidth=\"900\" codecs=\"vp09.00.40\" mimeType=\"video/mp4\" height=\"1080\">\
             <BaseURL>https://cdn.com/v1.mp4?a=1&amp;b=2</BaseURL>\
             <SegmentBase indexRange=\"799-938\"><Initialization range=\"0-798\"/></SegmentBase></Representation>\
             <Representation id=\"2\" bandwidth=\"500\" codecs=\"avc1.64\" mimeType=\"video/mp4\" height=\"720\">\
             <BaseURL>v2.mp4</BaseURL></Representation>\
             <Representation id=\"3\" bandwidth=\"700\" codecs=\"vp09.00\" mimeType=\"video/mp4\" height=\"720\">\
             <BaseURL>v3.mp4</BaseURL></Representation>\
             <Representation id=\"4\" bandwidth=\"7000\" codecs=\"vp9\" mimeType=\"video/webm\" height=\"2160\">\
             <BaseURL>v4.webm</BaseURL></Representation></AdaptationSet>\
             <AdaptationSet mimeType=\"audio/mp4\" codecs=\"mp4a.40.5\"><Representation id=\"5\" bandwidth=\"64\">\
             <BaseURL>a.mp4</BaseURL></Representation></AdaptationSet></Period>");
        assert!(is_list(&t) && !is_list("<html>") && !is_list("#EXTM3U"));
        let s = read(&t, &at()).unwrap().remove(0);
        assert_eq!((s.pictures.len(), s.sounds.len()), (3, 1));
        let Source::Whole { url, start, index } = &choose(&s.pictures, None).unwrap().source else {
            panic!()
        };
        assert_eq!(url.as_str(), "https://cdn.com/v1.mp4?a=1&b=2");
        assert_eq!((*start, *index), (Some((0, 799)), Some((799, 939))));
        // At the same size, the one that plays everywhere.
        let f = choose(&s.pictures, Some(800)).unwrap();
        assert!(f.common && f.height == 720);
    }

    #[test]
    fn patterns_and_time_lines() {
        let t = mpd(
            "<BaseURL>/media/</BaseURL><Period><AdaptationSet mimeType=\"video/mp4\">\
             <SegmentTemplate timescale=\"10\" startNumber=\"5\" initialization=\"$RepresentationID$/i.mp4\" \
             media=\"$RepresentationID$/$Number%05d$-$Time$.m4s\"><SegmentTimeline><S t=\"0\" d=\"200\" r=\"1\"/>\
             <S d=\"100\" r=\"-1\"/></SegmentTimeline></SegmentTemplate>\
             <Representation id=\"v\" bandwidth=\"9\" height=\"480\"/></AdaptationSet>\
             <AdaptationSet mimeType=\"audio/mp4\"><SegmentTemplate duration=\"30\" media=\"a$Number$$$.m4s\"/>\
             <Representation id=\"a\" bandwidth=\"1\"/></AdaptationSet></Period>",
        );
        let s = read(&t, &at()).unwrap().remove(0);
        let v = pieces(&s.pictures[0]);
        // 70.5 seconds: two of 20, then 10 as often as it fits.
        assert_eq!(v.len(), 6);
        assert_eq!(v[0], ("/media/v/00005-0.m4s".into(), 20.0));
        assert_eq!(v[2], ("/media/v/00007-400.m4s".into(), 10.0));
        let Source::Pieces(p) = &s.pictures[0].source else {
            panic!()
        };
        assert_eq!(p[0].start.as_ref().unwrap().url.path(), "/media/v/i.mp4");
        let a = pieces(&s.sounds[0]);
        assert_eq!((a.len(), a[2].0.as_str()), (3, "/media/a3$.m4s"));
    }

    #[test]
    fn lists_of_parts_and_stretches() {
        let period = |n: u32| {
            format!(
                "<Period start=\"PT{}S\"><AdaptationSet mimeType=\"video/mp4\"><Representation id=\"1\">\
                 <BaseURL>f{n}.mp4</BaseURL><SegmentList timescale=\"1\" duration=\"4\">\
                 <Initialization range=\"0-9\"/><SegmentURL mediaRange=\"10-19\"/>\
                 <SegmentURL mediaRange=\"20-39\"/></SegmentList></Representation></AdaptationSet></Period>",
                n * 8
            )
        };
        let all = read(&mpd(&(period(0) + &period(1))), &at()).unwrap();
        assert_eq!(all.len(), 2);
        let Source::Pieces(p) = &all[1].pictures[0].source else {
            panic!()
        };
        assert_eq!((p[1].place.range, p[1].jump), (Some((20, 40)), 1));
        assert_eq!(p[1].place.url.path(), "/films/one/f1.mp4");
        assert_eq!(p[0].start.as_ref().unwrap().range, Some((0, 10)));
    }

    #[test]
    fn refused() {
        let with = |s: &str| read(&mpd(s), &at()).map(|_| ());
        let set = |s: &str| {
            format!("<Period><AdaptationSet mimeType=\"video/mp4\">{s}</AdaptationSet></Period>")
        };
        let film = "<Representation id=\"1\"><BaseURL>a.mp4</BaseURL></Representation>";
        assert_eq!(with(&set(film)), Ok(()));
        assert_eq!(
            with(&set(&format!("<ContentProtection/>{film}"))),
            Err(Error::Protected)
        );
        let live = mpd(&set(film)).replace("static", "dynamic");
        assert_eq!(read(&live, &at()).map(|_| ()), Err(Error::LiveStream));
        for s in [
            "",
            "<Representation id=\"1\"><BaseURL>file:///c:/x</BaseURL></Representation>",
            "<Representation id=\"1\"><SegmentTemplate duration=\"0\" media=\"x\"/></Representation>",
            "<Representation id=\"1\"><SegmentTemplate media=\"x\"><SegmentTimeline><S d=\"0\"/></SegmentTimeline></SegmentTemplate></Representation>",
            "<Representation id=\"1\"><SegmentTemplate media=\"x\"><SegmentTimeline><S d=\"1\" r=\"99999999\"/></SegmentTimeline></SegmentTemplate></Representation>",
        ] {
            assert!(with(&set(s)).is_err(), "{s}");
        }
        assert!(read("<MPD", &at()).is_err() && read("<html/>", &at()).is_err());
        assert_eq!(seconds("P1DT1H0M0.5S"), Some(90_000.5));
        assert_eq!((seconds("soon"), range("9-3")), (None, None));
    }
}
