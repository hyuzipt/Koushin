//! Dates and times, as far as Koushin needs them.

use std::borrow::Cow;
use std::fmt;

use serde::de::Error;
use serde::{Deserialize, Deserializer};

/// Days since 1 March of the year 0, to compare dates.
pub fn day(year: u32, month: u32, day: u32) -> i64 {
    // Years begin in March here, so 29 February is always the last day.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year.saturating_sub(1), month + 9)
    };
    let leap_days = i64::from(y / 4) - i64::from(y / 100) + i64::from(y / 400);
    i64::from(y) * 365 + leap_days + i64::from((153 * m + 2) / 5 + day) - 1
}

/// `day(1970, 1, 1)`, where computers start to count.
const DAY_1970: i64 = 719_468;

/// The seconds since 1970 of "2026-12-25T21:37:05.123+01:00".
pub fn read(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    let numbers = |text: &str, between: char| {
        let mut n = text.split(between).map(|n| n.parse::<u32>().ok());
        Some((n.next()??, n.next()??, n.next().unwrap_or(Some(0))?))
    };
    let (year, month, d) = numbers(date, '-')?;
    let (hours, minutes, seconds) = numbers(time.get(..8)?, ':')?;
    let zone = time[8..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let ahead = match zone.split_at_checked(1)? {
        ("Z", "") => 0,
        (sign, zone) => {
            let (h, m, _) = numbers(zone, ':')?;
            i64::from(h * 3600 + m * 60) * if sign == "-" { -1 } else { 1 }
        }
    };
    let days = day(year, month, d) - DAY_1970;
    Some(days * 86400 + i64::from(hours * 3600 + minutes * 60 + seconds) - ahead)
}

/// The other way around: "2026-12-25T20:37:05Z".
pub fn write(seconds: i64) -> String {
    let (day, s) = (Day(seconds.div_euclid(86400)), seconds.rem_euclid(86400));
    format!("{day}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// A day on the calendar, counted from 1 January 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

impl Day {
    pub fn new(year: i64, month: i64, d: i64) -> Day {
        Day(day(year.max(0) as u32, month as u32, d as u32) - DAY_1970)
    }

    // no clue how this math works, took me like 20 return by deaths
    pub fn parts(self) -> (i64, i64, i64) {
        let days = self.0 + DAY_1970;
        // Leap years repeat every 400 years.
        let (ages, n) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let y = (n - n / 1460 + n / 36524 - n / 146_096) / 365;
        let n = n - (365 * y + y / 4 - y / 100);
        let m = (5 * n + 2) / 153;
        let d = n - (153 * m + 2) / 5 + 1;
        let (month, next) = if m < 10 { (m + 3, 0) } else { (m - 9, 1) };
        (ages * 400 + y + next, month, d)
    }

    /// Sunday is 0.
    pub fn weekday(self) -> usize {
        (self.0 + 4).rem_euclid(7) as usize
    }

    /// "2026-12-27"
    pub fn read(text: &str) -> Option<Day> {
        if text.len() != 10 {
            return None;
        }
        let mut parts = text.split('-').map(|n| n.parse::<i64>().ok());
        let day = Day::new(parts.next()??, parts.next()??, parts.next()??);
        // 31 February isn't one.
        (day.to_string() == text).then_some(day)
    }
}

impl<'de> Deserialize<'de> for Day {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Day, D::Error> {
        let text = Cow::<str>::deserialize(from)?;
        Day::read(&text).ok_or_else(|| D::Error::custom("not a date"))
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (y, m, d) = self.parts();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// What a calendar and a clock on the wall say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Local {
    pub day: Day,
    /// Seconds since midnight.
    pub second: i64,
}

impl Local {
    /// `time` is in milliseconds since 1970, and `zone` is how many minutes
    /// the time there is ahead of UTC.
    pub fn new(time: i64, zone: i32) -> Local {
        let seconds = time.div_euclid(1000) + i64::from(zone) * 60;
        Local {
            day: Day(seconds.div_euclid(86400)),
            second: seconds.rem_euclid(86400),
        }
    }

    pub fn hour(self) -> usize {
        (self.second / 3600) as usize
    }

    /// "21:05"
    pub fn clock(self) -> String {
        format!("{:02}:{:02}", self.second / 3600, self.second / 60 % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days() {
        assert_eq!(day(1970, 1, 1), DAY_1970);
        assert_eq!(day(2024, 3, 1) - day(2024, 2, 28), 2);
        assert_eq!(day(2023, 3, 1) - day(2023, 2, 28), 1);
        assert_eq!(day(2024, 1, 1) - day(2023, 12, 31), 1);
        assert_eq!(day(2026, 12, 27) - day(1999, 10, 20), 9930);
    }

    #[test]
    fn times() {
        assert_eq!(read("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(read("2001-09-09T01:46:40Z"), Some(1_000_000_000));
        // with way too many decimals
        assert_eq!(read("2001-09-09T03:46:40.1234567+02:00"), Some(1_000_000_000));
        assert_eq!(read("2001-09-08T20:16:40-05:30"), Some(1_000_000_000));
        for bad in ["", "2026-12-25", "2026-12-25T", "2026-12-25T21:37:05", "2026-xx-25T21:37:05Z"] {
            assert_eq!(read(bad), None, "{bad}");
        }
        assert_eq!(write(1_000_000_000), "2001-09-09T01:46:40Z");
        // Every day from 1970 to 2106
        for n in 0..50_000 {
            let s = n * 86400 + 12345;
            assert_eq!(read(&write(s)), Some(s), "{}", write(s));
        }
    }

    #[test]
    fn calendar() {
        let day = Day::new(2026, 12, 27);
        assert_eq!((day.to_string().as_str(), day.weekday()), ("2026-12-27", 0));
        assert_eq!((day.parts(), Day(0).weekday()), ((2026, 12, 27), 4));
        assert_eq!(Day::read("2026-12-27"), Some(day));
        for bad in ["", "2026-12", "2026-02-31", "2026-1-1", "a-b-c"] {
            assert_eq!(Day::read(bad), None, "{bad}");
        }
        // 23:30 in London is already the next day in Paris.
        let late = (day.0 * 86400 + 23 * 3600 + 30 * 60) * 1000 + 999;
        let (london, paris) = (Local::new(late, 0), Local::new(late, 60));
        assert_eq!((london.day, london.clock().as_str(), london.hour()), (day, "23:30", 23));
        assert_eq!((paris.day, paris.clock().as_str()), (Day(day.0 + 1), "00:30"));
    }
}
