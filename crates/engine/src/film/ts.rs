//! Takes pictures and sound out of MPEG-TS, the older of the two formats in
//! which films are streamed, and out of bare AAC sound.
//!
//! H.264 and AAC only. That is what nearly all such streams are; for others the
//! pieces can still be joined as they are.

use crate::film::mp4::{Kind, Res, Sample, Trouble, boxed, full};
use std::sync::Arc;

/// One picture or a few milliseconds of sound, ready for an MP4.
#[derive(Clone, Debug)]
pub struct Unit {
    pub look: Arc<Look>,
    /// `at` means nothing here.
    pub sample: Sample,
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub struct Look {
    pub kind: Kind,
    pub scale: u32,
    pub entry: Vec<u8>,
    pub width: u16,
    pub height: u16,
}

/// The clock of MPEG-TS.
const CLOCK: i64 = 90_000;
const PACKET: usize = 188;

#[derive(Default)]
struct Stream {
    pid: u16,
    /// The packet of pictures or sound that is being collected.
    pes: Vec<u8>,
    /// Last time, going on where the 33 bits of the format start again.
    last: Option<i64>,
}

#[derive(Default)]
pub struct Reader {
    map: Option<u16>,
    /// The two tables, while they are being collected.
    tables: [Vec<u8>; 2],
    video: Option<Stream>,
    audio: Option<Stream>,
    picture: Picture,
    sound: Sound,
}

impl Reader {
    /// Read one piece. What it ends with may stay inside until `flush`.
    pub fn read(&mut self, b: &[u8], out: &mut Vec<Unit>) -> Res<()> {
        let synced = |at: usize| {
            (0..3).all(|n| b.get(at + n * PACKET).is_none_or(|x| *x == 0x47)) && at < b.len()
        };
        let mut at = (0..PACKET * 2)
            .find(|i| synced(*i))
            .ok_or(Trouble::Damaged("this is not MPEG-TS"))?;
        while let Some(p) = b.get(at..at + PACKET) {
            if p[0] != 0x47 {
                // Look for the next packet.
                let step = (1..PACKET * 2).find(|i| synced(at + i));
                at += step.ok_or(Trouble::Damaged("the packets end in the middle"))?;
                continue;
            }
            at += PACKET;
            self.packet(p, out)?;
        }
        Ok(())
    }

    fn packet(&mut self, p: &[u8], out: &mut Vec<Unit>) -> Res<()> {
        let pid = ((p[1] & 0x1F) as u16) << 8 | p[2] as u16;
        let begins = p[1] & 0x40 != 0;
        if p[1] & 0x80 != 0 || p[3] & 0x10 == 0 {
            return Ok(()); // broken on the way, or no content
        }
        let mut from = 4;
        if p[3] & 0x20 != 0 {
            from += 1 + p[4] as usize;
        }
        let Some(data) = p.get(from..).filter(|d| !d.is_empty()) else {
            return Ok(());
        };
        let ours = |s: &Option<Stream>| s.as_ref().is_some_and(|s| s.pid == pid);
        if (ours(&self.video) || ours(&self.audio)) && p[3] & 0xC0 != 0 {
            return Err(Trouble::Protected);
        }
        if pid == 0 || Some(pid) == self.map {
            let t = &mut self.tables[(pid != 0) as usize];
            if begins {
                *t = data.get(1 + data[0] as usize..).unwrap_or(&[]).to_vec();
            } else if !t.is_empty() {
                t.extend(data);
            }
            // Long tables go on in the next packets.
            let long = |t: &[u8]| 3 + (((t[1] & 15) as usize) << 8 | t[2] as usize);
            if t.len() < 3 || t.len() < long(t) {
                return Ok(());
            }
            let whole = std::mem::take(t);
            return self.table(pid, &whole);
        }
        for kind in [Kind::Video, Kind::Audio] {
            let s = match kind {
                Kind::Video => &mut self.video,
                Kind::Audio => &mut self.audio,
            };
            if let Some(s) = s.as_mut().filter(|s| s.pid == pid) {
                if begins {
                    let whole = std::mem::take(&mut s.pes);
                    s.pes.extend(data);
                    self.unpack(kind, &whole, out)?;
                } else if !s.pes.is_empty() {
                    s.pes.extend(data);
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// Which packets are what.
    fn table(&mut self, pid: u16, d: &[u8]) -> Res<()> {
        let short = Trouble::Damaged("a table is cut off");
        let two = |i: usize| -> Res<u16> {
            let v = d.get(i..i + 2).ok_or(short.clone())?;
            Ok(u16::from_be_bytes([v[0], v[1]]))
        };
        let end = (3 + (two(1)? & 0xFFF) as usize).saturating_sub(4);
        if pid == 0 {
            let mut i = 8;
            while i + 4 <= end {
                if two(i)? != 0 {
                    self.map = Some(two(i + 2)? & 0x1FFF);
                    break;
                }
                i += 4;
            }
            return Ok(());
        }
        if d.first() != Some(&2) {
            return Ok(());
        }
        let mut i = 12 + (two(10)? & 0xFFF) as usize;
        let (mut video, mut audio) = (None, None);
        while i + 5 <= end {
            let what = *d.get(i).ok_or(short.clone())?;
            let pid = two(i + 1)? & 0x1FFF;
            match what {
                0x1B => video = video.or(Some(pid)),
                0x0F => audio = audio.or(Some(pid)),
                0x01 | 0x02 | 0x10 | 0x24 | 0x33 | 0xEA => {
                    return Err(Trouble::Unsupported("its pictures are not H.264"));
                }
                0x03 | 0x04 | 0x11 | 0x80..=0x87 => {
                    return Err(Trouble::Unsupported("its sound is not AAC"));
                }
                0xCF | 0xDB | 0xC1 | 0xC2 => return Err(Trouble::Protected),
                _ => {}
            }
            i += 5 + (two(i + 3)? & 0xFFF) as usize;
        }
        let keep = |old: &mut Option<Stream>, pid: Option<u16>| {
            if old.as_ref().map(|s| s.pid) != pid {
                *old = pid.map(|pid| Stream {
                    pid,
                    ..Default::default()
                });
            }
        };
        keep(&mut self.video, video);
        keep(&mut self.audio, audio);
        Ok(())
    }

    /// Nothing more comes, or time begins anew.
    pub fn flush(&mut self, out: &mut Vec<Unit>) -> Res<()> {
        for kind in [Kind::Video, Kind::Audio] {
            let s = match kind {
                Kind::Video => &mut self.video,
                Kind::Audio => &mut self.audio,
            };
            let whole = s.as_mut().map(|s| std::mem::take(&mut s.pes));
            self.unpack(kind, &whole.unwrap_or_default(), out)?;
            let s = match kind {
                Kind::Video => &mut self.video,
                Kind::Audio => &mut self.audio,
            };
            if let Some(s) = s {
                s.last = None;
            }
        }
        self.sound.rest.clear();
        self.sound.next = None;
        Ok(())
    }

    fn unpack(&mut self, kind: Kind, b: &[u8], out: &mut Vec<Unit>) -> Res<()> {
        if b.len() < 9 || b[..3] != [0, 0, 1] {
            return Ok(());
        }
        let Some(data) = b.get(9 + b[8] as usize..) else {
            return Ok(());
        };
        let time = |at: usize| -> Option<i64> {
            let t = b.get(at..at + 5)?;
            let v = |i: usize| t[i] as i64;
            Some((v(0) >> 1 & 7) << 30 | v(1) << 22 | (v(2) >> 1) << 15 | v(3) << 7 | v(4) >> 1)
        };
        let pts = time(9).filter(|_| b[7] & 0x80 != 0);
        let dts = time(14).filter(|_| b[7] & 0x40 != 0).or(pts);
        let s = match kind {
            Kind::Video => &mut self.video,
            Kind::Audio => &mut self.audio,
        };
        let Some(s) = s else { return Ok(()) };
        let near = |t: i64, to: i64| to + ((t - to + (1 << 32)).rem_euclid(1 << 33)) - (1 << 32);
        let dts = dts.map(|t| s.last.map_or(t, |l| near(t, l)));
        s.last = dts.or(s.last);
        let pts = pts.zip(dts).map(|(p, d)| near(p, d));
        match kind {
            Kind::Video => self.picture.read(data, pts, dts, out),
            Kind::Audio => self.sound.read(data, pts, out),
        }
    }
}

// --------------------------------------------------------------- pictures

#[derive(Default)]
struct Picture {
    /// Descriptions of the film (SPS) and of its pictures (PPS).
    film: Vec<Vec<u8>>,
    pictures: Vec<Vec<u8>>,
    look: Option<Arc<Look>>,
    last: i64,
    step: u32,
}

/// The units of an H.264 stream, without the marks between them.
fn units(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i + 2] > 1 {
            i += 3;
        } else if b[i..i + 3] == [0, 0, 1] {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([b.len()]);
    let cut = starts.iter().zip(ends).map(|(a, e)| {
        let mut u = &b[a + 3..e];
        while let [rest @ .., 0] = u {
            u = rest;
        }
        u
    });
    cut.filter(|u| !u.is_empty()).collect()
}

impl Picture {
    fn read(
        &mut self,
        b: &[u8],
        pts: Option<i64>,
        dts: Option<i64>,
        out: &mut Vec<Unit>,
    ) -> Res<()> {
        let (mut data, mut key, mut marks) = (Vec::with_capacity(b.len() + 16), false, 0);
        let mut seen = false;
        for u in units(b) {
            match u[0] & 31 {
                7 => self.learn(u, true),
                8 => self.learn(u, false),
                9 => marks += 1,
                10..=12 => {}
                t => {
                    key |= t == 5;
                    seen |= (1..=5).contains(&t);
                    data.extend((u.len() as u32).to_be_bytes());
                    data.extend(u);
                }
            }
        }
        if marks > 1 {
            return Err(Trouble::Unsupported("several pictures in one packet"));
        }
        // Without a description nothing can be shown yet.
        if !seen || self.film.is_empty() || self.pictures.is_empty() {
            return Ok(());
        }
        let look = match &self.look {
            Some(l) => l.clone(),
            None => {
                let l = Arc::new(describe(&self.film, &self.pictures)?);
                self.look = Some(l.clone());
                l
            }
        };
        let time = dts.unwrap_or(self.last + self.step as i64);
        if (1..CLOCK).contains(&(time - self.last)) {
            self.step = (time - self.last) as u32;
        }
        self.last = time;
        let shift = pts.map_or(0, |p| p - time);
        out.push(Unit {
            look,
            sample: Sample {
                at: 0,
                size: data.len(),
                time,
                shift: shift.clamp(-CLOCK * 10, CLOCK * 10) as i32,
                ticks: self.step.max(1),
                key,
            },
            data,
        });
        Ok(())
    }

    fn learn(&mut self, u: &[u8], film: bool) {
        let all = if film {
            &mut self.film
        } else {
            &mut self.pictures
        };
        if all.iter().any(|x| x == u) {
            return;
        }
        // The same number again with other content replaces the old one.
        let number = |u: &[u8]| {
            let mut r = Bits::new(u.get(if film { 4 } else { 1 }..).unwrap_or(&[]));
            r.ue()
        };
        let n = number(u);
        all.retain(|x| number(x) != n);
        all.push(u.to_vec());
        self.look = None;
    }
}

/// Reads single bits, and skips the bytes that are only there to keep the
/// marks unique.
struct Bits {
    b: Vec<u8>,
    at: usize,
}

impl Bits {
    fn new(b: &[u8]) -> Self {
        let mut clean = Vec::with_capacity(b.len());
        let mut zeros = 0;
        for x in b {
            if zeros >= 2 && *x == 3 {
                zeros = 0;
                continue;
            }
            zeros = if *x == 0 { zeros + 1 } else { 0 };
            clean.push(*x);
        }
        Bits { b: clean, at: 0 }
    }
    fn bit(&mut self) -> Option<u32> {
        let v = self.b.get(self.at / 8)? >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(v as u32)
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0u32, |v, _| Some(v << 1 | self.bit()?))
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }
    fn se(&mut self) -> Option<i32> {
        let v = self.ue()?;
        Some(if v % 2 == 1 {
            v.div_ceil(2) as i32
        } else {
            -((v / 2) as i32)
        })
    }
}

/// Width, height, and the shape of a single dot.
fn measure(film: &[u8]) -> Option<(u32, u32, (u32, u32))> {
    let profile = *film.get(1)?;
    let mut r = Bits::new(film.get(4..)?);
    r.ue()?;
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = r.ue()?;
        if chroma == 3 {
            r.bit()?;
        }
        r.ue()?;
        r.ue()?;
        r.bit()?;
        if r.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if r.bit()? == 0 {
                    continue;
                }
                let (mut last, mut next) = (8i32, 8i32);
                for _ in 0..if i < 6 { 16 } else { 64 } {
                    if next != 0 {
                        next = (last + r.se()? + 256) % 256;
                    }
                    last = if next == 0 { last } else { next };
                }
            }
        }
    }
    r.ue()?;
    match r.ue()? {
        0 => drop(r.ue()?),
        1 => {
            r.bit()?;
            r.se()?;
            r.se()?;
            for _ in 0..r.ue()?.min(255) {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?;
    r.bit()?;
    let wide = r.ue()?.checked_add(1)?.checked_mul(16)?;
    let rows = r.ue()?.checked_add(1)?.checked_mul(16)?;
    let fields = 2 - r.bit()?;
    if fields == 2 {
        r.bit()?;
    }
    r.bit()?;
    let (mut width, mut height) = (wide, rows.checked_mul(fields)?);
    if r.bit()? == 1 {
        let (x, y) = match chroma {
            1 => (2, 2 * fields),
            2 => (2, fields),
            _ => (1, fields),
        };
        let mut side = || r.ue().map(|v| v.min(4096));
        let (left, right, top, bottom) = (side()?, side()?, side()?, side()?);
        width = width.checked_sub((left + right) * x)?;
        height = height.checked_sub((top + bottom) * y)?;
    }
    let mut dot = (1, 1);
    if r.bit() == Some(1) && r.bit() == Some(1) {
        const KNOWN: [(u32, u32); 17] = [
            (1, 1),
            (1, 1),
            (12, 11),
            (10, 11),
            (16, 11),
            (40, 33),
            (24, 11),
            (20, 11),
            (32, 11),
            (80, 33),
            (18, 11),
            (15, 11),
            (64, 33),
            (160, 99),
            (4, 3),
            (3, 2),
            (2, 1),
        ];
        dot = match r.bits(8)? {
            255 => (r.bits(16)?, r.bits(16)?),
            n => KNOWN.get(n as usize).copied().unwrap_or((1, 1)),
        };
        if dot.0 == 0 || dot.1 == 0 {
            dot = (1, 1);
        }
    }
    Some((width, height, dot))
}

fn describe(film: &[Vec<u8>], pictures: &[Vec<u8>]) -> Res<Look> {
    let bad = Trouble::Damaged("the film is not described properly");
    let first = film.iter().find(|f| f.len() > 4).ok_or(bad.clone())?;
    let (w, h, dot) = measure(first).ok_or(bad.clone())?;
    let (Ok(width), Ok(height)) = (u16::try_from(w), u16::try_from(h)) else {
        return Err(bad);
    };
    let mut c = vec![1, first[1], first[2], first[3], 0xFF];
    let mut list = |mark: u8, all: &[Vec<u8>]| -> Res<()> {
        if all.len() > 31 || all.iter().any(|x| x.len() > 65535) {
            return Err(bad.clone());
        }
        c.push(mark | all.len() as u8);
        for x in all {
            c.extend((x.len() as u16).to_be_bytes());
            c.extend(x);
        }
        Ok(())
    };
    list(0xE0, film)?;
    list(0, pictures)?;
    let mut b = vec![0, 0, 0, 0, 0, 0, 0, 1];
    b.extend([0; 16]);
    b.extend(width.to_be_bytes());
    b.extend(height.to_be_bytes());
    b.extend([0, 72, 0, 0, 0, 72, 0, 0, 0, 0, 0, 0, 0, 1]);
    b.extend([0; 32]);
    b.extend([0, 24, 0xFF, 0xFF]);
    b.extend(boxed(b"avcC", c));
    if dot != (1, 1) {
        let shape = [dot.0.to_be_bytes(), dot.1.to_be_bytes()].concat();
        b.extend(boxed(b"pasp", shape));
    }
    // What a player shows at first is as wide as it looks, not as it is stored.
    let seen = (w as u64 * dot.0 as u64 / dot.1 as u64).min(65535) as u16;
    Ok(Look {
        kind: Kind::Video,
        scale: CLOCK as u32,
        entry: boxed(b"avc1", b),
        width: seen,
        height,
    })
}

// ------------------------------------------------------------------ sound

const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

/// AAC with a short head before every frame (ADTS).
#[derive(Default)]
pub struct Sound {
    rest: Vec<u8>,
    head: [u8; 2],
    look: Option<Arc<Look>>,
    /// When the next frame should come, in samples.
    next: Option<i64>,
}

impl Sound {
    /// `time` in ticks of 90000 a second, of the first frame that begins here.
    pub fn read(&mut self, b: &[u8], time: Option<i64>, out: &mut Vec<Unit>) -> Res<()> {
        let mut time = time;
        let carried = self.rest.len();
        self.rest.extend(b);
        let all = std::mem::take(&mut self.rest);
        let mut at = 0;
        while all.len() - at >= 7 {
            let h = &all[at..];
            if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
                at += 1;
                continue;
            }
            let size = ((h[3] & 3) as usize) << 11 | (h[4] as usize) << 3 | (h[5] >> 5) as usize;
            let skip = if h[1] & 1 == 1 { 7 } else { 9 };
            if size <= skip {
                at += 1;
                continue;
            }
            let Some(frame) = all.get(at + skip..at + size) else {
                break;
            };
            let channels = (h[2] & 1) << 2 | h[3] >> 6;
            let (object, rate) = ((h[2] >> 6) + 1, h[2] >> 2 & 15);
            if h[6] & 3 != 0 || channels == 0 {
                return Err(Trouble::Unsupported("an unusual kind of AAC"));
            }
            let Some(per_second) = RATES.get(rate as usize).copied() else {
                at += 1;
                continue;
            };
            let head = [object << 3 | rate >> 1, rate << 7 | channels << 3];
            if self.look.is_none() || head != self.head {
                self.head = head;
                self.next = None;
                self.look = Some(Arc::new(hear(head, per_second, channels)));
            }
            // A frame that began in the last packet still has its time.
            if at >= carried
                && let Some(t) = time.take()
            {
                let t = t * per_second as i64 / CLOCK;
                // Rounding is not a gap.
                if self.next.is_none_or(|n| (t - n).abs() > 1536) {
                    self.next = Some(t);
                }
            }
            let t = self.next.unwrap_or(0);
            self.next = Some(t + 1024);
            out.push(Unit {
                look: self.look.clone().expect("made above"),
                sample: Sample {
                    at: 0,
                    size: frame.len(),
                    time: t,
                    shift: 0,
                    ticks: 1024,
                    key: true,
                },
                data: frame.to_vec(),
            });
            at += size;
        }
        self.rest = all[at..].to_vec();
        Ok(())
    }
}

fn hear(head: [u8; 2], rate: u32, channels: u8) -> Look {
    let part = |tag: u8, inside: &[u8]| [&[tag, inside.len() as u8], inside].concat();
    let known = part(5, &head);
    let decoder = [&[0x40, 0x15, 0, 0, 0][..], &[0; 8], &known].concat();
    let es = [&[0, 0, 0][..], &part(4, &decoder), &part(6, &[2])].concat();
    let mut b = vec![0, 0, 0, 0, 0, 0, 0, 1];
    b.extend([0; 8]);
    let channels = if channels == 7 { 8 } else { channels as u16 };
    b.extend(channels.to_be_bytes());
    b.extend([0, 16, 0, 0, 0, 0]);
    b.extend((rate.min(65535) << 16).to_be_bytes());
    b.extend(full(b"esds", 0, 0, &part(3, &es)));
    Look {
        kind: Kind::Audio,
        scale: rate,
        entry: boxed(b"mp4a", b),
        width: 0,
        height: 0,
    }
}

/// Bare sound begins with a note that says when it is to be heard.
/// Gives the time and where the sound itself begins.
pub fn packed_start(b: &[u8]) -> (Option<i64>, usize) {
    if b.len() < 10 || &b[..3] != b"ID3" {
        return (None, 0);
    }
    let size = b[6..10].iter().fold(0, |v, x| v << 7 | (*x & 127) as usize) + 10;
    let note = b"com.apple.streaming.transportStreamTimestamp\0";
    let tag = &b[..size.min(b.len())];
    let at = tag.windows(note.len()).position(|w| w == note);
    let time = at.and_then(|a| tag.get(a + note.len()..a + note.len() + 8));
    let time = time.map(|t| i64::from_be_bytes(t.try_into().unwrap()) & ((1 << 33) - 1));
    (time, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECES: [&[u8]; 5] = [
        include_bytes!("../../tests/media/seg-001.ts"),
        include_bytes!("../../tests/media/seg-002.ts"),
        include_bytes!("../../tests/media/seg-003.ts"),
        include_bytes!("../../tests/media/seg-004.ts"),
        include_bytes!("../../tests/media/seg-005.ts"),
    ];

    #[test]
    fn a_real_stream() {
        let mut r = Reader::default();
        let mut all = vec![];
        for p in PIECES {
            r.read(p, &mut all).unwrap();
        }
        r.flush(&mut all).unwrap();
        let of = |k: Kind| all.iter().filter(|u| u.look.kind == k).collect::<Vec<_>>();
        let (v, a) = (of(Kind::Video), of(Kind::Audio));
        assert_eq!((v[0].look.width, v[0].look.height), (256, 108));
        assert_eq!(a[0].look.scale, 22050);
        // Eight and a half seconds, 12 pictures each.
        let long = |u: &[&Unit]| {
            let (f, l) = (u[0].sample, u[u.len() - 1].sample);
            (l.time - f.time) as f64 / u[0].look.scale as f64
        };
        assert!((7.0..9.5).contains(&long(&v)), "{}", long(&v));
        assert!((long(&v) - long(&a)).abs() < 0.8, "{}", long(&a));
        assert!((90..110).contains(&v.len()), "{}", v.len());
        assert!(v[0].sample.key && !v[1].sample.key);
        assert!(v.windows(2).all(|w| w[0].sample.time < w[1].sample.time));
        assert!(
            a.windows(2)
                .all(|w| w[1].sample.time - w[0].sample.time < 3000)
        );
        // Every picture is a chain of units with their length in front.
        for u in &v {
            let mut at = 0;
            while at < u.data.len() {
                let n = u32::from_be_bytes(u.data[at..at + 4].try_into().unwrap());
                at += 4 + n as usize;
            }
            assert_eq!(at, u.data.len());
        }
    }

    #[test]
    fn damage_is_only_an_error() {
        let mut seed = 99u64;
        for round in 0..600 {
            let mut b = PIECES[round % 5].to_vec();
            for _ in 0..1 + round % 40 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let at = seed as usize % b.len();
                b[at] = (seed >> 40) as u8;
            }
            b.truncate(b.len() - round % 190);
            let (mut r, mut out) = (Reader::default(), vec![]);
            let _ = r.read(&b, &mut out).and_then(|_| r.flush(&mut out));
        }
        for n in 0..400 {
            let junk: Vec<u8> = (0..n).map(|i| (i * 37 + n) as u8).collect();
            let _ = Reader::default().read(&junk, &mut vec![]);
            let _ = measure(&junk);
            let _ = packed_start(&junk);
        }
    }

    #[test]
    fn the_clock_may_start_again() {
        let mut r = Reader {
            video: Some(Stream::default()),
            ..Default::default()
        };
        r.picture.film = vec![vec![7]];
        r.picture.pictures = vec![vec![8]];
        r.picture.look = Some(Arc::new(hear([0, 0], 1, 1)));
        let packet = |t: i64| {
            let b = |v: i64| v as u8;
            let mut p = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 5];
            p.extend([
                b(0x21 | (t >> 29 & 14)),
                b(t >> 22),
                b(t >> 14 | 1),
                b(t >> 7),
                b(t << 1 | 1),
            ]);
            p.extend([0, 0, 1, 1, 9, 9]);
            p
        };
        let mut out = vec![];
        let top = 1i64 << 33;
        for t in [top - 3000, 0, 3000] {
            r.unpack(Kind::Video, &packet(t), &mut out).unwrap();
        }
        let times: Vec<_> = out.iter().map(|u| u.sample.time).collect();
        assert_eq!(times, [top - 3000, top, top + 3000]);
    }

    /// A film with many subtitles has a table longer than a packet.
    #[test]
    fn a_table_in_two_packets() {
        let packet = |first: bool, pid: u16, inside: &[u8]| {
            let mut p = vec![0x47, (first as u8) << 6 | (pid >> 8) as u8, pid as u8, 0x10];
            p.extend(inside);
            p.resize(PACKET, 0xFF);
            p
        };
        let mut t = vec![2, 0xB1, 0x10, 0, 1, 0xC1, 0, 0, 0xE0, 64, 0xF0, 0];
        for n in 0..50 {
            t.extend([6, 0xE1, n, 0xF0, 0]); // subtitles
        }
        t.extend([0x1B, 0xE0, 64, 0xF0, 0, 0x0F, 0xE0, 65, 0xF0, 0, 9, 9, 9, 9]);
        let long = t.len() - 3;
        (t[1], t[2]) = (0xB0 | (long >> 8) as u8, long as u8);
        let mut r = Reader::default();
        let pat = [0, 0, 0xB0, 13, 0, 1, 0xC1, 0, 0, 0, 1, 0xE0, 32, 9, 9, 9, 9];
        let mut b = packet(true, 0, &pat);
        b.extend(packet(true, 32, &[&[0], &t[..183]].concat()));
        b.extend(packet(false, 32, &t[183..]));
        r.read(&b, &mut vec![]).unwrap();
        assert_eq!(r.video.map(|s| s.pid), Some(64));
        assert_eq!(r.audio.map(|s| s.pid), Some(65));
    }

    #[test]
    fn the_time_of_bare_sound() {
        let note = b"PRIV\0\0\0\x35\0\0com.apple.streaming.transportStreamTimestamp\0";
        let mut b = b"ID3\x04\0\0\0\0\0\x3F".to_vec();
        b.extend(note);
        b.extend(900_000i64.to_be_bytes());
        assert_eq!(packed_start(&b), (Some(900_000), 73));
        assert_eq!(
            packed_start(&[0xFF, 0xF1, 0, 0, 0, 0, 0, 0, 0, 0]),
            (None, 0)
        );
    }
}
