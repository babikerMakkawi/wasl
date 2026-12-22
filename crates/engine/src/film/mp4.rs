//! Reads the pieces of a fragmented MP4 and writes one ordinary MP4 file.
//! Nothing is encoded again: every picture and every bit of sound is copied as
//! it is, so this is fast and loses no quality.
//!
//! The pieces come from strangers, so every number in them is checked.

use std::io::{self, Seek, SeekFrom, Write};

/// Why a piece could not be used.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Protected by its provider (DRM).
    Protected,
    /// Nothing wrong with it, but we cannot put this into an MP4.
    Unsupported(&'static str),
    Damaged(&'static str),
}

pub type Res<T> = std::result::Result<T, Trouble>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Video,
    Audio,
}

/// One picture, or a few milliseconds of sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Where its bytes are in the piece it came from.
    pub at: usize,
    pub size: usize,
    /// When it is decoded, in ticks of its track.
    pub time: i64,
    /// Shown this much later than it is decoded.
    pub shift: i32,
    pub ticks: u32,
    /// Playing can begin here.
    pub key: bool,
}

/// What a player has to know about a track before the first sample.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub kind: Kind,
    /// Ticks per second.
    pub scale: u32,
    /// A complete sample entry: `avc1`, `mp4a`, `hvc1`...
    pub entry: Vec<u8>,
    pub width: u16,
    pub height: u16,
    /// Three letters, as in ISO 639.
    pub language: [u8; 3],
}

// ---------------------------------------------------------------- reading

fn be32(b: &[u8], at: usize) -> Res<u32> {
    let v = b.get(at..at.saturating_add(4));
    let v = v.ok_or(Trouble::Damaged("a box is cut off"))?;
    Ok(u32::from_be_bytes(v.try_into().unwrap()))
}
fn be64(b: &[u8], at: usize) -> Res<u64> {
    Ok((be32(b, at)? as u64) << 32 | be32(b, at.saturating_add(4))? as u64)
}

/// Its name, where its content begins, and the content.
pub type Box<'a> = ([u8; 4], usize, &'a [u8]);

/// The boxes directly inside `b`.
pub fn boxes(b: &[u8]) -> Res<Vec<Box<'_>>> {
    let mut out = vec![];
    let mut at = 0usize;
    while b.len() - at >= 8 {
        let mut head = 8;
        let mut size = be32(b, at)? as u64;
        let name: [u8; 4] = b[at + 4..at + 8].try_into().unwrap();
        if size == 1 {
            size = be64(b, at + 8)?;
            head = 16;
        } else if size == 0 {
            size = (b.len() - at) as u64; // up to the end
        }
        let end = usize::try_from(size)
            .ok()
            .and_then(|s| at.checked_add(s))
            .filter(|e| size >= head as u64 && *e <= b.len())
            .ok_or(Trouble::Damaged("a box has an impossible size"))?;
        out.push((name, at + head, &b[at + head..end]));
        at = end;
    }
    Ok(out)
}

fn find<'a>(b: &'a [u8], name: &[u8; 4]) -> Res<Option<&'a [u8]>> {
    Ok(boxes(b)?.into_iter().find(|x| x.0 == *name).map(|x| x.2))
}
fn need<'a>(b: &'a [u8], name: &[u8; 4]) -> Res<&'a [u8]> {
    find(b, name)?.ok_or(Trouble::Damaged("a box is missing"))
}

/// A track as the beginning of a stream describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: u32,
    pub about: About,
    /// Cut off at the beginning: sound often starts with a little silence.
    pub skip: i64,
    ticks: u32,
    size: u32,
    flags: u32,
}

#[cfg(test)]
impl Track {
    pub fn plain(kind: Kind, height: u16, entry: &[u8; 4]) -> Self {
        Track {
            id: 1,
            about: About {
                kind,
                scale: 1000,
                entry: boxed(entry, vec![0; 30]),
                width: height,
                height,
                language: *b"und",
            },
            skip: 0,
            ticks: 0,
            size: 0,
            flags: 0,
        }
    }
}

/// The outermost boxes at the beginning of a file: name, from, to. The last one
/// may go on behind what is here.
pub fn tops(b: &[u8]) -> Vec<([u8; 4], u64, u64)> {
    let mut out = vec![];
    let mut at = 0u64;
    while let Some(h) = b.get(at as usize..at as usize + 8) {
        let name: [u8; 4] = h[4..8].try_into().unwrap();
        let size = match be32(h, 0) {
            Ok(1) => be64(b, at as usize + 8).unwrap_or(0),
            Ok(n) => n as u64,
            Err(_) => 0,
        };
        let Some(end) = at.checked_add(size).filter(|_| size >= 8) else {
            break;
        };
        out.push((name, at, end));
        if end >= b.len() as u64 {
            break;
        }
        at = end;
    }
    out
}

/// Is the film itself elsewhere, in pieces? `moov`: the whole box.
pub fn in_fragments(moov: &[u8]) -> Res<bool> {
    Ok(find(need(moov, b"moov")?, b"mvex")?.is_some())
}

/// How long it says it is, in seconds. 0: it does not say.
pub fn length(moov: &[u8]) -> Res<f64> {
    let moov = need(moov, b"moov")?;
    let mvhd = need(moov, b"mvhd")?;
    let (scale, mut long) = match mvhd.first() {
        Some(1) => (be32(mvhd, 20)?, be64(mvhd, 24)?),
        _ => (be32(mvhd, 12)?, be32(mvhd, 16)? as u64),
    };
    if let Some(m) = find(moov, b"mvex")?
        .map(|m| find(m, b"mehd"))
        .transpose()?
        .flatten()
        && long == 0
    {
        long = match m.first() {
            Some(1) => be64(m, 4)?,
            _ => be32(m, 4)? as u64,
        };
    }
    Ok(long as f64 / scale.max(1) as f64)
}

/// A piece by an index: from, to, seconds.
pub type Entry = (u64, u64, f64);

/// The index of a file (`sidx`): for each piece from where to where it goes, and
/// its seconds. `at`: where this box begins in the file. None: an index of
/// indexes, which we do not follow.
pub fn read_index(b: &[u8], at: u64) -> Res<Option<Vec<Entry>>> {
    let x = need(b, b"sidx")?;
    let wrong = || Trouble::Damaged("its index makes no sense");
    let scale = be32(x, 8)?.max(1) as f64;
    let (offset, mut i) = match x.first() {
        Some(1) => (be64(x, 20)?, 28),
        _ => (be32(x, 16)? as u64, 20),
    };
    let end = at + x.len() as u64 + 8;
    let mut from = end.checked_add(offset).ok_or_else(wrong)?;
    let count = be32(x, i)? & 0xFFFF;
    i += 4;
    let mut out = vec![];
    for _ in 0..count {
        let size = be32(x, i)?;
        if size & 0x8000_0000 != 0 {
            return Ok(None);
        }
        let to = from.checked_add(size as u64).ok_or_else(wrong)?;
        out.push((from, to, be32(x, i + 4)? as f64 / scale));
        from = to;
        i += 12;
    }
    if out.is_empty() {
        return Err(wrong());
    }
    Ok(Some(out))
}

/// Read the beginning of a fragmented MP4 ("init segment").
pub fn read_start(b: &[u8]) -> Res<Vec<Track>> {
    let moov = need(b, b"moov")?;
    let mut out = vec![];
    let mut defaults = vec![];
    if let Some(mvex) = find(moov, b"mvex")? {
        for (n, _, trex) in boxes(mvex)? {
            if n == *b"trex" {
                let v = |i| be32(trex, i);
                defaults.push((v(4)?, v(12)?, v(16)?, v(20)?));
            }
        }
    }
    for (n, _, trak) in boxes(moov)? {
        if n != *b"trak" {
            continue;
        }
        let tkhd = need(trak, b"tkhd")?;
        let id = be32(tkhd, if tkhd.first() == Some(&1) { 20 } else { 12 })?;
        let mdia = need(trak, b"mdia")?;
        let hdlr = need(mdia, b"hdlr")?;
        let kind = match hdlr.get(8..12) {
            Some(b"vide") => Kind::Video,
            Some(b"soun") => Kind::Audio,
            _ => continue, // subtitles and notes
        };
        let mdhd = need(mdia, b"mdhd")?;
        let (at, lang) = if mdhd.first() == Some(&1) {
            (20, 32)
        } else {
            (12, 20)
        };
        let scale = be32(mdhd, at)?;
        if scale == 0 {
            return Err(Trouble::Damaged("a track without a clock"));
        }
        let lang = (be32(mdhd, lang)? >> 16) as u16;
        let letter = |n: u16| match ((lang >> n) & 31) as u8 {
            l @ 1..=26 => l + 0x60,
            _ => b'?',
        };
        let mut language = [letter(10), letter(5), letter(0)];
        if language.contains(&b'?') {
            language = *b"und";
        }
        let stbl = need(need(mdia, b"minf")?, b"stbl")?;
        let stsd = need(stbl, b"stsd")?;
        let entries = stsd
            .get(8..)
            .ok_or(Trouble::Damaged("a track without a format"))?;
        let all = boxes(entries)?;
        let (name, _, inside) = all
            .first()
            .ok_or(Trouble::Damaged("a track without a format"))?;
        if matches!(name, b"encv" | b"enca") {
            return Err(Trouble::Protected);
        }
        let size = inside.len() + 8;
        let entry = entries
            .get(..size)
            .ok_or(Trouble::Damaged("a track without a format"))?;
        let side = |i: usize| -> Res<u16> { Ok((be32(inside, i)? >> 16) as u16) };
        let (width, height) = match kind {
            Kind::Video => (side(24)?, side(26)?),
            Kind::Audio => (0, 0),
        };
        let mut skip = 0;
        if let Some(elst) = find(trak, b"edts")?
            .map(|e| find(e, b"elst"))
            .transpose()?
            .flatten()
        {
            // The first entry that is not a pause.
            let wide = elst.first() == Some(&1);
            let step = if wide { 20 } else { 12 };
            for i in 0..be32(elst, 4)?.min(8) as usize {
                let from = match wide {
                    true => be64(elst, 8 + i * step + 8)? as i64,
                    false => be32(elst, 8 + i * step + 4)? as i32 as i64,
                };
                if from >= 0 {
                    skip = from;
                    break;
                }
            }
        }
        let (_, ticks, size, flags) = defaults
            .iter()
            .find(|d| d.0 == id)
            .copied()
            .unwrap_or_default();
        out.push(Track {
            id,
            about: About {
                kind,
                scale,
                entry: entry.to_vec(),
                width,
                height,
                language,
            },
            skip,
            ticks,
            size,
            flags,
        });
    }
    if out.is_empty() {
        return Err(Trouble::Damaged("no picture and no sound in it"));
    }
    Ok(out)
}

/// The samples of one piece, for each track of `start`. `origin`: where the
/// piece begins in the file it was cut from.
pub fn read_piece(b: &[u8], start: &[Track], origin: u64) -> Res<Vec<Vec<Sample>>> {
    let mut out: Vec<Vec<Sample>> = vec![vec![]; start.len()];
    let top = boxes(b)?;
    for (n, inside, moof) in &top {
        if n != b"moof" {
            continue;
        }
        let moof_at = inside - 8;
        let mut next_byte = moof_at as u64;
        for (n, _, traf) in boxes(moof)? {
            if n != *b"traf" {
                continue;
            }
            let tfhd = need(traf, b"tfhd")?;
            let flags = be32(tfhd, 0)? & 0xFF_FFFF;
            let id = be32(tfhd, 4)?;
            let Some(which) = start.iter().position(|t| t.id == id) else {
                continue;
            };
            let t = &start[which];
            if find(traf, b"senc")?.is_some() {
                return Err(Trouble::Protected);
            }
            let mut at = 8;
            let mut base = None;
            if flags & 1 != 0 {
                let v = be64(tfhd, at)?;
                base = Some(
                    v.checked_sub(origin)
                        .ok_or(Trouble::Damaged("data before its beginning"))?,
                );
                at += 8;
            }
            let mut take = |on: u32, usual: u32| -> Res<u32> {
                if flags & on == 0 {
                    return Ok(usual);
                }
                at += 4;
                be32(tfhd, at - 4)
            };
            take(2, 0)?;
            let ticks = take(8, t.ticks)?;
            let size = take(0x10, t.size)?;
            let usual = take(0x20, t.flags)?;
            // Without either, data goes on where the last track ended.
            let base = match base {
                Some(b) => b,
                None if flags & 0x2_0000 != 0 => moof_at as u64,
                None => next_byte,
            };
            let mut time = match find(traf, b"tfdt")? {
                Some(d) if d.first() == Some(&1) => be64(d, 4)? as i64,
                Some(d) => be32(d, 4)? as i64,
                None => out[which].last().map_or(0, |s| s.time + s.ticks as i64),
            };
            let mut byte = base;
            for (n, _, trun) in boxes(traf)? {
                if n != *b"trun" {
                    continue;
                }
                let f = be32(trun, 0)?;
                let count = be32(trun, 4)? as usize;
                // Every sample needs at least one byte of data somewhere.
                if count > b.len() {
                    return Err(Trouble::Damaged("more samples than bytes"));
                }
                let mut at = 8;
                if f & 1 != 0 {
                    let by = be32(trun, at)? as i32 as i64;
                    byte = base
                        .checked_add_signed(by)
                        .ok_or(Trouble::Damaged("data before its beginning"))?;
                    at += 4;
                }
                let mut first = None;
                if f & 4 != 0 {
                    first = Some(be32(trun, at)?);
                    at += 4;
                }
                for i in 0..count {
                    let mut take = |on: u32, usual: u32| -> Res<u32> {
                        if f & on == 0 {
                            return Ok(usual);
                        }
                        at += 4;
                        be32(trun, at - 4)
                    };
                    let ticks = take(0x100, ticks)?;
                    let size = take(0x200, size)? as usize;
                    let own = take(0x400, first.filter(|_| i == 0).unwrap_or(usual))?;
                    let shift = take(0x800, 0)? as i32;
                    let from = usize::try_from(byte).unwrap_or(usize::MAX);
                    if from.checked_add(size).is_none_or(|e| e > b.len()) {
                        return Err(Trouble::Damaged("a sample is cut off"));
                    }
                    out[which].push(Sample {
                        at: from,
                        size,
                        time,
                        shift,
                        ticks,
                        key: t.about.kind == Kind::Audio || own & 0x1_0000 == 0,
                    });
                    time += ticks as i64;
                    byte += size as u64;
                }
            }
            next_byte = byte;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- writing

struct Placed {
    offset: u64,
    size: u32,
    time: i64,
    shift: i32,
    ticks: u32,
    key: bool,
    /// Which of the formats, counted from 1.
    format: u32,
}

struct Lane {
    about: About,
    formats: Vec<Vec<u8>>,
    samples: Vec<Placed>,
}

/// Writes an ordinary MP4: first all data, the index at the end.
pub struct Writer<W> {
    out: W,
    at: u64,
    data_from: u64,
    lanes: Vec<Lane>,
}

const FILE_TYPE: &[u8] = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41";

impl<W: Write + Seek> Writer<W> {
    pub fn new(mut out: W) -> io::Result<Self> {
        out.write_all(FILE_TYPE)?;
        // A size of 64 bits: films can be large.
        out.write_all(b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0")?;
        Ok(Writer {
            out,
            at: FILE_TYPE.len() as u64 + 16,
            data_from: FILE_TYPE.len() as u64,
            lanes: vec![],
        })
    }

    pub fn add_track(&mut self, about: About) -> usize {
        self.lanes.push(Lane {
            formats: vec![about.entry.clone()],
            samples: vec![],
            about,
        });
        self.lanes.len() - 1
    }

    /// `time` and `ticks` in the track's own clock.
    pub fn add(&mut self, track: usize, entry: &[u8], s: Sample, data: &[u8]) -> io::Result<()> {
        let l = &mut self.lanes[track];
        let format = match l.formats.iter().position(|f| f == entry) {
            Some(i) => i,
            None => {
                l.formats.push(entry.to_vec());
                l.formats.len() - 1
            }
        };
        // Time never runs backwards in a file.
        let time = l.samples.last().map_or(s.time, |p| s.time.max(p.time + 1));
        l.samples.push(Placed {
            offset: self.at,
            size: data.len() as u32,
            time,
            shift: s.shift,
            ticks: s.ticks,
            key: s.key,
            format: format as u32 + 1,
        });
        self.out.write_all(data)?;
        self.at += data.len() as u64;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|l| l.samples.is_empty())
    }

    /// Only sound: such a file should be called `.m4a`.
    pub fn only_sound(&self) -> bool {
        let heard = self.lanes.iter().filter(|l| !l.samples.is_empty());
        heard.clone().count() > 0 && heard.into_iter().all(|l| l.about.kind == Kind::Audio)
    }

    /// Write the index. Gives the file and its size.
    pub fn finish(mut self) -> io::Result<(W, u64)> {
        // Players take the first track for the film.
        self.lanes.sort_by_key(|l| l.about.kind == Kind::Audio);
        let size = self.at - self.data_from;
        self.out.seek(SeekFrom::Start(self.data_from + 8))?;
        self.out.write_all(&size.to_be_bytes())?;
        self.out.seek(SeekFrom::Start(self.at))?;
        let lanes: Vec<&Lane> = self
            .lanes
            .iter()
            .filter(|l| !l.samples.is_empty())
            .collect();
        let mut longest = 0;
        let mut traks = vec![];
        for (i, l) in lanes.iter().enumerate() {
            let (b, ms) = trak(l, i as u32 + 1);
            longest = longest.max(ms);
            traks.extend(b);
        }
        let mut mvhd = vec![0; 8];
        put32(&mut mvhd, 1000);
        put32(&mut mvhd, longest.min(u32::MAX as u64) as u32);
        put32(&mut mvhd, 0x10000);
        mvhd.extend([1, 0]);
        mvhd.extend([0; 10]);
        mvhd.extend(MATRIX.iter().flat_map(|v| v.to_be_bytes()));
        mvhd.extend([0; 24]);
        put32(&mut mvhd, lanes.len() as u32 + 1);
        let moov = boxed(b"moov", [full(b"mvhd", 0, 0, &mvhd), traks].concat());
        self.out.write_all(&moov)?;
        self.out.flush()?;
        Ok((self.out, self.at + moov.len() as u64))
    }
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend(v.to_be_bytes());
}
pub fn boxed(name: &[u8; 4], inside: Vec<u8>) -> Vec<u8> {
    let mut b = Vec::with_capacity(inside.len() + 8);
    put32(&mut b, inside.len() as u32 + 8);
    b.extend(name);
    b.extend(inside);
    b
}
pub fn full(name: &[u8; 4], version: u8, flags: u32, inside: &[u8]) -> Vec<u8> {
    let mut b = ((version as u32) << 24 | flags).to_be_bytes().to_vec();
    b.extend(inside);
    boxed(name, b)
}

/// Equal neighbours become one entry: count, value.
fn runs(v: impl Iterator<Item = u32>) -> Vec<u8> {
    let mut all: Vec<(u32, u32)> = vec![];
    for x in v {
        match all.last_mut() {
            Some((n, y)) if *y == x => *n += 1,
            _ => all.push((1, x)),
        }
    }
    let mut b = vec![];
    put32(&mut b, all.len() as u32);
    for (n, x) in all {
        put32(&mut b, n);
        put32(&mut b, x);
    }
    b
}

/// One track, and how long the film is because of it in milliseconds.
fn trak(l: &Lane, id: u32) -> (Vec<u8>, u64) {
    let s = &l.samples;
    let a = &l.about;
    let begin = s[0].time;
    let ms = |ticks: i64| (ticks.max(0) as u128 * 1000 / a.scale as u128) as u64;
    // How long each one is: until the next one begins.
    let long = |i: usize| match s.get(i + 1) {
        Some(n) => (n.time - s[i].time).clamp(1, u32::MAX as i64) as u32,
        None => s[i].ticks.max(1),
    };
    let total: u64 = (0..s.len()).map(|i| long(i) as u64).sum();
    // The first one that is shown, and when. Before it there is a pause; that
    // keeps picture and sound together. What lies before zero is cut off.
    let early = s.iter().map(|p| p.time - begin + p.shift as i64).min();
    let early = early.unwrap_or(0);
    let lift = (-early).clamp(0, i32::MAX as i64) as i32;
    let early = early.max(0);
    let first = begin - lift as i64 + early;
    let (pause, from) = (first.max(0), early - first.min(0));
    let shown = ms(total as i64 - from);

    let mut tkhd = vec![0; 8];
    put32(&mut tkhd, id);
    put32(&mut tkhd, 0);
    put32(&mut tkhd, (ms(pause) + shown).min(u32::MAX as u64) as u32);
    tkhd.extend([0; 12]);
    tkhd.extend(if a.kind == Kind::Audio {
        [1, 0]
    } else {
        [0, 0]
    });
    tkhd.extend([0; 2]);
    tkhd.extend(MATRIX.iter().flat_map(|v| v.to_be_bytes()));
    put32(&mut tkhd, (a.width as u32) << 16);
    put32(&mut tkhd, (a.height as u32) << 16);

    let mut edits = vec![];
    if ms(pause) > 0 {
        edits.push((ms(pause), -1i32));
    }
    edits.push((shown, from.min(i32::MAX as i64) as i32));
    let mut elst = vec![];
    put32(&mut elst, edits.len() as u32);
    for (d, from) in edits {
        put32(&mut elst, d.min(u32::MAX as u64) as u32);
        put32(&mut elst, from as u32);
        put32(&mut elst, 0x10000);
    }

    let mut mdhd = vec![0; 16];
    put32(&mut mdhd, a.scale);
    mdhd.extend(total.to_be_bytes());
    let lang = a
        .language
        .iter()
        .fold(0u16, |v, c| v << 5 | (c.wrapping_sub(0x60) & 31) as u16);
    mdhd.extend(lang.to_be_bytes());
    mdhd.extend([0; 2]);

    let (what, head) = match a.kind {
        Kind::Video => (b"vide", full(b"vmhd", 0, 1, &[0; 8])),
        Kind::Audio => (b"soun", full(b"smhd", 0, 0, &[0; 4])),
    };
    let hdlr = [&[0; 4][..], what, &[0; 13]].concat();
    let here = full(b"url ", 0, 1, &[]);
    let dinf = boxed(
        b"dinf",
        full(b"dref", 0, 0, &[&1u32.to_be_bytes()[..], &here].concat()),
    );

    let mut stsd = vec![];
    put32(&mut stsd, l.formats.len() as u32);
    stsd.extend(l.formats.iter().flatten());
    let mut stbl = full(b"stsd", 0, 0, &stsd);
    let lengths = runs((0..s.len()).map(long));
    stbl.extend(full(b"stts", 0, 0, &lengths));
    if s.iter().any(|p| p.shift != 0) {
        let shifts = s.iter().map(|p| p.shift.saturating_add(lift) as u32);
        stbl.extend(full(b"ctts", 0, 0, &runs(shifts)));
    }
    if s.iter().any(|p| !p.key) {
        let keys = s.iter().enumerate().filter(|(_, p)| p.key);
        let keys: Vec<u32> = keys.map(|(i, _)| i as u32 + 1).collect();
        let mut b = vec![];
        put32(&mut b, keys.len() as u32);
        keys.iter().for_each(|k| put32(&mut b, *k));
        stbl.extend(full(b"stss", 0, 0, &b));
    }
    let mut sizes = vec![0; 4];
    put32(&mut sizes, s.len() as u32);
    s.iter().for_each(|p| put32(&mut sizes, p.size));
    stbl.extend(full(b"stsz", 0, 0, &sizes));

    // Samples next to each other in the file form a chunk.
    let mut chunks: Vec<(u64, u32, u32)> = vec![];
    let mut end = 0;
    for p in s {
        match chunks.last_mut() {
            Some(c) if p.offset == end && c.2 == p.format => c.1 += 1,
            _ => chunks.push((p.offset, 1, p.format)),
        }
        end = p.offset + p.size as u64;
    }
    let mut stsc: Vec<(u32, u32, u32)> = vec![];
    for (i, c) in chunks.iter().enumerate() {
        if stsc.last().is_none_or(|l| (l.1, l.2) != (c.1, c.2)) {
            stsc.push((i as u32 + 1, c.1, c.2));
        }
    }
    let mut b = vec![];
    put32(&mut b, stsc.len() as u32);
    for (first, n, format) in stsc {
        [first, n, format].iter().for_each(|v| put32(&mut b, *v));
    }
    stbl.extend(full(b"stsc", 0, 0, &b));
    let mut b = vec![];
    put32(&mut b, chunks.len() as u32);
    chunks.iter().for_each(|c| b.extend(c.0.to_be_bytes()));
    stbl.extend(full(b"co64", 0, 0, &b));

    let minf = boxed(b"minf", [head, dinf, boxed(b"stbl", stbl)].concat());
    let mdia = [full(b"mdhd", 1, 0, &mdhd), full(b"hdlr", 0, 0, &hdlr), minf];
    let edts = boxed(b"edts", full(b"elst", 0, 0, &elst));
    let all = [
        full(b"tkhd", 0, 3, &tkhd),
        edts,
        boxed(b"mdia", mdia.concat()),
    ];
    (boxed(b"trak", all.concat()), ms(pause) + shown)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What a player finds in a finished file: for each track its kind, clock,
    /// and samples as (offset, size, time, shift, key).
    type Found = Vec<(Kind, u32, Vec<(u64, u32, i64, i32, bool)>)>;

    /// Reads an ordinary MP4 back, the way the standard describes it.
    pub fn index(b: &[u8]) -> Found {
        let moov = need(b, b"moov").unwrap();
        let mut out = vec![];
        for (n, _, trak) in boxes(moov).unwrap() {
            if n != *b"trak" {
                continue;
            }
            let mdia = need(trak, b"mdia").unwrap();
            let kind = match &need(mdia, b"hdlr").unwrap()[8..12] {
                b"vide" => Kind::Video,
                _ => Kind::Audio,
            };
            let scale = be32(need(mdia, b"mdhd").unwrap(), 20).unwrap();
            let stbl = need(need(mdia, b"minf").unwrap(), b"stbl").unwrap();
            let table = |n: &[u8; 4]| find(stbl, n).unwrap();
            let pairs = |t: &[u8]| -> Vec<u32> {
                let n = be32(t, 4).unwrap() as usize;
                let one = |i: usize| (be32(t, 8 + i * 8).unwrap(), be32(t, 12 + i * 8).unwrap());
                (0..n)
                    .flat_map(|i| vec![one(i).1; one(i).0 as usize])
                    .collect()
            };
            let long = pairs(table(b"stts").unwrap());
            let shift = table(b"ctts").map(pairs);
            let sizes = table(b"stsz").unwrap();
            let keys = table(b"stss").map(|t| {
                let n = be32(t, 4).unwrap() as usize;
                (0..n)
                    .map(|i| be32(t, 8 + i * 4).unwrap())
                    .collect::<Vec<_>>()
            });
            let (stsc, co64) = (table(b"stsc").unwrap(), table(b"co64").unwrap());
            let rules = be32(stsc, 4).unwrap() as usize;
            let rule = |i: usize, f: usize| be32(stsc, 8 + i * 12 + f * 4).unwrap();
            let mut s = vec![];
            // A pause before it, and what is cut off at its beginning.
            let elst = need(need(trak, b"edts").unwrap(), b"elst").unwrap();
            let mut time = 0;
            for i in 0..be32(elst, 4).unwrap() as usize {
                let long = be32(elst, 8 + i * 12).unwrap() as i64;
                match be32(elst, 12 + i * 12).unwrap() as i32 {
                    -1 => time += long * scale as i64 / 1000,
                    from => time -= from as i64,
                }
            }
            for c in 0..be32(co64, 4).unwrap() {
                let r = (0..rules).rev().find(|i| rule(*i, 0) <= c + 1).unwrap();
                let mut at = be64(co64, 8 + c as usize * 8).unwrap();
                for _ in 0..rule(r, 1) {
                    let i = s.len();
                    let size = be32(sizes, 12 + i * 4).unwrap();
                    let late = shift.as_ref().map_or(0, |v| v[i] as i32);
                    let key = keys.as_ref().is_none_or(|k| k.contains(&(i as u32 + 1)));
                    s.push((at, size, time, late, key));
                    time += long[i] as i64;
                    at += size as u64;
                }
            }
            assert_eq!(s.len(), be32(sizes, 8).unwrap() as usize);
            out.push((kind, scale, s));
        }
        out
    }

    fn about(kind: Kind, scale: u32) -> About {
        About {
            kind,
            scale,
            entry: boxed(b"test", vec![0; 30]),
            width: 4,
            height: 2,
            language: *b"ara",
        }
    }

    #[test]
    fn what_is_written_can_be_found_again() {
        let mut w = Writer::new(io::Cursor::new(vec![])).unwrap();
        let v = w.add_track(about(Kind::Video, 1000));
        let a = w.add_track(about(Kind::Audio, 48000));
        let one = |time, ticks, shift, key| Sample {
            at: 0,
            size: 0,
            time,
            shift,
            ticks,
            key,
        };
        let other = boxed(b"next", vec![1; 9]);
        let entry = |w: &Writer<_>, t: usize| w.lanes[t].about.entry.clone();
        let (ve, ae) = (entry(&w, v), entry(&w, a));
        for i in 0..5i64 {
            let e = if i < 3 { &ve } else { &other };
            let s = one(500 + i * 40, 40, [80, 0, 40, 0, 0][i as usize], i % 3 == 0);
            w.add(v, e, s, &vec![i as u8; 10 + i as usize]).unwrap();
            for j in 0..2 {
                let s = one(24000 + (i * 2 + j) * 1024, 1024, 0, true);
                w.add(a, &ae, s, &[0xA0 + i as u8; 7]).unwrap();
            }
        }
        assert!(!w.only_sound() && !w.is_empty());
        let (f, size) = w.finish().unwrap();
        let f = f.into_inner();
        assert_eq!(f.len() as u64, size);
        assert_eq!(boxes(&f).unwrap().len(), 3);
        let all = index(&f);
        assert_eq!((all[0].0, all[0].1, all[0].2.len()), (Kind::Video, 1000, 5));
        assert_eq!(
            (all[1].0, all[1].1, all[1].2.len()),
            (Kind::Audio, 48000, 10)
        );
        for (i, s) in all[0].2.iter().enumerate() {
            let data = &f[s.0 as usize..][..s.1 as usize];
            assert!(data.len() == 10 + i && data.iter().all(|b| *b == i as u8));
            assert_eq!((s.2, s.4), (500 + i as i64 * 40, i % 3 == 0));
        }
        assert_eq!(all[0].2[0].3, 80);
    }

    /// Anything may come from the internet: an error, but never a crash.
    #[test]
    fn damaged_pieces_are_only_errors() {
        let whole = include_bytes!("../../tests/media/both.mp4");
        let start = read_start(whole).unwrap();
        let good = read_piece(whole, &start, 0).unwrap();
        assert!(good.iter().all(|t| !t.is_empty()));
        let mut seed = 7u64;
        for round in 0..4000 {
            let mut b = whole.to_vec();
            for _ in 0..1 + round % 4 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let at = match round % 2 {
                    0 => seed as usize % 1400, // mostly in the headers
                    _ => seed as usize % b.len(),
                };
                b[at] = (seed >> 40) as u8;
            }
            if round % 5 == 0 {
                b.truncate(seed as usize % b.len());
            }
            if let Ok(s) = read_start(&b) {
                let _ = read_piece(&b, &s, round % 3);
            }
        }
    }
}
