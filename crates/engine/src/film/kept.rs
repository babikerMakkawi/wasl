//! Films that a browser has kept while they were played: for sites that have no
//! file to fetch. What its player received is lying in a folder, in the order in
//! which it came. Here it is put into the order of the film, and only a film
//! without a hole is joined.

use crate::error::{Error, Result};
use crate::film::join::{Part, Strand};
use crate::film::mp4::{self, Track, Trouble};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The names are those of files in `folder`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Kept {
    pub id: String,
    /// Filled in by Thrust itself, never by a browser.
    pub folder: PathBuf,
    pub picture: Vec<String>,
    pub sound: Vec<String>,
}

/// A name that cannot leave its folder.
pub fn is_plain(name: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (1..=64).contains(&name.len()) && name.chars().all(ok)
}

/// One moment of the film, as it lies in a file.
#[derive(Clone, Debug)]
struct Bit {
    file: PathBuf,
    range: (u64, u64),
    start: usize,
    from: f64,
    to: f64,
}

/// Larger pieces than this are nonsense.
const LARGEST: u64 = 256 << 20;

struct Reader {
    file: File,
    size: u64,
}

impl Reader {
    fn bytes(&mut self, from: u64, to: u64) -> Result<Vec<u8>> {
        if to < from || to - from > LARGEST {
            return Err(Trouble::Damaged("a piece has an impossible size").into());
        }
        let mut b = vec![0; (to - from) as usize];
        self.file.seek(SeekFrom::Start(from))?;
        self.file.read_exact(&mut b)?;
        Ok(b)
    }
    /// Name and end of the box at `at`. None: it is cut off there.
    fn next(&mut self, at: u64) -> Result<Option<([u8; 4], u64)>> {
        let head = self.bytes(at, (at + 16).min(self.size))?;
        let Some((name, _, end)) = mp4::tops(&head).first().copied() else {
            return Ok(None);
        };
        Ok(at
            .checked_add(end)
            .filter(|e| *e <= self.size)
            .map(|e| (name, e)))
    }
}

/// Where one strand has been, and what was kept of it.
struct Found {
    bits: Vec<Bit>,
    starts: Vec<PathBuf>,
    /// Pieces that were broken off began here.
    cuts: Vec<f64>,
}

fn read(folder: &Path, names: &[String], mark: &str) -> Result<Found> {
    let mut starts: Vec<(Vec<u8>, Vec<Track>, PathBuf)> = vec![];
    let mut all: Vec<BTreeMap<i64, Bit>> = vec![];
    let mut now = None;
    let mut cuts = vec![];
    for name in names {
        if !is_plain(name) {
            return Err(Error::NothingToResume(name.clone()));
        }
        let path = folder.join(name);
        let file = File::open(&path).map_err(|_| Error::NothingToResume(name.clone()))?;
        let size = file.metadata()?.len();
        let mut r = Reader { file, size };
        let mut at = 0;
        // Where the next piece should begin. Not known: anywhere.
        let mut next = f64::MAX;
        while at < size {
            // What a player threw away in the middle ends like this.
            let Some((name, end)) = r.next(at)? else {
                cuts.push(next);
                break;
            };
            match &name {
                b"ftyp" | b"moov" => {
                    let mut to = end;
                    if &name == b"ftyp"
                        && let Some((b"moov", e)) = r.next(end)?.as_ref().map(|x| (&x.0, x.1))
                    {
                        to = e;
                    }
                    let b = r.bytes(at, to)?;
                    let same = starts.iter().position(|s| s.0 == b);
                    now = Some(match same {
                        Some(i) => i,
                        None => {
                            let file = folder.join(format!("{mark}-start{}", starts.len()));
                            let tracks = mp4::read_start(&b)?;
                            std::fs::write(&file, &b)?;
                            starts.push((b, tracks, file));
                            all.push(BTreeMap::new());
                            starts.len() - 1
                        }
                    });
                    at = to;
                    continue;
                }
                b"moof" => {}
                _ => {
                    at = end;
                    continue;
                }
            }
            let data = match end < size {
                true => r.next(end)?.filter(|x| &x.0 == b"mdat"),
                false => None,
            };
            let (Some((_, to)), Some(start)) = (data, now) else {
                cuts.push(next);
                at = end;
                continue;
            };
            let b = r.bytes(at, to)?;
            let tracks = &starts[start].1;
            let samples = mp4::read_piece(&b, tracks, at)?;
            for (s, t) in samples.iter().zip(tracks) {
                let (Some(first), Some(last)) = (s.first(), s.last()) else {
                    continue;
                };
                let secs = |t0: i64| t0 as f64 / t.about.scale as f64;
                let bit = Bit {
                    file: path.clone(),
                    range: (at, to),
                    start,
                    from: secs(first.time),
                    to: secs(last.time + last.ticks as i64),
                };
                next = bit.to;
                // The same moment again, after going back: the later one.
                all[start].insert((secs(first.time) * 1000.0) as i64, bit);
                break;
            }
            at = to;
        }
    }
    Ok(Found {
        cuts,
        bits: choose(all),
        starts: starts.into_iter().map(|s| s.2).collect(),
    })
}

/// The player may have changed the size in between. One size for the whole film
/// if there is one; the others only where it has a hole.
fn choose(mut all: Vec<BTreeMap<i64, Bit>>) -> Vec<Bit> {
    let long = |m: &BTreeMap<i64, Bit>| m.values().map(|b| b.to - b.from).sum::<f64>();
    all.sort_by(|a, b| long(b).total_cmp(&long(a)));
    let mut out: Vec<Bit> = vec![];
    for m in all {
        for b in m.into_values() {
            let covered: f64 = out
                .iter()
                .map(|o| (o.to.min(b.to) - o.from.max(b.from)).max(0.0))
                .sum();
            if covered < (b.to - b.from) * 0.2 {
                out.push(b);
            }
        }
        out.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    out
}

/// The first hole in it, in seconds.
fn hole(f: &Found, seconds: f64) -> Option<f64> {
    let mut at = 0.0f64;
    for b in &f.bits {
        // The first picture of many films comes a little late.
        if b.from > at + if at == 0.0 { 1.0 } else { 0.1 } {
            return Some(at);
        }
        at = at.max(b.to);
    }
    // Sound and picture seldom end in the same moment. But if a piece was broken
    // off there, it is the end that is missing.
    let near = |c: &f64| *c > at - 0.1;
    let late = match f.cuts.iter().copied().filter(near).min_by(f64::total_cmp) {
        None => 2.0,
        Some(f64::MAX) => 0.5,
        Some(_) => 0.1,
    };
    (at + late < seconds).then_some(at)
}

/// Where the first hole is, in seconds. None: the whole film is here.
pub fn missing(k: &Kept, seconds: f64) -> Result<Option<f64>> {
    if k.picture.is_empty() && k.sound.is_empty() {
        return Ok(Some(0.0));
    }
    let mut first = None::<f64>;
    for (names, mark) in [(&k.picture, "picture"), (&k.sound, "sound")] {
        if names.is_empty() {
            continue;
        }
        if let Some(at) = hole(&read(&k.folder, names, mark)?, seconds) {
            first = Some(first.map_or(at, |f| f.min(at)));
        }
    }
    Ok(first)
}

/// Everything in its order, ready to be joined. `seconds`: how long the film is.
pub fn strands(k: &Kept, seconds: f64) -> Result<Vec<Strand>> {
    let mut out = vec![];
    for (names, mark) in [(&k.picture, "picture"), (&k.sound, "sound")] {
        if names.is_empty() {
            continue;
        }
        let f = read(&k.folder, names, mark)?;
        if let Some(at) = hole(&f, seconds) {
            return Err(Error::BadStream(format!(
                "a part is missing at {}:{:02}",
                at as u64 / 60,
                at as u64 % 60
            )));
        }
        let parts = f.bits.iter().map(|b| Part {
            file: b.file.clone(),
            slice: Some(b.range),
            seconds: b.to - b.from,
            jump: 0,
            start: Some(b.start),
            origin: b.range.0,
        });
        out.push(Strand {
            parts: parts.collect(),
            starts: f.starts,
        });
    }
    if out.is_empty() {
        return Err(Error::BadStream("nothing was kept".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: &[u8] = include_bytes!("../../tests/media/only-picture.mp4");
    const SOUND: &[u8] = include_bytes!("../../tests/media/only-sound.mp4");

    fn kept(d: &Path, picture: &[&[u8]], sound: &[&[u8]]) -> Kept {
        let put = |name: &str, all: &[&[u8]]| -> Vec<String> {
            let one = |(i, b): (usize, &&[u8])| {
                let n = format!("{name}-{i}");
                std::fs::write(d.join(&n), b).unwrap();
                n
            };
            all.iter().enumerate().map(one).collect()
        };
        Kept {
            id: "one".into(),
            folder: d.into(),
            picture: put("v", picture),
            sound: put("a", sound),
        }
    }
    /// Where the pieces of a file begin.
    fn moofs(b: &[u8]) -> Vec<usize> {
        let all = mp4::tops(b).into_iter();
        all.filter(|t| &t.0 == b"moof")
            .map(|t| t.1 as usize)
            .collect()
    }

    #[test]
    fn as_it_came_and_after_going_back() {
        let d = tempfile::tempdir().unwrap();
        let at = moofs(PICTURE);
        assert!(at.len() >= 3);
        let whole = strands(&kept(d.path(), &[PICTURE], &[SOUND]), 3.3).unwrap();
        assert_eq!((whole.len(), whole[0].parts.len()), (2, at.len()));
        let to = d.path().join("out");
        let made = crate::film::join::join(&whole, &to, &|| false).unwrap();
        assert_eq!(made, crate::film::join::Made::Mp4);
        let good = mp4::tests::index(&std::fs::read(&to).unwrap());

        // Thrown away in the middle, then the rest, then the beginning again.
        let head = &PICTURE[..at[0]];
        let first = &PICTURE[..at[1] + 100];
        let rest = [head, &PICTURE[at[1]..]].concat();
        let again = [head, &PICTURE[at[0]..at[2]]].concat();
        let d = tempfile::tempdir().unwrap();
        let k = kept(d.path(), &[first, &rest, &again], &[SOUND]);
        let s = strands(&k, 3.3).unwrap();
        assert_eq!(s[0].parts.len(), at.len());
        let to = d.path().join("out");
        crate::film::join::join(&s, &to, &|| false).unwrap();
        let same = mp4::tests::index(&std::fs::read(&to).unwrap());
        let times = |x: &[(u64, u32, i64, i32, bool)]| x.iter().map(|s| s.2).collect::<Vec<_>>();
        assert_eq!(times(&good[0].2), times(&same[0].2));
        assert_eq!(good[1].2.len(), same[1].2.len());
    }

    #[test]
    fn a_hole_is_said_and_never_hidden() {
        let at = moofs(PICTURE);
        let d = tempfile::tempdir().unwrap();
        let without = [&PICTURE[..at[1]], &PICTURE[at[2]..]].concat();
        let r = strands(&kept(d.path(), &[&without], &[SOUND]), 3.3);
        let e = r.map(|_| ()).unwrap_err();
        assert!(e.to_string().contains("missing at 0:0"), "{e}");
        // It stopped before the end.
        let r = strands(&kept(d.path(), &[PICTURE], &[SOUND]), 60.0);
        assert!(
            r.map(|_| ())
                .unwrap_err()
                .to_string()
                .contains("missing at 0:03")
        );
        // Its last piece was broken off.
        let r = missing(&kept(d.path(), &[&PICTURE[..at[3] + 300]], &[SOUND]), 3.3);
        assert!(r.unwrap().is_some_and(|t| t > 2.5));
        let r = strands(&kept(d.path(), &[], &[]), 1.0);
        assert!(r.is_err());
        let mut k = kept(d.path(), &[PICTURE], &[]);
        k.picture = vec!["../v-0".into()];
        assert!(strands(&k, 3.3).is_err() && !is_plain("a/b") && !is_plain("") && !is_plain(".."));
    }

    #[test]
    fn damage_is_only_an_error() {
        let mut seed = 5u64;
        let d = tempfile::tempdir().unwrap();
        for _ in 0..150 {
            let mut b = PICTURE.to_vec();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let i = seed as usize % b.len();
                b[i] = (seed >> 40) as u8;
            }
            let _ = strands(&kept(d.path(), &[&b], &[SOUND]), 3.3);
        }
    }
}
