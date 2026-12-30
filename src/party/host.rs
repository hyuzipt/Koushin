//! What the host sends. Only changes, and a reminder now and then, instead
//! of everything all the time.

use std::time::{Duration, Instant};

use super::connection::BEAT;
use super::relay::State;

#[derive(Default)]
pub struct Host {
    pub viewers: u32,
    /// The highest number so far, for statistics.
    pub most_viewers: u32,
    /// What the viewers know, and since when.
    sent: Option<(State, Instant)>,
}

/// Viewers count the time themselves. This is how many seconds they can be
/// wrong.
const WRONG: f64 = 3.0;

impl Host {
    pub fn forget(&mut self) {
        self.sent = None;
    }

    /// Whether the viewers should get this. If so, it counts as sent.
    pub fn has_news(&mut self, state: &State) -> bool {
        let news = self.sent.as_ref().is_none_or(|(old, at)| is_news(old, state, at.elapsed()));
        if news {
            self.sent = Some((state.clone(), Instant::now()));
        }
        news
    }
}

fn is_news(old: &State, new: &State, since: Duration) -> bool {
    // Everything except the time.
    let rest = |s: &State| State {
        position: 0.0,
        duration: 0.0,
        ..s.clone()
    };
    if rest(old) != rest(new) {
        return true;
    }
    if !new.ready {
        return false;
    }
    let expected = old.position + if old.paused { 0.0 } else { since.as_secs_f64() };
    let moved = (new.position - expected).abs() > WRONG || (new.duration - old.duration).abs() > 1.0;
    // A bit less, because the beat isn't exact.
    moved || !new.paused && since + Duration::from_secs(1) >= BEAT
}

/// How often to look again. At another speed the viewers' time is wrong
/// sooner, because they don't know about it.
pub fn beat(state: &State, speed: f64) -> Duration {
    let off = (speed - 1.0).abs();
    if !state.ready || state.paused || off < 0.01 {
        return BEAT;
    }
    Duration::from_secs_f64((WRONG / off + 0.5).clamp(3.0, BEAT.as_secs_f64()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position: f64) -> State {
        State {
            anime: "Show".into(),
            episode: "5".into(),
            duration: 1400.0,
            position,
            ready: true,
            ..State::default()
        }
    }

    #[test]
    fn only_news_is_sent() {
        let after = |old: &State, new: &State, seconds| is_news(old, new, Duration::from_secs(seconds));
        let paused = |position| State {
            paused: true,
            ..at(position)
        };
        // It just goes on.
        assert!(!after(&at(10.0), &at(20.0), 10));
        assert!(!after(&at(10.0), &at(22.0), 10));
        // Seeks, forward and back.
        assert!(after(&at(10.0), &at(24.0), 10));
        assert!(after(&at(100.0), &at(20.0), 10));
        // Pausing, and staying paused.
        assert!(after(&at(10.0), &paused(20.0), 10));
        assert!(!after(&paused(20.0), &paused(20.0), 600));
        assert!(after(&paused(20.0), &paused(30.0), 1));
        // Another episode, or nothing.
        let next = State {
            episode: "6".into(),
            ..at(20.0)
        };
        assert!(after(&at(10.0), &next, 10));
        assert!(after(&at(10.0), &State::default(), 10));
        assert!(!after(&State::default(), &State::default(), 600));
        // A reminder.
        assert!(after(&at(10.0), &at(40.0), 30));
    }

    #[test]
    fn beats() {
        let beat = |speed| beat(&at(1.0), speed).as_secs_f64();
        assert_eq!((beat(1.0), beat(2.0), beat(1.5), beat(1.05)), (30.0, 3.5, 6.5, 30.0));
        assert_eq!(beat(16.0), 3.0);
        assert_eq!(super::beat(&State::default(), 2.0), BEAT);
    }
}
