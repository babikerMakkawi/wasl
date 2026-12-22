//! How many connections? Try four more; keep them only if the whole download
//! really got faster. More connections than useful are unfriendly to servers
//! and can even be slower.

use std::time::{Duration, Instant};

pub struct Tuner {
    pub target: usize,
    pub max: usize,
    trial: Option<(usize, f64)>,
    next_look: Instant,
}

const FIRST_LOOK: Duration = Duration::from_millis(900);
const LOOK: Duration = Duration::from_millis(1800);
const STEP: usize = 4;
const REST: Duration = Duration::from_secs(15);
const USEFUL_GAIN: f64 = 1.10;

impl Tuner {
    pub fn new(start: usize, max: usize, now: Instant) -> Self {
        Tuner {
            target: start.clamp(1, max),
            max,
            trial: None,
            next_look: now + FIRST_LOOK,
        }
    }

    /// A mirror joined: that is new capacity, so try it right away.
    pub fn server_joined(&mut self, now: Instant, rate: f64) {
        if self.trial.is_none() {
            self.trial = Some((self.target, rate));
        }
        self.target = (self.target + STEP).min(self.max);
        self.next_look = now + LOOK;
    }

    /// `rate`: bytes per second over the last couple of seconds.
    /// `steady`: connections are all running, with no outage or speed limit.
    pub fn look(&mut self, now: Instant, rate: f64, steady: bool) {
        if now < self.next_look {
            return;
        }
        self.next_look = now + LOOK;
        if !steady || rate <= 0.0 {
            if let Some((old, _)) = self.trial.take() {
                self.target = old;
            }
            return;
        }
        if let Some((old, before)) = self.trial.take()
            && rate < before * USEFUL_GAIN
        {
            self.target = old;
            self.next_look = now + REST;
            return;
        }
        if self.target < self.max {
            self.trial = Some((self.target, rate));
            self.target = (self.target + STEP).min(self.max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(max: usize, speed: impl Fn(usize) -> f64) -> usize {
        let mut now = Instant::now();
        let mut t = Tuner::new(4, max, now);
        for _ in 0..200 {
            now += Duration::from_millis(250);
            t.look(now, speed(t.target), true);
        }
        // Ignore a trial that happens to be running at the end.
        t.trial.map_or(t.target, |x| x.0)
    }

    #[test]
    fn grows_only_while_it_helps() {
        assert_eq!(settle(16, |n| n as f64 * 100.0), 16); // limit per connection
        assert_eq!(settle(16, |_| 5000.0), 4); // own line is the limit
        assert_eq!(settle(16, |n| n.min(8) as f64 * 100.0), 8); // total limit
        assert_eq!(settle(3, |n| n as f64), 3);
    }
}
