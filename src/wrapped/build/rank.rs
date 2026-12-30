//! "Top 5% of anime fans": the year next to other AniList users.
//!
//! AniList doesn't have numbers for this, so the steps were counted once from
//! random public accounts.

use super::Builder;
use crate::wrapped::anilist::data::{AniList, StartYear};
use crate::wrapped::doc::{self, ANILIST};

/// To be in the top (percent), it takes at least this many.
type Steps = [(i64, f64)];

struct Table {
    year: i64,
    hours: &'static Steps,
    shows: &'static Steps,
    chapters: &'static Steps,
}

/// A year that isn't here has no such page.
const TABLES: [Table; 1] = [Table {
    // Counted on 24 December 2026, from 7,400 accounts. 753 of them started 3
    // shows or more, and 371 read manga. The steps are rounded up. There are
    // too few numbers for the top 1% of chapters.
    year: 2026,
    hours: &[
        (1, 1100.0),
        (3, 600.0),
        (5, 500.0),
        (10, 350.0),
        (15, 240.0),
        (20, 185.0),
        (25, 145.0),
        (30, 115.0),
        (40, 85.0),
        (50, 55.0),
    ],
    shows: &[
        (1, 190.0),
        (3, 135.0),
        (5, 90.0),
        (10, 57.0),
        (15, 44.0),
        (20, 34.0),
        (25, 29.0),
        (30, 25.0),
        (40, 17.0),
        (50, 13.0),
    ],
    chapters: &[
        (3, 7500.0),
        (5, 5750.0),
        (10, 3050.0),
        (15, 2000.0),
        (20, 1500.0),
        (25, 1050.0),
        (30, 760.0),
        (40, 460.0),
        (50, 300.0),
    ],
}];

/// 0 is not in the top half.
fn top(steps: &Steps, value: f64) -> i64 {
    steps.iter().find(|(_, least)| value >= *least).map_or(0, |(top, _)| *top)
}

impl Builder<'_> {
    /// Both sides are counted by AniList: everything that was started in the
    /// year.
    pub fn rank(&mut self, al: &AniList) {
        let year = self.window.year;
        let Some(table) = TABLES.iter().find(|t| t.year == year) else {
            return;
        };
        let of = |years: &[_]| years.iter().rfind(|y: &&StartYear| y.start_year == year).cloned();
        let all = &al.viewer.statistics;
        let anime = of(&all.anime.start_years).unwrap_or_default();
        let manga = of(&all.manga.start_years).unwrap_or_default();
        let rank = doc::Rank {
            source: ANILIST,
            estimate: true,
            hours: top(table.hours, anime.minutes_watched as f64 / 60.0),
            shows: top(table.shows, anime.count as f64),
            chapters: top(table.chapters, manga.chapters_read as f64),
        };
        if rank.hours > 0 || rank.shows > 0 {
            self.doc.rank = Some(rank);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        for table in TABLES {
            for steps in [table.hours, table.shows, table.chapters] {
                assert!(steps.windows(2).all(|s| s[0].0 < s[1].0 && s[0].1 > s[1].1));
                let (last, least) = steps[steps.len() - 1];
                assert_eq!((last, top(steps, least), top(steps, least - 0.1)), (50, 50, 0));
                assert_eq!(top(steps, 1e9), steps[0].0);
            }
        }
    }
}
