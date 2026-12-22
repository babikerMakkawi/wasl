//! Reads the lists (`.m3u8`) that say which pieces a streamed film is made of.
//! RFC 8216. Only lists that are complete, and only protection that is none at
//! all: plain, or with a key that the list itself hands out to everybody.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use url::Url;

/// One size of the same film.
#[derive(Clone, Debug, PartialEq, Default, serde::Serialize)]
pub struct Quality {
    /// Lines of the picture, 1080 for example. 0: not known, or only sound.
    pub height: u32,
    /// Bits per second.
    pub rate: u64,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub url: Url,
    pub quality: Quality,
    pub fps: f64,
    /// H.264 and AAC, or nothing said about it: plays everywhere.
    pub common: bool,
    /// The group its sound comes from, if the sound is separate.
    pub audio: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Sound {
    pub group: String,
    pub default: bool,
    /// None: it is in the same pieces as the picture.
    pub url: Option<Url>,
}

#[derive(Clone, Debug, Default)]
pub struct Master {
    pub variants: Vec<Variant>,
    pub sounds: Vec<Sound>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub url: Url,
    pub iv: [u8; 16],
}

/// Bytes of the web: a whole address or a part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub url: Url,
    /// From, to.
    pub range: Option<(u64, u64)>,
    pub key: Option<Key>,
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub place: Place,
    pub seconds: f64,
    /// What has to be read before it, shared by many.
    pub start: Option<Arc<Place>>,
    /// Counts the breaks in time before it.
    pub jump: u32,
}

#[derive(Clone, Debug)]
pub enum List {
    Master(Master),
    Pieces(Vec<Piece>),
}

/// Does this look like such a list? Lists of songs look similar.
pub fn is_list(text: &[u8]) -> bool {
    let t = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    let t = &t[..t.len().min(64 << 10)];
    t.trim_ascii_start().starts_with(b"#EXTM3U") && t.windows(7).any(|w| w == b"#EXT-X-")
}

/// `NAME="a,b",OTHER=3`
fn attributes(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = s;
    while let Some((k, v)) = rest.split_once('=') {
        let (v, after) = match v.strip_prefix('"') {
            Some(q) => match q.split_once('"') {
                Some((v, a)) => (v, a.split_once(',').map_or("", |x| x.1)),
                None => (q, ""),
            },
            None => v.split_once(',').unwrap_or((v, "")),
        };
        out.insert(k.trim().to_ascii_uppercase(), v.trim().to_string());
        rest = after;
    }
    out
}

fn number16(s: &str) -> Option<[u8; 16]> {
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    if s.is_empty() || s.len() > 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(u128::from_str_radix(s, 16).ok()?.to_be_bytes())
}

/// Signs of protection, wherever they are in the text.
fn protected(text: &str) -> bool {
    let key = |l: &str| {
        let rest = l
            .strip_prefix("#EXT-X-KEY:")
            .or_else(|| l.strip_prefix("#EXT-X-SESSION-KEY:"));
        let Some(rest) = rest else { return false };
        let a = attributes(rest);
        let get = |k: &str| a.get(k).map_or("", |v| v);
        let plain = matches!(get("KEYFORMAT"), "" | "identity");
        let method = get("METHOD");
        method != "NONE" && (!plain || method != "AES-128" || get("URI").starts_with("skd:"))
    };
    text.lines().map(str::trim).any(key) || text.contains("#EXT-X-FAXS-CM")
}

/// Dolby sound and newer pictures need extra parts that many computers lack.
pub(crate) fn is_common(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    ["avc1", "avc3", "mp4a"].iter().any(|k| c.starts_with(k))
}

fn bad(s: &str) -> Error {
    Error::BadServer(format!("its list is broken: {s}"))
}

/// `50@100`: how many bytes, and from where.
fn part(s: &str) -> Result<(u64, Option<u64>)> {
    let number = |s: &str| s.trim().parse::<u64>().map_err(|_| bad("a bad part"));
    Ok(match s.split_once('@') {
        Some((n, from)) => (number(n)?, Some(number(from)?)),
        None => (number(s)?, None),
    })
}

fn span(from: u64, n: u64) -> Result<(u64, u64)> {
    Ok((from, from.checked_add(n).ok_or(bad("a bad part"))?))
}

/// `at`: where the list really came from, after all redirects.
pub fn read(text: &str, at: &Url) -> Result<List> {
    let text = text.trim_start_matches('\u{feff}');
    if protected(text) {
        return Err(Error::Protected);
    }
    let link = |s: &str| {
        let u = at.join(s.trim()).map_err(|_| bad("a bad address"))?;
        match u.scheme() {
            "http" | "https" => Ok(u),
            _ => Err(bad("an address that is not on the web")),
        }
    };
    let mut names: Vec<(String, String)> = vec![];
    let mut master = Master::default();
    let mut pieces: Vec<Piece> = vec![];
    let mut stream: Option<HashMap<String, String>> = None;
    let (mut seconds, mut range, mut gap) = (None, None, false);
    let mut key: Option<(Url, Option<[u8; 16]>)> = None;
    let mut start = None;
    let (mut number, mut jump, mut ended) = (0u64, 0, false);
    // Where the last part of each address ended.
    let mut ends: HashMap<Url, u64> = HashMap::new();
    // Without a number of its own, a key is turned by the number of the piece.
    let turned = |key: &Option<(Url, Option<[u8; 16]>)>, number: u64| {
        key.as_ref().map(|(u, iv)| Key {
            url: u.clone(),
            iv: iv.unwrap_or((number as u128).to_be_bytes()),
        })
    };
    for line in text.lines().map(str::trim) {
        let mut line = line.to_string();
        for (k, v) in &names {
            line = line.replace(&format!("{{${k}}}"), v);
        }
        let line = line.as_str();
        let tag = |t: &str| line.strip_prefix(t);
        if line.is_empty() {
            continue;
        }
        if let Some(a) = tag("#EXT-X-DEFINE:") {
            let a = attributes(a);
            if let (Some(k), Some(v)) = (a.get("NAME"), a.get("VALUE")) {
                names.push((k.clone(), v.clone()));
            } else if let Some(k) = a.get("QUERYPARAM") {
                let v = at.query_pairs().find(|(n, _)| n == k);
                let v = v.ok_or(bad("a name without a value"))?;
                names.push((k.clone(), v.1.into_owned()));
            }
        } else if let Some(a) = tag("#EXT-X-STREAM-INF:") {
            stream = Some(attributes(a));
        } else if let Some(a) = tag("#EXT-X-MEDIA:") {
            let a = attributes(a);
            if a.get("TYPE").is_some_and(|t| t == "AUDIO") {
                master.sounds.push(Sound {
                    group: a.get("GROUP-ID").cloned().unwrap_or_default(),
                    default: a.get("DEFAULT").is_some_and(|d| d == "YES"),
                    url: a.get("URI").map(|u| link(u)).transpose()?,
                });
            }
        } else if let Some(v) = tag("#EXT-X-MEDIA-SEQUENCE:") {
            number = v.trim().parse().map_err(|_| bad("a bad number"))?;
        } else if let Some(v) = tag("#EXTINF:") {
            let v = v.split(',').next().unwrap_or("").trim();
            let v: f64 = v.parse().map_err(|_| bad("a bad length"))?;
            if !v.is_finite() {
                return Err(bad("a bad length"));
            }
            seconds = Some(v.clamp(0.0, 86_400.0));
        } else if let Some(v) = tag("#EXT-X-BYTERANGE:") {
            range = Some(part(v)?);
        } else if line == "#EXT-X-DISCONTINUITY" {
            jump += 1;
        } else if line == "#EXT-X-GAP" {
            gap = true;
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if let Some(a) = tag("#EXT-X-KEY:") {
            let a = attributes(a);
            // Other methods than these two were refused above.
            key = None;
            if a.get("METHOD").is_some_and(|m| m == "AES-128") {
                let u = link(a.get("URI").ok_or(bad("a key without an address"))?)?;
                let iv = match a.get("IV") {
                    Some(v) => Some(number16(v).ok_or(bad("a bad key"))?),
                    None => None,
                };
                key = Some((u, iv));
            }
        } else if let Some(a) = tag("#EXT-X-MAP:") {
            let a = attributes(a);
            let url = link(a.get("URI").ok_or(bad("a beginning without an address"))?)?;
            let range = match a.get("BYTERANGE") {
                Some(r) => {
                    let (n, from) = part(r)?;
                    Some(span(from.unwrap_or(0), n)?)
                }
                None => None,
            };
            let key = turned(&key, number);
            start = Some(Arc::new(Place { url, range, key }));
        } else if line.starts_with('#') {
            continue;
        } else if let Some(a) = stream.take() {
            let get = |k: &str| a.get(k).map(|v| v.as_str());
            let size = get("RESOLUTION").and_then(|r| r.split_once(['x', 'X']));
            let rate = get("AVERAGE-BANDWIDTH").or(get("BANDWIDTH"));
            let fps = get("FRAME-RATE").and_then(|f| f.parse().ok());
            master.variants.push(Variant {
                url: link(line)?,
                quality: Quality {
                    height: size.map_or(0, |s| {
                        let side = |s: &str| s.trim().parse().unwrap_or(0);
                        crate::film::parts::lines(side(s.0), side(s.1))
                    }),
                    rate: rate.and_then(|r| r.parse().ok()).unwrap_or(0),
                },
                fps: fps.unwrap_or(0.0),
                common: get("CODECS").is_none_or(|c| c.split(',').all(is_common)),
                audio: a.get("AUDIO").cloned(),
            });
        } else if let Some(seconds) = seconds.take() {
            if std::mem::take(&mut gap) {
                return Err(bad("a piece is missing in it"));
            }
            let url = link(line)?;
            let range = match range.take() {
                Some((n, from)) => {
                    let from = from.or_else(|| ends.get(&url).copied()).unwrap_or(0);
                    let s = span(from, n)?;
                    ends.insert(url.clone(), s.1);
                    Some(s)
                }
                None => None,
            };
            let key = turned(&key, number);
            pieces.push(Piece {
                place: Place { url, range, key },
                seconds,
                start: start.clone(),
                jump,
            });
            number = number.wrapping_add(1);
            if pieces.len() > 200_000 {
                return Err(bad("it has no end"));
            }
        }
    }
    if !master.variants.is_empty() {
        return Ok(List::Master(master));
    }
    if !ended {
        return Err(Error::LiveStream);
    }
    if pieces.is_empty() {
        return Err(bad("it is empty"));
    }
    Ok(List::Pieces(pieces))
}

impl Master {
    /// The sizes to choose from, best first, each height once.
    pub fn qualities(&self) -> Vec<Quality> {
        let mut all: Vec<_> = self.variants.iter().map(|v| v.quality.clone()).collect();
        all.sort_by_key(|q| std::cmp::Reverse((q.height, q.rate)));
        all.dedup_by_key(|q| match q.height {
            0 => (0, q.rate),
            h => (h, 0),
        });
        // Beside real pictures, one with only sound is no size of the film.
        if all.first().is_some_and(|q| q.height > 0) {
            all.retain(|q| q.height > 0);
        }
        all
    }

    /// The best one that is not higher than asked, and its separate sound.
    pub fn choose(&self, height: Option<u32>) -> (&Variant, Option<&Sound>) {
        // At the same size, what plays everywhere beats a few more bits.
        let rest = |v: &&Variant| (v.common, v.quality.rate, (v.fps * 100.0) as u64);
        let worth = |v: &&Variant| (v.quality.height, rest(v));
        let smallest = |v: &&Variant| (std::cmp::Reverse(v.quality.height), rest(v));
        let fits = |v: &&Variant| height.is_none_or(|h| v.quality.height <= h);
        let pictures = || self.variants.iter().filter(|v| v.quality.height > 0);
        let best = pictures()
            .filter(fits)
            .max_by_key(worth)
            .or_else(|| pictures().max_by_key(smallest))
            .or_else(|| self.variants.iter().max_by_key(worth))
            .expect("a master list has at least one");
        let sounds = || {
            let mine = |s: &&Sound| Some(&s.group) == best.audio.as_ref();
            self.sounds.iter().filter(mine)
        };
        let sound = sounds().find(|s| s.default).or_else(|| sounds().next());
        (best, sound.filter(|s| s.url.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> Url {
        Url::parse("https://a.com/film/list.m3u8?token=x%20y").unwrap()
    }
    fn pieces(t: &str) -> Vec<Piece> {
        match read(t, &at()).unwrap() {
            List::Pieces(p) => p,
            l => panic!("{l:?}"),
        }
    }

    #[test]
    fn a_key_holds_until_the_next_one() {
        let p = pieces(
            "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-KEY:METHOD=AES-128,URI=\"k1\"\n\
             #EXTINF:4.0,\na.ts\n#EXTINF:4,\nb.ts\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"https://k.com/2?a=1,b\",IV=0x10\n#EXTINF:4,x\nc.ts\n\
             #EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:2.5,\n/d.ts\n#EXT-X-ENDLIST\n",
        );
        let key = |i: usize| {
            let k = p[i].place.key.clone();
            k.map(|k| (k.url.to_string(), k.iv[15]))
        };
        assert_eq!(key(0), Some(("https://a.com/film/k1".into(), 7)));
        assert_eq!(key(1), Some(("https://a.com/film/k1".into(), 8)));
        assert_eq!(key(2), Some(("https://k.com/2?a=1,b".into(), 16)));
        assert_eq!(key(3), None);
        assert_eq!((p[2].jump, p[3].jump), (0, 1));
        assert_eq!(p[3].place.url.as_str(), "https://a.com/d.ts");
        assert_eq!(p[3].seconds, 2.5);
    }

    #[test]
    fn parts_of_one_file() {
        let p = pieces(
            "#EXTM3U\n#EXT-X-DEFINE:NAME=\"n\",VALUE=\"all\"\n\
             #EXT-X-MAP:URI=\"{$n}.mp4\",BYTERANGE=\"100@0\"\n#EXTINF:4,\n#EXT-X-BYTERANGE:50@100\n\
             all.mp4\n#EXTINF:4,\n#EXT-X-BYTERANGE:60\nall.mp4\n#EXT-X-ENDLIST",
        );
        let start = p[0].start.as_ref().unwrap();
        assert_eq!(start.range, Some((0, 100)));
        assert_eq!(p[0].place.url, start.url);
        assert_eq!(p[0].place.range, Some((100, 150)));
        assert_eq!(p[1].place.range, Some((150, 210)));
        assert!(Arc::ptr_eq(start, p[1].start.as_ref().unwrap()));
    }

    const MASTER: &str = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",LANGUAGE=\"en\",URI=\"en.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"عربي\",LANGUAGE=\"ar\",DEFAULT=YES,URI=\"ar.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"x\",URI=\"s.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,AUDIO=\"a\"\nlow.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080,CODECS=\"avc1.64,mp4a.40\",AUDIO=\"a\"\nhigh.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhigh2.m3u8\n\
        #EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=9,URI=\"x\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40\"\nsound.m3u8\n";

    #[test]
    fn choosing_a_size() {
        let List::Master(m) = read(MASTER, &at()).unwrap() else {
            panic!()
        };
        let sizes: Vec<_> = m.qualities().iter().map(|q| q.height).collect();
        assert_eq!(sizes, [1080, 360]);
        let pick = |h| {
            let (v, s) = m.choose(h);
            let file = |u: &Url| u.path().rsplit('/').next().unwrap().to_string();
            (file(&v.url), s.map(|s| file(s.url.as_ref().unwrap())))
        };
        assert_eq!(pick(None), ("high.m3u8".into(), Some("ar.m3u8".into())));
        assert_eq!(pick(Some(720)).0, "low.m3u8");
        // Nothing is that small: the smallest.
        assert_eq!(pick(Some(100)).0, "low.m3u8");
    }

    /// As in Apple's own example: three kinds of sound for each size.
    #[test]
    fn sound_that_plays_everywhere() {
        let mut t = "#EXTM3U\n".to_string();
        for (group, codec, rate) in [("a", "mp4a.40.2", 12), ("b", "ac-3", 15), ("c", "ec-3", 13)] {
            t += &format!(
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"{group}\",DEFAULT=YES,URI=\"{group}.m3u8\"\n"
            );
            for height in [432, 1080] {
                t += &format!(
                    "#EXT-X-STREAM-INF:BANDWIDTH={},CODECS=\"avc1.64001e,{codec}\",RESOLUTION=4000x{height},AUDIO=\"{group}\"\n{height}{group}.m3u8\n",
                    rate * height
                );
            }
        }
        // The largest size there is only in a newer format: size counts more.
        t += "#EXT-X-STREAM-INF:BANDWIDTH=9,CODECS=\"hvc1.2,mp4a.40.2\",RESOLUTION=4000x2160\n2160.m3u8\n";
        let List::Master(m) = read(&t, &at()).unwrap() else {
            panic!()
        };
        let pick = |h| m.choose(h).0.url.path().to_string();
        assert_eq!(pick(Some(1080)), "/film/1080a.m3u8");
        assert_eq!(pick(Some(100)), "/film/432a.m3u8");
        assert_eq!(pick(None), "/film/2160.m3u8");
        assert!(
            m.choose(Some(480))
                .1
                .unwrap()
                .url
                .as_ref()
                .unwrap()
                .path()
                .ends_with("a.m3u8")
        );
    }

    #[test]
    fn protected_and_live_ones_are_refused() {
        let with = |k: &str| {
            let t = format!("#EXTM3U\n{k}\n#EXTINF:4,\na.ts\n#EXT-X-ENDLIST");
            read(&t, &at()).map(|_| ())
        };
        for k in [
            "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"",
            "#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\",URI=\"data:x\"",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"skd://x\"",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"k\",KEYFORMAT=\"com.apple.streamingkeydelivery\"",
            "#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\"",
            // The plain one behind it does not make it better.
            "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"",
            "#EXT-X-KEY:METHOD=SOMETHING-NEW,URI=\"k\"",
        ] {
            assert_eq!(with(k), Err(Error::Protected), "{k}");
        }
        let plain = "#EXT-X-KEY:METHOD=AES-128,URI=\"k\",KEYFORMAT=\"identity\"";
        assert_eq!(with(plain), Ok(()));
        let live = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\na.ts\n";
        assert_eq!(read(live, &at()).map(|_| ()), Err(Error::LiveStream));
        assert!(with("#EXT-X-GAP").is_err());
        assert!(with("#EXT-X-MAP:URI=\"file:///c:/x\"").is_err());
    }

    #[test]
    fn what_is_a_list() {
        assert!(is_list(MASTER.as_bytes()));
        assert!(is_list(b"\xEF\xBB\xBF#EXTM3U\r\n#EXT-X-VERSION:3"));
        // A list of songs is an honest file.
        assert!(!is_list(b"#EXTM3U\n#EXTINF:3,A song\nsong.mp3") && !is_list(b"<html>"));
    }
}
