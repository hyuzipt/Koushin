//! A moment, on three clocks.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::windows::clock;

#[derive(Debug, Clone, Copy)]
pub struct Moment {
    /// Milliseconds since 1970. The user can change this one.
    pub time: i64,
    /// Also counts while the computer is asleep.
    all: Instant,
    /// Doesn't. mpv stands still then too.
    awake: Duration,
}

impl Moment {
    pub fn now() -> Moment {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Moment {
            time: time.as_millis() as i64,
            all: Instant::now(),
            awake: clock::awake(),
        }
    }

    /// The seconds since another one, without the time the computer slept.
    pub fn awake_since(&self, other: &Moment) -> f64 {
        self.awake.saturating_sub(other.awake).as_secs_f64()
    }

    pub fn since(&self, other: &Moment) -> f64 {
        self.all.saturating_duration_since(other.all).as_secs_f64()
    }

    pub fn is_after(&self, other: &Moment) -> bool {
        self.awake > other.awake
    }
}

#[cfg(test)]
impl Moment {
    /// This long after it, and the computer could have slept before that.
    pub fn later(self, awake: f64, asleep: f64) -> Moment {
        Moment {
            time: self.time + ((awake + asleep) * 1000.0).round() as i64,
            all: self.all + Duration::from_secs_f64(awake + asleep),
            awake: self.awake + Duration::from_secs_f64(awake),
        }
    }
}

#[cfg(test)]
impl Moment {
    /// The other way around.
    pub fn earlier(self, awake: f64, asleep: f64) -> Moment {
        Moment {
            time: self.time - ((awake + asleep) * 1000.0).round() as i64,
            all: self.all - Duration::from_secs_f64(awake + asleep),
            awake: self.awake - Duration::from_secs_f64(awake),
        }
    }
}

/// How the time between two moments is spread over hours or days: which one
/// (counted from 1970), and how much of it from 0 to 1. `size` is in
/// milliseconds.
pub fn spread(from: i64, to: i64, size: i64) -> Vec<(i64, f64)> {
    if to <= from {
        return vec![(to.div_euclid(size), 1.0)];
    }
    let whole = (to - from) as f64;
    let part = |n: i64| {
        let (start, end) = ((n * size).max(from), ((n + 1) * size).min(to));
        (n, (end - start) as f64 / whole)
    };
    (from.div_euclid(size)..=(to - 1).div_euclid(size)).map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads() {
        assert_eq!(spread(5, 25, 10), [(0, 0.25), (1, 0.5), (2, 0.25)]);
        assert_eq!(spread(12, 18, 10), [(1, 1.0)]);
        assert_eq!(spread(10, 20, 10), [(1, 1.0)]);
        assert_eq!(spread(20, 20, 10), [(2, 1.0)]);
        assert_eq!(spread(-5, 5, 10), [(-1, 0.5), (0, 0.5)]);
    }
}
