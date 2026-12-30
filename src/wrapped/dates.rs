//! When every Wrapped can be opened, and which days it's about.

use std::ops::Range;
use std::time::Duration;

use crate::config;
use crate::date::{Day, Local};
use crate::windows::clock;

/// The first year with a Wrapped.
const FIRST: i64 = 2026;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dates {
    pub year: i64,
    /// It can be opened from here.
    pub start: Day,
    /// Everything before this day counts.
    pub cutoff: Day,
    /// The last day it can be opened.
    pub end: Day,
}

impl Dates {
    pub fn of(year: i64) -> Dates {
        let normal = Day::new(year, 12, 15);
        let (start, end) = match year {
            // The first one had to wait, because statistics are only there
            // since 15 December 2026. It ends sooner too.
            2026 => (Day::new(2026, 12, 27), Day::new(2027, 1, 3)),
            _ => (normal, Day::new(year + 1, 1, 15)),
        };
        Dates {
            year,
            start,
            cutoff: start,
            end,
        }
    }

    pub fn window(&self) -> Window {
        Window {
            year: self.year,
            cutoff: self.cutoff,
        }
    }

    fn open(&self) -> Range<Day> {
        self.start..Day(self.end.0 + 1)
    }
}

/// The days of a year that count.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub year: i64,
    pub cutoff: Day,
}

impl Window {
    pub fn first(&self) -> Day {
        Day::new(self.year, 1, 1)
    }

    pub fn contains(&self, day: Day) -> bool {
        (self.first()..self.cutoff).contains(&day)
    }
}

/// How many minutes the time is ahead of UTC at a moment (in milliseconds
/// since 1970).
pub type Zone = fn(i64) -> i32;

/// When a day starts, in seconds since 1970.
pub fn midnight(day: Day, zone: Zone) -> i64 {
    let there = day.0 * 86400;
    // The clocks could change around then.
    let about = there - i64::from(zone(there * 1000)) * 60;
    there - i64::from(zone(about * 1000)) * 60
}

/// The Wrapped that can be opened on this day.
fn on(day: Day) -> Option<Dates> {
    if let Some(dates) = for_tests() {
        return dates.open().contains(&day).then_some(dates);
    }
    let (year, ..) = day.parts();
    let years = [year, year - 1].into_iter().filter(|y| *y >= FIRST);
    years.map(Dates::of).find(|d| d.open().contains(&day))
}

/// The next day that one can or can't be opened anymore.
fn next_change(day: Day) -> Day {
    let (year, ..) = day.parts();
    let years = (year - 1..=year + 1).filter(|y| *y >= FIRST).map(Dates::of);
    let changes = years.chain(for_tests()).flat_map(|d| [d.open().start, d.open().end]);
    let first = Dates::of(FIRST).start;
    changes.filter(|d| *d > day).min().unwrap_or(first)
}

fn now() -> (i64, Day) {
    let now = crate::stats::Moment::now().time;
    (now, Local::new(now, clock::zone(now)).day)
}

/// The Wrapped that can be opened now.
pub fn current() -> Option<Dates> {
    on(now().1)
}

/// How long until that changes.
pub fn until_change() -> Duration {
    let (now, day) = now();
    let next = midnight(next_change(day), clock::zone) * 1000;
    Duration::from_millis((next - now).max(1) as u64)
}

/// "2026-12-27 2026-12-27 2027-01-03": other dates, for tests.
fn for_tests() -> Option<Dates> {
    let text = config::wrapped_dates();
    let mut days = text.split(' ').map(Day::read);
    let (start, cutoff, end) = (days.next()??, days.next()??, days.next()??);
    Some(Dates {
        year: Day(cutoff.0 - 1).parts().0,
        start,
        cutoff,
        end,
    })
}

/// This year until today, for a test Wrapped.
#[cfg(any(not(feature = "release"), feature = "wrapped-test"))]
pub fn until_today() -> Dates {
    let today = now().1;
    let tomorrow = Day(today.0 + 1);
    Dates {
        year: today.parts().0,
        start: today,
        cutoff: tomorrow,
        end: tomorrow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Day {
        Day::read(text).unwrap()
    }

    #[test]
    fn years() {
        for (today, year, next) in [
            ("2025-12-20", None, "2026-12-27"),
            ("2026-12-26", None, "2026-12-27"),
            ("2026-12-27", Some(2026), "2027-01-04"),
            ("2027-01-03", Some(2026), "2027-01-04"),
            ("2027-01-04", None, "2027-12-15"),
            ("2027-12-14", None, "2027-12-15"),
            ("2027-12-15", Some(2027), "2028-01-16"),
            ("2028-01-15", Some(2027), "2028-01-16"),
            ("2028-01-16", None, "2028-12-15"),
        ] {
            assert_eq!(on(day(today)).map(|d| d.year), year, "{today}");
            assert_eq!(next_change(day(today)), day(next), "{today}");
        }
        assert_eq!(Dates::of(2026).cutoff, day("2026-12-27"));
        assert_eq!(Dates::of(2027).cutoff, day("2027-12-15"));
    }

    #[test]
    fn windows() {
        let window = Dates::of(2026).window();
        for (at, want) in [
            ("2025-12-31", false),
            ("2026-01-01", true),
            ("2026-12-26", true),
            ("2026-12-27", false),
        ] {
            assert_eq!(window.contains(day(at)), want, "{at}");
        }
    }

    #[test]
    fn midnights() {
        assert_eq!(midnight(Day(1), |_| 60), 86400 - 3600);
        // The clocks go forward an hour later that night.
        let zone: Zone = |time| if time >= 86400 * 1000 { 120 } else { 60 };
        assert_eq!(midnight(Day(1), zone), 86400 - 3600);
    }
}
