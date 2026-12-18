//! Who downloads which piece. Pure logic with no networking, so it can be
//! tested on its own with thousands of random situations.
//!
//! A connection takes a *run*: a row of neighbouring pieces fetched with one
//! request. When a connection runs out of work it takes half of the run that
//! would finish last. When nothing is left to split, it races the slowest
//! piece; whichever copy arrives first wins.

use std::collections::HashMap;

pub const MIN_PIECE: u64 = 256 * 1024;
pub const MAX_PIECE: u64 = 16 * 1024 * 1024;

/// About 2,000 pieces per file, between 256 KB and 16 MB each.
pub fn piece_size_for(size: u64) -> u64 {
    (size / 2048)
        .max(1)
        .next_power_of_two()
        .clamp(MIN_PIECE, MAX_PIECE)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Missing,
    Active,
    Done,
}

#[derive(Debug, Clone)]
pub struct Run {
    /// Piece being received now.
    pub cur: u32,
    /// First piece that is not ours.
    pub end: u32,
    /// Where it began.
    pub first: u32,
    /// Bytes of `cur` received so far.
    pub partial: u64,
    /// Bytes per second, if known.
    pub speed: f64,
    /// Someone is already racing `cur`.
    pub raced: bool,
    /// Server of the open connection.
    pub source: Option<usize>,
    /// Set when this connection has received nothing for a while.
    pub stalled: bool,
}

pub type RunId = u64;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Job {
    Run { id: RunId, start: u32 },
    Race { victim: RunId, piece: u32 },
    Wait,
    Finished,
}

pub struct Pieces {
    pub size: u64,
    pub piece: u64,
    state: Vec<State>,
    runs: HashMap<RunId, Run>,
    next_id: RunId,
    done_pieces: u32,
    done_bytes: u64,
    /// Where somebody is reading right now, such as a player. Latest first.
    readers: Vec<(u64, u32)>,
}

/// What a reader needs soon is fetched before everything else.
const AHEAD: u64 = 32 * 1024 * 1024;
/// With a reader, connections take short rows: about a second of work, so that
/// several share what is needed next and are free again when the reader jumps.
const ROW: std::ops::RangeInclusive<u64> = 256 * 1024..=4 * 1024 * 1024;

/// Do not split work that would be over this soon: a new connection costs time.
const WORTH_SPLITTING_SECS: f64 = 1.0;
const WORTH_RACING_SECS: f64 = 2.0;
#[cfg(not(test))]
const WORTH_SPLITTING_BYTES: u64 = 1024 * 1024;
#[cfg(test)]
const WORTH_SPLITTING_BYTES: u64 = 2;

impl Pieces {
    pub fn new(size: u64, piece: u64) -> Self {
        let n = size.div_ceil(piece) as usize;
        Pieces {
            size,
            piece,
            state: vec![State::Missing; n],
            runs: HashMap::new(),
            next_id: 1,
            done_pieces: 0,
            done_bytes: 0,
            readers: vec![],
        }
    }

    fn many(&self, bytes: u64) -> u32 {
        (bytes / self.piece).max(1) as u32
    }

    fn row(&self, speed: f64) -> u32 {
        let bytes = if speed > 0.0 { speed as u64 } else { 1 << 20 };
        self.many(bytes.clamp(*ROW.start(), *ROW.end()))
    }

    /// Somebody reads from this piece on.
    pub fn read_from(&mut self, key: u64, piece: u32) {
        let ahead = self.many(AHEAD);
        let rows: HashMap<_, _> = self
            .runs
            .iter()
            .map(|(i, r)| (*i, self.row(r.speed)))
            .collect();
        let old = self.readers.iter().position(|r| r.0 == key);
        let old = old.map(|i| self.readers.remove(i).1);
        self.readers.insert(0, (key, piece));
        if old.is_some_and(|o| piece >= o && piece - o < ahead) {
            return; // just reading on
        }
        // A jump: everybody finishes the piece in hand and then helps here.
        for (id, r) in &mut self.runs {
            let row = rows[id];
            let near = r.cur >= piece && r.cur - piece < ahead;
            let end = r.end.min(r.cur + if near { row } else { 1 });
            for s in &mut self.state[end as usize..r.end.max(end) as usize] {
                if *s == State::Active {
                    *s = State::Missing;
                }
            }
            r.end = end.max(r.cur + 1).min(r.end);
        }
    }

    pub fn read_over(&mut self, key: u64) {
        self.readers.retain(|r| r.0 != key);
    }

    /// The first pieces a reader still needs, as one short row.
    fn for_readers(&self, row: u32) -> Option<(u32, u32)> {
        let (ahead, n) = (self.many(AHEAD), self.count());
        let missing = |p: &u32| self.state[*p as usize] == State::Missing;
        self.readers.iter().find_map(|(_, at)| {
            let a = (*at..at.saturating_add(ahead).min(n)).find(missing)?;
            let b = (a..(a + row).min(n)).find(|p| !missing(p));
            Some((a, b.unwrap_or((a + row).min(n))))
        })
    }

    pub fn count(&self) -> u32 {
        self.state.len() as u32
    }
    pub fn range(&self, p: u32) -> (u64, u64) {
        let s = p as u64 * self.piece;
        (s, (s + self.piece).min(self.size))
    }
    pub fn len_of(&self, p: u32) -> u64 {
        let (a, b) = self.range(p);
        b - a
    }
    pub fn is_done(&self, p: u32) -> bool {
        self.state[p as usize] == State::Done
    }
    pub fn finished(&self) -> bool {
        self.done_pieces == self.count()
    }
    pub fn done_bytes(&self) -> u64 {
        self.done_bytes
    }
    /// Finished pieces plus what is arriving right now.
    pub fn received_bytes(&self) -> u64 {
        let part: u64 = self
            .runs
            .values()
            .filter(|r| r.cur < r.end && !self.is_done(r.cur))
            .map(|r| r.partial)
            .sum();
        (self.done_bytes + part).min(self.size)
    }
    /// Every open connection, oldest first.
    pub fn lanes(&self) -> Vec<(RunId, &Run)> {
        let mut all: Vec<_> = self.runs.iter().map(|(id, r)| (*id, r)).collect();
        all.sort_by_key(|(id, _)| *id);
        all
    }
    pub fn run(&self, id: RunId) -> Option<&Run> {
        self.runs.get(&id)
    }
    pub fn run_mut(&mut self, id: RunId) -> Option<&mut Run> {
        self.runs.get_mut(&id)
    }
    /// End of the run, in bytes.
    pub fn run_end(&self, id: RunId) -> u64 {
        self.runs
            .get(&id)
            .map_or(0, |r| (r.end as u64 * self.piece).min(self.size))
    }

    pub fn done_list(&self) -> Vec<u32> {
        (0..self.count()).filter(|p| self.is_done(*p)).collect()
    }
    pub fn first_missing(&self) -> Option<u32> {
        self.state
            .iter()
            .position(|s| *s == State::Missing)
            .map(|i| i as u32)
    }

    /// Returns false if somebody else had already finished it.
    pub fn complete(&mut self, p: u32) -> bool {
        if self.is_done(p) {
            return false;
        }
        self.state[p as usize] = State::Done;
        self.done_pieces += 1;
        self.done_bytes += self.len_of(p);
        true
    }

    /// Forget a finished piece (its data turned out to be bad).
    pub fn reopen(&mut self, p: u32) {
        if self.is_done(p) {
            self.state[p as usize] = State::Missing;
            self.done_pieces -= 1;
            self.done_bytes -= self.len_of(p);
        }
    }

    /// Move a run to its next unfinished piece. None: the run is over.
    pub fn advance(&mut self, id: RunId) -> Option<u32> {
        let r = self.runs.get_mut(&id)?;
        // A finished piece inside the run would break the one long request,
        // so the caller compares the answer with cur + 1.
        let mut n = r.cur + 1;
        while n < r.end && self.state[n as usize] == State::Done {
            n += 1;
        }
        if n >= r.end {
            self.runs.remove(&id);
            return None;
        }
        r.cur = n;
        r.partial = 0;
        r.raced = false;
        Some(n)
    }

    /// Give a run back. Unfinished pieces become available again.
    pub fn release(&mut self, id: RunId) {
        if let Some(r) = self.runs.remove(&id) {
            for p in r.cur..r.end {
                if self.state[p as usize] == State::Active {
                    self.state[p as usize] = State::Missing;
                }
            }
        }
    }

    pub fn race_over(&mut self, victim: RunId, piece: u32) {
        if let Some(r) = self.runs.get_mut(&victim)
            && r.cur == piece
        {
            r.raced = false;
        }
    }

    fn bytes_left(&self, r: &Run) -> u64 {
        let end = (r.end as u64 * self.piece).min(self.size);
        end.saturating_sub(r.cur as u64 * self.piece + r.partial)
    }

    /// `usual`: typical speed of one connection, for runs too young to tell.
    fn seconds_left(r: &Run, bytes: u64, usual: f64) -> f64 {
        let speed = if r.speed > 0.0 { r.speed } else { usual };
        if r.stalled || speed <= 0.0 {
            f64::INFINITY
        } else {
            bytes as f64 / speed
        }
    }

    fn claim(&mut self, start: u32, end: u32) -> Job {
        for s in &mut self.state[start as usize..end as usize] {
            // A racer may have finished one of these already.
            if *s != State::Done {
                *s = State::Active;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.runs.insert(
            id,
            Run {
                cur: start,
                end,
                first: start,
                partial: 0,
                speed: 0.0,
                raced: false,
                source: None,
                stalled: false,
            },
        );
        Job::Run { id, start }
    }

    pub fn next_job(&mut self, usual: f64) -> Job {
        if self.finished() {
            return Job::Finished;
        }
        let row = self.row(usual);
        if let Some((a, b)) = self.for_readers(row) {
            return self.claim(a, b);
        }
        if let Some((a, b)) = self.largest_gap() {
            let b = if self.readers.is_empty() {
                b
            } else {
                b.min(a + row)
            };
            return self.claim(a, b);
        }
        // Take the second half of the run that would finish last.
        let victim = self
            .runs
            .iter()
            .filter(|(_, r)| r.end - r.cur >= 2)
            .map(|(id, r)| {
                let bytes = self.bytes_left(r);
                (*id, Self::seconds_left(r, bytes, usual), bytes, r.stalled)
            })
            .filter(|(_, secs, bytes, stalled)| {
                // At an unknown speed, small leftovers are not worth it.
                *secs > WORTH_SPLITTING_SECS
                    && (*stalled || secs.is_finite() || *bytes >= WORTH_SPLITTING_BYTES)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
        if let Some((id, ..)) = victim {
            let r = self.runs.get_mut(&id).unwrap();
            let free = r.end - r.cur - 1; // pieces it has not started
            // A stalled connection loses everything it has not started.
            let take = if r.stalled { free } else { free.div_ceil(2) };
            let (mid, end) = (r.end - take, r.end);
            r.end = mid;
            return self.claim(mid, end);
        }
        // Nothing to split: race the piece that would arrive last.
        let race = self
            .runs
            .iter()
            .filter(|(_, r)| !r.raced && !self.is_done(r.cur))
            .map(|(id, r)| {
                (
                    *id,
                    r.cur,
                    Self::seconds_left(
                        r,
                        self.len_of(r.cur) - r.partial.min(self.len_of(r.cur)),
                        0.0,
                    ),
                    r,
                )
            })
            .filter(|(_, _, secs, r)| *secs > WORTH_RACING_SECS && (r.stalled || r.speed > 0.0))
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(id, p, _, _)| (id, p));
        if let Some((victim, piece)) = race {
            self.runs.get_mut(&victim).unwrap().raced = true;
            return Job::Race { victim, piece };
        }
        Job::Wait
    }

    fn largest_gap(&self) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        let mut start = None;
        for i in 0..=self.state.len() {
            let missing = i < self.state.len() && self.state[i] == State::Missing;
            match (missing, start) {
                (true, None) => start = Some(i as u32),
                (false, Some(s)) => {
                    if best.is_none_or(|(a, b)| i as u32 - s > b - a) {
                        best = Some((s, i as u32));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        best
    }

    /// The live map for the window: one digit (0-9) of completeness per cell.
    pub fn map(&self, cells: usize) -> String {
        let n = self.state.len();
        if n == 0 {
            return "9".repeat(cells);
        }
        (0..cells)
            .map(|c| {
                let a = c * n / cells;
                let b = ((c + 1) * n).div_ceil(cells).clamp(a + 1, n);
                let done = self.state[a..b]
                    .iter()
                    .filter(|s| **s == State::Done)
                    .count();
                char::from_digit((done * 9 / (b - a)) as u32, 10).unwrap()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(piece_size_for(1), MIN_PIECE);
        assert_eq!(piece_size_for(1 << 30), 512 * 1024);
        assert_eq!(piece_size_for(1 << 40), MAX_PIECE);
        let p = Pieces::new(MIN_PIECE + 1, MIN_PIECE);
        assert_eq!((p.count(), p.range(1)), (2, (MIN_PIECE, MIN_PIECE + 1)));
    }

    #[test]
    fn a_reader_comes_first() {
        let mb = 1 << 20;
        let mut p = Pieces::new(1000 * mb, mb);
        for _ in 0..4 {
            p.next_job(5e6);
        }
        p.read_from(1, 600);
        // Everybody lets go of what was not begun.
        assert!(p.runs.values().all(|r| r.end - r.cur == 1));
        for n in 0..8 {
            let Job::Run { start, id } = p.next_job(5e6) else {
                panic!()
            };
            assert_eq!((start, p.run(id).unwrap().end), (600 + n * 4, 604 + n * 4));
        }
        // Enough ahead: now the rest, but in short rows.
        let Job::Run { start, id } = p.next_job(5e6) else {
            panic!()
        };
        assert!(!(600..632).contains(&start));
        assert_eq!(p.run(id).unwrap().end - start, 4);
        // Reading on moves the window; a second reader is served first.
        p.read_from(1, 603);
        assert!(matches!(p.next_job(5e6), Job::Run { start: 632, .. }));
        p.read_from(2, 999);
        assert!(matches!(p.next_job(5e6), Job::Run { start: 999, .. }));
        p.read_over(1);
        p.read_over(2);
        assert!(p.for_readers(4).is_none());
    }

    #[test]
    fn second_connection_takes_half() {
        let mut p = Pieces::new(100, 1);
        assert_eq!(p.next_job(0.0), Job::Run { id: 1, start: 0 });
        assert_eq!(p.next_job(0.0), Job::Run { id: 2, start: 50 });
        assert_eq!(p.run(1).unwrap().end, 50);
    }

    #[test]
    fn a_stalled_connection_loses_its_work_and_gets_raced() {
        let mut p = Pieces::new(10, 1);
        p.next_job(0.0);
        p.run_mut(1).unwrap().stalled = true;
        assert_eq!(p.next_job(0.0), Job::Run { id: 2, start: 1 });
        p.run_mut(2).unwrap().speed = 1e9;
        assert_eq!(
            p.next_job(0.0),
            Job::Race {
                victim: 1,
                piece: 0
            }
        );
        assert_eq!(p.next_job(0.0), Job::Wait); // only one racer per piece
    }

    /// A racer may finish a piece that has meanwhile become part of another
    /// connection's row. Splitting that row must not forget it: the piece would
    /// count twice, and the file would look complete with another one missing.
    #[test]
    fn a_split_never_forgets_a_finished_piece() {
        let mut p = Pieces::new(6, 1);
        assert_eq!(p.next_job(0.0), Job::Run { id: 1, start: 0 });
        assert_eq!(p.next_job(0.0), Job::Run { id: 2, start: 3 });
        p.run_mut(1).unwrap().speed = 1e9;
        p.run_mut(2).unwrap().stalled = true;
        assert_eq!(p.next_job(0.0), Job::Run { id: 3, start: 4 });
        p.run_mut(3).unwrap().speed = 1e9;
        let race = Job::Race {
            victim: 2,
            piece: 3,
        };
        assert_eq!(p.next_job(0.0), race);
        p.release(1);
        p.release(2);
        assert_eq!(p.next_job(0.0), Job::Run { id: 4, start: 0 });
        assert!(p.complete(3)); // the racer arrives
        assert_eq!(p.next_job(0.0), Job::Run { id: 5, start: 2 });
        assert!(p.is_done(3));
        p.release(5);
        assert!(p.is_done(3) && !p.complete(3));
    }

    /// Thousands of random connections that finish, die, stall and race.
    /// Each piece must finish exactly once and nothing may get lost.
    #[test]
    fn random_chaos_never_loses_a_piece() {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut rnd = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..3000 {
            let size = 1 + rnd(400);
            let mut p = Pieces::new(size, 1 + rnd(9));
            let mut done = vec![0; p.count() as usize];
            let mut live: Vec<Job> = vec![];
            let mut steps = 0;
            while !p.finished() {
                steps += 1;
                assert!(steps < 200_000, "stuck");
                match rnd(12) {
                    0 => p.read_from(rnd(3), rnd(p.count() as u64) as u32),
                    1 => p.read_over(rnd(3)),
                    _ => {}
                }
                if live.len() < 8 && rnd(3) == 0 {
                    match p.next_job(0.0) {
                        j @ (Job::Run { .. } | Job::Race { .. }) => live.push(j),
                        Job::Wait => assert!(!live.is_empty(), "waiting for nobody"),
                        Job::Finished => unreachable!(),
                    }
                }
                if live.is_empty() {
                    continue;
                }
                let i = rnd(live.len() as u64) as usize;
                match (live[i], rnd(12)) {
                    (Job::Run { id, .. }, 0) => {
                        p.release(id);
                        live.swap_remove(i);
                    }
                    (Job::Run { id, .. }, 1) => {
                        p.run_mut(id).unwrap().stalled = true;
                    }
                    (Job::Run { id, .. }, 2) => {
                        let r = p.run_mut(id).unwrap();
                        r.stalled = false;
                        r.speed = 0.1 + rnd(5) as f64;
                    }
                    (Job::Run { id, .. }, _) => {
                        let cur = p.run(id).unwrap().cur;
                        done[cur as usize] += p.complete(cur) as u32;
                        if p.advance(id).is_none() {
                            live.swap_remove(i);
                        }
                    }
                    (Job::Race { victim, piece }, k) => {
                        if k > 5 {
                            done[piece as usize] += p.complete(piece) as u32;
                        }
                        p.race_over(victim, piece);
                        live.swap_remove(i);
                    }
                    _ => unreachable!(),
                }
            }
            assert!(done.iter().all(|d| *d == 1), "{done:?}");
            assert_eq!(p.done_bytes(), size);
        }
    }
}
