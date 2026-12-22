//! Joins the pieces of a streamed film into one ordinary file, with picture
//! and sound at the same time, also when they came separately.

use crate::error::{Error, Result};
use crate::film::mp4::{self, About, Kind, Sample, Track, Trouble, Writer};
use crate::film::ts::{self, Look, Unit};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Part {
    pub file: PathBuf,
    /// Only these bytes of the file.
    pub slice: Option<(u64, u64)>,
    pub seconds: f64,
    /// Counts the breaks in time before it.
    pub jump: u32,
    /// Which of the beginnings it needs.
    pub start: Option<usize>,
    /// Where it began in the file it was cut from.
    pub origin: u64,
}

impl Part {
    fn bytes(&self) -> std::io::Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let Some((from, to)) = self.slice else {
            return std::fs::read(&self.file);
        };
        let mut f = std::fs::File::open(&self.file)?;
        let mut b = vec![0; to.saturating_sub(from) as usize];
        f.seek(SeekFrom::Start(from))?;
        f.read_exact(&mut b)?;
        Ok(b)
    }
}

/// Pieces that follow each other: the film, or only its sound.
#[derive(Default)]
pub struct Strand {
    pub parts: Vec<Part>,
    pub starts: Vec<PathBuf>,
}

/// What the result is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Made {
    Mp4,
    M4a,
    /// Pieces that fit no MP4, one after another.
    Ts,
}

impl Made {
    pub fn ending(self) -> &'static str {
        match self {
            Made::Mp4 => "mp4",
            Made::M4a => "m4a",
            Made::Ts => "ts",
        }
    }
}

impl From<Trouble> for Error {
    fn from(t: Trouble) -> Self {
        match t {
            Trouble::Protected => Error::Protected,
            Trouble::Unsupported(s) => Error::BadStream(s.into()),
            Trouble::Damaged(s) => Error::BadServer(format!("a piece is damaged: {s}")),
        }
    }
}

type Start = Arc<Vec<(Track, Arc<Look>)>>;

/// Takes the units out of the pieces of one strand.
enum Feed {
    Mp4(HashMap<usize, Start>),
    Ts(Box<ts::Reader>),
    Sound(ts::Sound),
}

impl Feed {
    fn of(first: &[u8], part: &Part) -> mp4::Res<Self> {
        if part.start.is_some() {
            return Ok(Feed::Mp4(HashMap::new()));
        }
        Ok(match first {
            [0x47, ..] => Feed::Ts(Default::default()),
            [b'I', b'D', b'3', ..] | [0xFF, 0xF0 | 0xF1 | 0xF8 | 0xF9, ..] => {
                Feed::Sound(Default::default())
            }
            [_, _, _, _, b'f' | b'm' | b's', b't' | b'o', ..] => {
                return Err(Trouble::Unsupported("its beginning is missing"));
            }
            _ => return Err(Trouble::Unsupported("an unknown format")),
        })
    }

    fn read(&mut self, s: &Strand, part: &Part, b: &[u8], out: &mut Vec<Unit>) -> Result<()> {
        match self {
            Feed::Ts(r) => r.read(b, out)?,
            Feed::Sound(r) => {
                let (time, at) = ts::packed_start(b);
                r.read(b.get(at..).unwrap_or(&[]), time, out)?;
            }
            Feed::Mp4(starts) => {
                let n = part.start.unwrap_or(0);
                let start = match starts.entry(n) {
                    Entry::Occupied(e) => e.get().clone(),
                    Entry::Vacant(e) => {
                        let of = |t: Track| {
                            let a = &t.about;
                            let look = Arc::new(Look {
                                kind: a.kind,
                                scale: a.scale,
                                entry: a.entry.clone(),
                                width: a.width,
                                height: a.height,
                            });
                            (t, look)
                        };
                        let all = mp4::read_start(&std::fs::read(&s.starts[n])?)?;
                        let all = Arc::new(all.into_iter().map(of).collect::<Vec<_>>());
                        e.insert(all).clone()
                    }
                };
                let tracks: Vec<Track> = start.iter().map(|t| t.0.clone()).collect();
                let found = mp4::read_piece(b, &tracks, part.origin)?;
                for (samples, (track, look)) in found.into_iter().zip(start.iter()) {
                    out.extend(samples.into_iter().map(|s| Unit {
                        look: look.clone(),
                        sample: Sample {
                            time: s.time - track.skip,
                            ..s
                        },
                        data: b[s.at..s.at + s.size].to_vec(),
                    }));
                }
            }
        }
        Ok(())
    }

    fn flush(&mut self, out: &mut Vec<Unit>) -> Result<()> {
        if let Feed::Ts(r) = self {
            r.flush(out)?;
        }
        Ok(())
    }
}

fn seconds(u: &Unit, ticks: i64) -> f64 {
    ticks as f64 / u.look.scale as f64
}

/// When this piece begins and ends, by its own clock.
fn times(s: &Strand, i: usize) -> Result<Option<(f64, f64)>> {
    let part = &s.parts[i];
    let b = part.bytes()?;
    let mut feed = Feed::of(&b, part)?;
    let mut units = vec![];
    feed.read(s, part, &b, &mut units)?;
    feed.flush(&mut units)?;
    let shown = |u: &Unit| u.sample.time + u.sample.shift as i64;
    let first = units.iter().map(|u| seconds(u, shown(u)));
    let last = units
        .iter()
        .map(|u| seconds(u, shown(u) + u.sample.ticks as i64));
    Ok(first
        .min_by(f64::total_cmp)
        .zip(last.max_by(f64::total_cmp)))
}

/// For every stretch without a break: what its clock said at its beginning,
/// and where that is in the film.
type Anchors = HashMap<u32, (f64, f64)>;

fn anchors(strands: &[Strand]) -> Result<Vec<Anchors>> {
    /// The clock of MPEG-TS starts again after this many seconds.
    const DAY: f64 = (1u64 << 33) as f64 / 90_000.0;
    struct Stretch {
        clock: f64,
        long: f64,
        /// Where it should begin, adding up the lengths in the list.
        at: f64,
    }
    let mut all: Vec<BTreeMap<u32, Stretch>> = vec![];
    for s in strands {
        let (mut mine, mut at, mut i) = (BTreeMap::new(), 0.0, 0);
        while i < s.parts.len() {
            let jump = s.parts[i].jump;
            let more = s.parts[i..].iter().take_while(|p| p.jump == jump).count();
            let listed: f64 = s.parts[i..i + more].iter().map(|p| p.seconds).sum();
            if let Some((clock, first_end)) = times(s, i)? {
                let end = match more {
                    1 => first_end,
                    n => times(s, i + n - 1)?.map_or(first_end, |t| t.1),
                };
                let long = if end < clock { end + DAY } else { end } - clock;
                // Lengths in the list are rounded, but never by that much.
                let sane = (long - listed).abs() < 20.0;
                let long = if sane { long } else { listed };
                mine.insert(jump, Stretch { clock, long, at });
            }
            at += listed;
            i += more;
        }
        all.push(mine);
    }
    let jumps: BTreeSet<u32> = all.iter().flat_map(|m| m.keys().copied()).collect();
    let mut out = vec![Anchors::new(); all.len()];
    let mut free = 0.0f64;
    for j in jumps {
        // Picture and sound share one clock, so the earlier one counts for
        // both, and the next stretch waits until both are over.
        let both = || all.iter().filter_map(|m| m.get(&j));
        let clock = both().map(|s| s.clock).fold(f64::INFINITY, f64::min);
        let place = both().map(|s| s.at).fold(f64::INFINITY, f64::min).max(free);
        for (mine, out) in all.iter().zip(&mut out) {
            let Some(s) = mine.get(&j) else { continue };
            // Clocks that have nothing to do with each other.
            let clock = if s.clock - clock < 10.0 {
                clock
            } else {
                s.clock
            };
            out.insert(j, (clock, place));
            free = free.max(place + s.clock - clock + s.long);
        }
    }
    Ok(out)
}

/// Join everything into `to`. `stop` is asked now and then.
pub fn join(strands: &[Strand], to: &Path, stop: &dyn Fn() -> bool) -> Result<Made> {
    match into_mp4(strands, to, stop) {
        // Still better than nothing: such pieces may simply follow each other.
        Err(Error::BadStream(_)) if strands.len() == 1 && is_ts(&strands[0])? => {
            let mut out = BufWriter::with_capacity(1 << 20, std::fs::File::create(to)?);
            for p in &strands[0].parts {
                if stop() {
                    return Err(Error::Cancelled);
                }
                out.write_all(&p.bytes()?)?;
            }
            done(out)?;
            Ok(Made::Ts)
        }
        r => r,
    }
}

fn done(out: BufWriter<std::fs::File>) -> Result<()> {
    let f = out.into_inner().map_err(|e| Error::from(e.into_error()))?;
    Ok(f.sync_all()?)
}

fn is_ts(s: &Strand) -> Result<bool> {
    Ok(match s.parts.first().filter(|p| p.start.is_none()) {
        Some(p) => p.bytes()?.first() == Some(&0x47),
        None => false,
    })
}

struct Run<'a> {
    strand: &'a Strand,
    anchors: Anchors,
    feed: Option<Feed>,
    next: usize,
    /// Seconds of the film before the next piece.
    at: f64,
    jump: u32,
    /// Put right, because the clock of the pieces made no sense.
    correct: f64,
    /// The track for pictures and the one for sound, with their clocks.
    tracks: [Option<(usize, u32)>; 2],
}

type Out = Writer<BufWriter<std::fs::File>>;

fn into_mp4(strands: &[Strand], to: &Path, stop: &dyn Fn() -> bool) -> Result<Made> {
    let anchors = anchors(strands)?;
    let file = std::fs::File::create(to)?;
    let mut w = Writer::new(BufWriter::with_capacity(1 << 20, file))?;
    let mut runs: Vec<Run> = strands
        .iter()
        .zip(anchors)
        .map(|(strand, anchors)| Run {
            strand,
            anchors,
            feed: None,
            next: 0,
            at: 0.0,
            jump: strand.parts.first().map_or(0, |p| p.jump),
            correct: 0.0,
            tracks: [None, None],
        })
        .collect();
    let several = runs.len() > 1;
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        // The one that is behind, so that both lie next to each other.
        let open = runs.iter_mut().enumerate();
        let open = open.filter(|(_, r)| r.next < r.strand.parts.len());
        let Some((n, r)) = open.min_by(|a, b| a.1.at.total_cmp(&b.1.at)) else {
            break;
        };
        // With sound of its own, sound in the pictures would be there twice.
        let only = match (several, n) {
            (false, _) => None,
            (true, 0) => Some(Kind::Video),
            (true, _) => Some(Kind::Audio),
        };
        let part = &r.strand.parts[r.next];
        let b = part.bytes()?;
        let mut units = vec![];
        let mut feed = match r.feed.take() {
            Some(f) => f,
            None => Feed::of(&b, part)?,
        };
        if part.jump != r.jump {
            feed.flush(&mut units)?;
            put(r, &mut w, &mut units, only, None)?;
            r.jump = part.jump;
            r.correct = 0.0;
        }
        feed.read(r.strand, part, &b, &mut units)?;
        put(r, &mut w, &mut units, only, Some(r.at))?;
        r.at += part.seconds;
        r.next += 1;
        if r.next == r.strand.parts.len() {
            feed.flush(&mut units)?;
            put(r, &mut w, &mut units, only, None)?;
        }
        r.feed = Some(feed);
    }
    if w.is_empty() {
        let s = "there is no picture and no sound in it";
        return Err(Error::BadServer(s.into()));
    }
    let made = match w.only_sound() {
        true => Made::M4a,
        false => Made::Mp4,
    };
    done(w.finish()?.0)?;
    Ok(made)
}

/// Write the units at their place in the film.
fn put(
    r: &mut Run,
    w: &mut Out,
    units: &mut Vec<Unit>,
    only: Option<Kind>,
    expected: Option<f64>,
) -> Result<()> {
    let (clock, place) = r.anchors.get(&r.jump).copied().unwrap_or_default();
    let units = std::mem::take(units);
    if let (Some(want), Some(u)) = (expected, units.first()) {
        let is = seconds(u, u.sample.time) - clock + place + r.correct;
        // Lengths in the list are rounded, but never by that much.
        if (is - want).abs() > 20.0 {
            r.correct += want - is;
        }
    }
    let by = place - clock + r.correct;
    for u in units {
        let l = &u.look;
        if only.is_some_and(|k| k != l.kind) {
            continue;
        }
        let slot = &mut r.tracks[(l.kind == Kind::Audio) as usize];
        let (track, scale) = *slot.get_or_insert_with(|| {
            let about = About {
                kind: l.kind,
                scale: l.scale,
                entry: l.entry.clone(),
                width: l.width,
                height: l.height,
                language: *b"und",
            };
            (w.add_track(about), l.scale)
        });
        let mut s = u.sample;
        if scale != l.scale {
            let to = |t: i64| (t as i128 * scale as i128 / l.scale as i128) as i64;
            s.time = to(s.time);
            s.shift = to(s.shift as i64) as i32;
            s.ticks = to(s.ticks as i64) as u32;
        }
        s.time += (by * scale as f64).round() as i64;
        w.add(track, &l.entry, s, &u.data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(name: &str) -> PathBuf {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        here.join("tests/media").join(name)
    }
    fn strand(names: &[&str]) -> Strand {
        let part = |n: &&str| Part {
            file: media(n),
            slice: None,
            seconds: 2.0,
            jump: 0,
            start: None,
            origin: 0,
        };
        Strand {
            parts: names.iter().map(part).collect(),
            starts: vec![],
        }
    }
    const ALL: [&str; 5] = [
        "seg-001.ts",
        "seg-002.ts",
        "seg-003.ts",
        "seg-004.ts",
        "seg-005.ts",
    ];
    fn made(s: &[Strand]) -> (Made, Vec<u8>) {
        let d = tempfile::tempdir().unwrap();
        let to = d.path().join("out");
        let m = join(s, &to, &|| false).unwrap();
        (m, std::fs::read(to).unwrap())
    }

    #[test]
    fn ts_becomes_an_ordinary_mp4() {
        let (m, f) = made(&[strand(&ALL)]);
        assert_eq!(m, Made::Mp4);
        let t = mp4::tests::index(&f);
        assert_eq!((t[0].0, t[1].0), (Kind::Video, Kind::Audio));
        let end = |i: usize| t[i].2.last().unwrap().2 as f64 / t[i].1 as f64;
        assert!((7.0..9.5).contains(&end(0)), "{}", end(0));
        assert!((end(0) - end(1)).abs() < 0.8, "{}", end(1));
        // Every picture can be found by the index, and is complete.
        for s in &t[0].2 {
            let n = u32::from_be_bytes(f[s.0 as usize..][..4].try_into().unwrap());
            assert!(n + 4 <= s.1, "{n} {}", s.1);
        }
    }

    #[test]
    fn separate_sound_and_a_break_in_time() {
        // The same pieces as pictures and as sound. Then all of them again
        // after a break, where the clock begins anew.
        let twice: Vec<&str> = ALL.iter().chain(&ALL).copied().collect();
        let of = || {
            let mut s = strand(&twice);
            s.parts.iter_mut().skip(5).for_each(|p| p.jump = 1);
            s.parts[4].seconds = 0.5;
            s.parts[9].seconds = 0.5;
            s
        };
        let (_, f) = made(&[of(), of()]);
        let t = mp4::tests::index(&f);
        assert_eq!(t.len(), 2, "sound only once");
        let (_, one) = made(&[strand(&ALL)]);
        let one = mp4::tests::index(&one);
        for i in 0..2 {
            let half = one[i].2.len();
            assert_eq!(t[i].2.len(), half * 2);
            let again = t[i].2[half].2 as f64 / t[i].1 as f64;
            assert!((8.0..9.3).contains(&again), "{again}");
        }
        let apart = |n: usize| {
            let at = |i: usize| t[i].2[n * one[i].2.len()].2 as f64 / t[i].1 as f64;
            at(0) - at(1)
        };
        assert!((apart(0) - apart(1)).abs() < 0.002, "{}", apart(1));
    }

    #[test]
    fn a_fragmented_one_and_a_stop() {
        let whole = std::fs::read(media("both.mp4")).unwrap();
        let top = mp4::boxes(&whole).unwrap();
        let cut = top.iter().find(|b| &b.0 == b"moof").unwrap().1 - 8;
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::write(&a, &whole[..cut]).unwrap();
        std::fs::write(&b, &whole[cut..]).unwrap();
        let s = || Strand {
            parts: vec![Part {
                file: b.clone(),
                slice: None,
                seconds: 8.0,
                jump: 0,
                start: Some(0),
                origin: cut as u64,
            }],
            starts: vec![a.clone()],
        };
        let (m, f) = made(&[s()]);
        assert_eq!(m, Made::Mp4);
        assert!(mp4::tests::index(&f).iter().all(|t| t.2.len() > 5));
        let to = d.path().join("out");
        let r = join(&[s()], &to, &|| true);
        assert_eq!(r, Err(Error::Cancelled));
        std::fs::write(&b, b"<html>not a film</html>").unwrap();
        let r = join(&[s()], &to, &|| false);
        assert!(matches!(r, Err(Error::BadServer(_))), "{r:?}");
    }
}
