//! Decoders for films that Windows brings none for: VP9 and AV1, worked out by the
//! processor. `codec.rs` gives them to the player of Windows.

use av1oxide::DecodeFrameType;
use rusty_vp9::Vp9Decoder;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Vp9,
    Av1,
}

/// How the colours were turned into brightness and two differences.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

impl Matrix {
    /// What players take if the film does not say.
    pub fn guess(size: (u32, u32)) -> Self {
        match size.1 >= 720 || size.0 >= 1280 {
            true => Matrix::Bt709,
            false => Matrix::Bt601,
        }
    }

    /// The numbers of ITU-T H.273.
    pub fn named(number: u8, size: (u32, u32)) -> Self {
        match number {
            1 | 7 => Matrix::Bt709,
            4..=6 => Matrix::Bt601,
            9 | 10 => Matrix::Bt2020,
            _ => Matrix::guess(size),
        }
    }
}

/// What has to be known to show a picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub size: (u32, u32),
    pub matrix: Matrix,
    /// Black is 0 and white 255, not 16 and 235.
    pub full: bool,
}

impl Shape {
    /// The size in memory: colours are kept for two dots at a time.
    pub fn even(&self) -> (u32, u32) {
        (
            self.size.0.next_multiple_of(2),
            self.size.1.next_multiple_of(2),
        )
    }
}

/// A picture as NV12: all the brightness, then the colours in pairs.
pub struct Picture {
    pub time: i64,
    pub shape: Shape,
    pub data: Vec<u8>,
}

/// One of the three layers as it comes from a decoder.
struct Layer<'a> {
    data: &'a [u8],
    /// Bytes from one row to the next.
    stride: usize,
}

/// Halves of a step for 10 bits, so that skies show no stripes.
const DITHER: [[u16; 2]; 2] = [[0, 2], [3, 1]];

/// Any kind of layers as NV12 in `out`. `half`: colours only for every second dot, across
/// and down. None: something is missing.
fn nv12(
    all: &[Layer<'_>],
    size: (u32, u32),
    bits: u32,
    half: (bool, bool),
    out: &mut Vec<u8>,
) -> Option<()> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (wide, high) = (w.next_multiple_of(2), h.next_multiple_of(2));
    let bytes = if bits > 8 { 2 } else { 1 };
    let more = bits.checked_sub(8).filter(|m| *m <= 4)?;
    out.clear();
    out.resize(wide * high * 3 / 2, 128);
    let (light, colour) = out.split_at_mut(wide * high);
    let row = |l: &Layer<'_>, y: usize, n: usize| -> Option<std::ops::Range<usize>> {
        let at = y * l.stride;
        (at + n * bytes <= l.data.len()).then_some(at..at + n * bytes)
    };
    let dot = |b: &[u8], x: usize, y: usize| -> u8 {
        let v = u16::from_le_bytes([b[2 * x], b[2 * x + 1]]);
        let d = DITHER[y & 1][x & 1] << more >> 2;
        ((v + d) >> more).min(255) as u8
    };
    for (y, to) in light.chunks_exact_mut(wide).enumerate() {
        let from = &all[0].data[row(&all[0], y.min(h - 1), w)?];
        match bytes {
            1 => to[..w].copy_from_slice(from),
            _ => {
                for (x, t) in to[..w].iter_mut().enumerate() {
                    *t = dot(from, x, y);
                }
            }
        }
        if wide > w {
            to[w] = to[w - 1];
        }
    }
    let [_, u, v] = all else {
        return Some(()); // black and white
    };
    let (cw, ch) = (
        if half.0 { w.div_ceil(2) } else { w },
        if half.1 { h.div_ceil(2) } else { h },
    );
    for (y, to) in colour.chunks_exact_mut(wide).enumerate() {
        let from = if half.1 { y } else { 2 * y }.min(ch - 1);
        let (u, v) = (&u.data[row(u, from, cw)?], &v.data[row(v, from, cw)?]);
        if half.0 && bytes == 1 {
            for ((t, u), v) in to.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
                *t = [*u, *v];
            }
            continue;
        }
        for (x, t) in to.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x = if half.0 { x } else { 2 * x }.min(cw - 1);
            *t = match bytes {
                1 => [u[x], v[x]],
                _ => [dot(u, x, y), dot(v, x, y)],
            };
        }
    }
    Some(())
}

/// Memory of pictures that were shown already.
type Spare = Vec<Vec<u8>>;

/// The decoder of one film.
pub struct Soft {
    way: Way,
    ready: VecDeque<Picture>,
    spare: Spare,
    /// Packets since the last picture.
    dry: u32,
    pub(super) lag: Lag,
}

/// Does the computer keep up with the film? If not, the sound has to go on all the same, so
/// pictures are left out: first those that no other is built on, then all until the next
/// whole one. That is better than sound and picture that drift apart.
#[derive(Default)]
pub(super) struct Lag {
    /// Seconds of work that are still to be done when they should be over.
    pub(super) behind: f64,
    last: Option<i64>,
    /// Nothing is worked out until the next whole picture.
    jump: bool,
    jumps: u32,
}

impl Lag {
    /// The picture of this `time` in the film took so long.
    fn took(&mut self, spent: Duration, time: i64) {
        let gap = self.last.replace(time).map_or(0, |l| time - l);
        // A hole in the film gives no time back.
        let gap = gap.clamp(0, 2_000_000) as f64 / 1e7;
        self.behind = (self.behind + spent.as_secs_f64() - gap).max(0.0);
        if self.behind > 0.7 && !self.jump {
            self.jump = true;
            self.jumps += 1;
        }
    }
    /// Is this one left out? `whole`: it is not built on others.
    fn skips(&mut self, whole: bool, time: i64) -> bool {
        if self.jump && whole && self.behind < 0.1 {
            self.jump = false;
        }
        if self.jump {
            self.took(Duration::ZERO, time);
        }
        self.jump
    }
    fn tight(&self) -> bool {
        self.behind > 0.15
    }
}

/// The colours that a VP9 film says it has, and if they are `full`.
pub type Vp9Colours = (Option<Matrix>, bool);

enum Way {
    Vp9(Box<Vp9Decoder>, Vp9Colours),
    Av1(Box<Av1>),
}

impl Soft {
    pub fn new(kind: Kind) -> Option<Self> {
        Some(Soft {
            way: match kind {
                Kind::Vp9 => Way::Vp9(Box::default(), (None, false)),
                Kind::Av1 => Way::Av1(Box::new(Av1::new()?)),
            },
            ready: VecDeque::new(),
            spare: vec![],
            dry: 0,
            lag: Lag::default(),
        })
    }

    /// What is in the file for one moment. False: this is no film we can read.
    pub fn push(&mut self, data: &[u8], time: i64) -> bool {
        let whole = match self.way {
            Way::Vp9(..) => vp9_colours(data).is_some(),
            // Only there the stream is described again.
            Way::Av1(_) => self.lag.jump && av1_split(data).iter().any(|o| o.1 == 1),
        };
        if self.lag.skips(whole, time) {
            return true;
        }
        let began = Instant::now();
        let fine = self.decode(data, time);
        self.lag.took(began.elapsed(), time);
        if self.lag.jump {
            self.forget();
        }
        fine
    }

    /// Windows says that the pictures come too late.
    pub fn late(&mut self) {
        self.lag.behind += 0.5;
    }

    /// The computer is too slow for this film.
    pub fn slow(&self) -> bool {
        self.lag.jumps > 1
    }

    fn decode(&mut self, data: &[u8], time: i64) -> bool {
        let before = self.ready.len();
        match &mut self.way {
            Way::Vp9(d, colours) => {
                *colours = vp9_colours(data).unwrap_or(*colours);
                let _ = d.push(data, Some(time));
                loop {
                    match d.next_frame() {
                        Ok(f) => {
                            let mut out = self.spare.pop().unwrap_or_default();
                            let size = (f.width, f.height);
                            let all = f.planes.iter().zip(&f.strides);
                            let all: Vec<_> = all
                                .map(|(data, stride)| Layer {
                                    data,
                                    stride: *stride,
                                })
                                .collect();
                            let half = (f.subsampling_x == 1, f.subsampling_y == 1);
                            let done = size.0 > 0 && size.1 > 0 && all.len() == 3;
                            if done && nv12(&all, size, f.bit_depth, half, &mut out).is_some() {
                                let shape = Shape {
                                    size,
                                    matrix: colours.0.unwrap_or(Matrix::guess(size)),
                                    full: colours.1,
                                };
                                let time = f.pts.unwrap_or(time);
                                self.ready.push_back(Picture {
                                    time,
                                    shape,
                                    data: out,
                                });
                            }
                        }
                        Err(rusty_vp9::Error::Again | rusty_vp9::Error::Eof) => break,
                        // A damaged piece: the rest may be fine.
                        Err(_) => {}
                    }
                }
            }
            Way::Av1(d) => {
                // In VP9 the next one may look at these too; in AV1 nobody does.
                d.0.set_decode_frame_type(match self.lag.tight() {
                    true => DecodeFrameType::Reference,
                    false => DecodeFrameType::All,
                });
                d.push(data, time, &mut self.ready, &mut self.spare);
            }
        }
        self.dry = match self.ready.len() > before {
            true => 0,
            false => self.dry + 1,
        };
        self.dry < 300
    }

    /// The next picture, if one is ready; what it needs to be shown can be seen first.
    pub fn peek(&self) -> Option<Shape> {
        self.ready.front().map(|p| p.shape)
    }
    pub fn next(&mut self) -> Option<Picture> {
        self.ready.pop_front()
    }
    /// The memory of a picture may be used again.
    pub fn done(&mut self, p: Picture) {
        if self.spare.len() < 4 {
            self.spare.push(p.data);
        }
    }

    /// The film is over: give all that is left.
    pub fn drain(&mut self) {
        if let Way::Av1(d) = &mut self.way {
            d.0.flush();
            d.get(&mut self.ready, &mut self.spare);
            d.0.reset();
        }
    }

    /// It goes on at another place of the film.
    pub fn flush(&mut self) {
        self.ready.clear();
        self.lag = Lag {
            jumps: self.lag.jumps,
            ..Default::default()
        };
        self.forget();
    }

    /// The next picture is not built on those before.
    fn forget(&mut self) {
        match &mut self.way {
            Way::Vp9(d, _) => **d = Vp9Decoder::default(),
            Way::Av1(d) => d.0.reset(),
        }
    }
}

/// One unit of an AV1 stream: all of it, what kind it is, and where its content begins.
pub fn av1_split(data: &[u8]) -> Vec<(&[u8], u8, usize)> {
    let (mut all, mut at) = (vec![], 0);
    while let Some(&head) = data.get(at) {
        let mut start = at + 1 + (head >> 2 & 1) as usize;
        let mut long = data.len().saturating_sub(start);
        if head >> 1 & 1 == 1 {
            long = 0;
            for i in 0..8 {
                let Some(&b) = data.get(start) else {
                    return all;
                };
                start += 1;
                long |= ((b & 0x7f) as usize) << (7 * i);
                if b < 0x80 {
                    break;
                }
            }
        }
        let Some(one) = start.checked_add(long).and_then(|end| data.get(at..end)) else {
            return all;
        };
        all.push((one, head >> 3 & 15, start - at));
        at += one.len();
    }
    all
}

/// The colours of a VP9 film and if they are `full`. Only whole pictures say it, and the
/// decoder does not pass it on.
pub fn vp9_colours(data: &[u8]) -> Option<Vp9Colours> {
    let mut r = rusty_vp9::BitReader::new(data);
    let mut take = |n| r.f(n).ok();
    if take(2)? != 2 {
        return None;
    }
    let profile = take(1)? | take(1)? << 1;
    if profile == 3 {
        take(1)?;
    }
    // Shown before, or built on another one: neither says anything. Then two flags.
    if take(1)? == 1 || take(1)? == 1 || take(2).is_none() || take(24)? != 0x49_8342 {
        return None;
    }
    if profile >= 2 {
        take(1)?; // ten bits or twelve
    }
    let matrix = match take(3)? {
        1 | 3 => Some(Matrix::Bt601),
        2 | 4 => Some(Matrix::Bt709),
        5 => Some(Matrix::Bt2020),
        _ => None,
    };
    Some((matrix, take(1)? == 1))
}

/// How many at a time: more of them wait for each other and cost more, and the rest of the
/// computer needs some too.
fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    (cores / 2).clamp(1, 6)
}

struct Av1(av1oxide::Decoder);

impl Av1 {
    fn new() -> Option<Self> {
        let n = threads();
        let all = av1oxide::Config {
            n_threads: n,
            max_frame_delay: n.min(2),
            // Nobody needs pictures of 16 000 dots, and they would fill the memory.
            frame_size_limit: 8192 * 8192,
            ..Default::default()
        };
        av1oxide::Decoder::new(all).ok().map(Av1)
    }

    fn push(&mut self, data: &[u8], time: i64, to: &mut VecDeque<Picture>, spare: &mut Spare) {
        // A damaged piece: the rest may be fine.
        let _ = self
            .0
            .send_packet(&av1oxide::Packet::with_timestamp(data, time));
        self.get(to, spare);
    }

    fn get(&mut self, to: &mut VecDeque<Picture>, spare: &mut Spare) {
        // Each error is about one picture, so this ends.
        for _ in 0..64 {
            match self.0.receive_frame() {
                Ok(Some(f)) => {
                    let mut data = spare.pop().unwrap_or_default();
                    if let Some(shape) = self.picture(&f, &mut data) {
                        let time = f.metadata().timestamp.unwrap_or(0);
                        to.push_back(Picture { time, shape, data });
                    }
                }
                Ok(None) => return,
                Err(_) => {}
            }
        }
    }

    fn picture(&self, f: &av1oxide::Frame, out: &mut Vec<u8>) -> Option<Shape> {
        let size = (f.width() as u32, f.height() as u32);
        let half = f.chroma_format().chroma_shift();
        let all = f.planes().iter().map(|p| Layer {
            data: p.data(),
            stride: p.stride(),
        });
        let all: Vec<_> = all.collect();
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        nv12(
            &all,
            size,
            f.bit_depth().bits(),
            (half.0 == 1, half.1 == 1),
            out,
        )?;
        let said = self.0.sequence_header();
        Some(Shape {
            size,
            matrix: Matrix::named(said.map_or(2, |s| s.mtrx), size),
            full: said.is_some_and(|s| s.color_range != 0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_become_one_picture() {
        // 3 x 3 dots, colours for every second one: the last row and column come twice.
        let y: Vec<u8> = (1..=9).collect();
        let (u, v) = ([10, 11, 12, 13], [20, 21, 22, 23]);
        let layer = |data, stride| Layer { data, stride };
        let all = [layer(&y[..], 3), layer(&u[..], 2), layer(&v[..], 2)];
        let mut out = vec![];
        nv12(&all, (3, 3), 8, (true, true), &mut out).unwrap();
        let right = [
            1, 2, 3, 3, 4, 5, 6, 6, 7, 8, 9, 9, 7, 8, 9, 9, // brightness
            10, 20, 11, 21, 12, 22, 13, 23,
        ];
        assert_eq!(out, right);

        // Colours for every dot: every second one is taken.
        let all = [layer(&y[..], 3), layer(&y[..], 3), layer(&y[..], 3)];
        nv12(&all, (3, 3), 8, (false, false), &mut out).unwrap();
        assert_eq!(out[16..], [1, 1, 3, 3, 7, 7, 9, 9]);

        // Black and white has no colour.
        nv12(&all[..1], (3, 3), 8, (true, true), &mut out).unwrap();
        assert_eq!(out[16..], [128; 8]);

        // Ten bits: four steps become one, and the brightest stays the brightest.
        let ten: Vec<u8> = [0u16, 4, 400, 1023]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let all = [layer(&ten[..], 4), layer(&ten[..], 2), layer(&ten[..], 2)];
        nv12(&all, (2, 2), 10, (true, true), &mut out).unwrap();
        assert_eq!(out, [0, 1, 100, 255, 0, 0]);

        // Too little of it is an error and no crash.
        assert!(nv12(&all, (200, 2), 10, (true, true), &mut out).is_none());
    }

    #[test]
    fn a_slow_computer_leaves_pictures_out() {
        let ms = Duration::from_millis;
        let at = |n: i64| n * 400_000; // 25 pictures a second
        let mut l = Lag::default();
        for n in 0..1000 {
            // One in ten is hard, but there is time for it.
            l.took(ms(if n % 10 == 0 { 120 } else { 20 }), at(n));
            assert!(!l.skips(false, at(n)) && l.jumps == 0);
        }
        // A pause, or a hole in the film, is no reason either.
        l.took(ms(20), at(5000));
        assert!(!l.tight());
        // Twice too slow: it takes most of a second to be sure.
        let mut n = 5000;
        while !l.jump {
            n += 1;
            l.took(ms(80), at(n));
        }
        assert!((5015..5025).contains(&n), "{n}");
        // Nothing fits until a whole one, and that has to come late enough.
        assert!(l.skips(false, at(n + 1)) && l.skips(true, at(n + 2)));
        assert!((3..20).all(|i| l.skips(false, at(n + i))));
        assert!(!l.skips(true, at(n + 20)) && !l.skips(false, at(n + 21)) && !l.tight());
        assert_eq!(l.jumps, 1);
    }

    #[test]
    fn after_a_jump_it_goes_on_with_a_whole_picture() {
        for (kind, file) in [(Kind::Vp9, "hidden-vp9.ivf"), (Kind::Av1, "hidden-av1.ivf")] {
            let film = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/media/");
            let film = std::fs::read(film.to_owned() + file).unwrap();
            let (mut at, mut all) = (32, vec![]);
            while let Some(head) = film.get(at..at + 12) {
                let long = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
                all.push(&film[at + 12..at + 12 + long]);
                at += 12 + long;
            }
            let play = |jump: usize| {
                let mut d = Soft::new(kind).unwrap();
                let mut seen = std::collections::BTreeMap::new();
                for (n, p) in all.iter().enumerate() {
                    if n == jump {
                        d.lag.jump = true;
                        d.forget();
                    }
                    assert!(d.push(p, n as i64 * 400_000));
                    d.lag.behind = 0.0; // however slow this computer is
                    while let Some(p) = d.next() {
                        seen.insert(p.time / 400_000, p.data);
                    }
                }
                d.drain();
                while let Some(p) = d.next() {
                    seen.insert(p.time / 400_000, p.data);
                }
                seen
            };
            let whole = play(usize::MAX);
            assert_eq!(whole.len(), 90, "{file}");
            // There is a whole picture every 40 pictures. The few that were being worked on
            // at that moment are lost with the jump: more of them the busier the computer is.
            let after = play(50);
            assert!((54..85).contains(&after.len()), "{file}: {}", after.len());
            assert!(after.contains_key(&89), "{file}");
            for (n, data) in &after {
                assert!(whole[n] == *data, "{file}: picture {n} is another one");
            }
        }
    }

    #[test]
    fn rubbish_is_no_film() {
        for kind in [Kind::Vp9, Kind::Av1] {
            let mut d = Soft::new(kind).unwrap();
            let all = (0..400u32).map(|n| d.push(&n.wrapping_mul(0x9E37_79B9).to_le_bytes(), 0));
            assert!(all.collect::<Vec<_>>().contains(&false), "{kind:?}");
            assert!(d.peek().is_none());
            d.flush();
        }
    }
}
