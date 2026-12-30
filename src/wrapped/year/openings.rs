//! Whether the user watched or skipped the opening of an episode. It's worked
//! out from what Koushin recorded, without the internet:
//!
//! - The file can have a chapter for the opening.
//! - If the start of the episode played without a gap, the opening was part of
//!   it, wherever it is.
//! - Someone who skips it does that in every episode: a jump as long as an
//!   opening, from about the same place, in 3 episodes or more.
//!
//! For all others it stays unknown.

use std::collections::HashMap;

#[cfg(not(feature = "release"))]
use serde::Deserialize;

use super::events::{Chapter, Theme, Watch};
use super::SHORTEST;
use crate::text;

/// The opening is in the first 10 minutes, or the first half.
const START: f64 = 600.0;
/// How long a jump over an opening is.
const LENGTH: std::ops::RangeInclusive<f64> = 60.0..=150.0;
/// Seeks with less time than this between them, and less than this played, are
/// one jump.
const SAME_JUMP: f64 = 5.0;
const PLAYED_BETWEEN: f64 = 6.0;
/// How different the place and the length can be in other episodes.
const PLACE: f64 = 45.0;
const DIFFERENCE: f64 = 30.0;

/// An opening, and in how many episodes it came up.
#[derive(Debug, Clone, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Opening {
    pub theme: Theme,
    pub show: u32,
    pub title: String,
    pub episodes: i64,
    pub watched: i64,
    pub skipped: i64,
}

/// Every viewing of an episode together.
#[derive(Default)]
struct Episode<'a> {
    show: String,
    id: u32,
    title: &'a str,
    /// It wasn't just a look at the file.
    viewed: bool,
    first: i64,
    duration: f64,
    played: Vec<(f64, f64)>,
    jumps: Vec<(f64, f64)>,
    chapters: &'a [Chapter],
    openings: Vec<&'a Theme>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Watched,
    Skipped,
    Unknown,
}

/// The one with the most episodes first.
pub fn count(viewings: &[&Watch]) -> Vec<Opening> {
    let mut counts: Vec<Opening> = Vec::new();
    for (episode, what) in look(viewings) {
        for theme in &episode.openings {
            let found = counts.iter().position(|c| c.theme.id == theme.id);
            let n = found.unwrap_or_else(|| {
                counts.push(Opening {
                    theme: (*theme).clone(),
                    show: episode.id,
                    title: episode.title.into(),
                    ..Opening::default()
                });
                counts.len() - 1
            });
            counts[n].episodes += 1;
            counts[n].watched += i64::from(what == What::Watched);
            counts[n].skipped += i64::from(what == What::Skipped);
        }
    }
    counts.sort_by_key(|c| -c.episodes);
    counts
}

// if u skip kiss of death i'm judging u
/// The episodes with an opening, the first one first.
fn look<'a>(viewings: &[&'a Watch]) -> Vec<(Episode<'a>, What)> {
    let mut episodes = HashMap::<String, Episode>::new();
    for &w in viewings {
        let show = w.key();
        if show.is_empty() {
            continue;
        }
        let e = episodes.entry(format!("{show}:{}", w.episode)).or_insert_with(|| Episode {
            show,
            id: w.id,
            first: w.start,
            ..Episode::default()
        });
        if !w.title().is_empty() {
            e.title = w.title();
        }
        e.viewed |= w.play >= SHORTEST;
        e.duration = e.duration.max(w.duration);
        e.first = e.first.min(w.start);
        e.played.extend(&w.played);
        e.jumps.extend(jumps(&w.seeks));
        if e.chapters.is_empty() {
            e.chapters = &w.chapters;
        }
        for theme in w.themes.iter().filter(|t| t.exact && t.kind == "OP") {
            if e.openings.iter().all(|o| o.id != theme.id) {
                e.openings.push(theme);
            }
        }
    }
    let mut all: Vec<_> = episodes.into_iter().collect();
    all.sort_by(|(a, x), (b, y)| x.first.cmp(&y.first).then_with(|| a.cmp(b)));
    let mut all: Vec<_> = all.into_iter().map(|(_, e)| e).collect();
    for e in &mut all {
        e.played = together(std::mem::take(&mut e.played));
    }
    let what: Vec<_> = all.iter().map(|e| e.opening(&all)).collect();
    let mut both: Vec<_> = all.into_iter().zip(what).collect();
    both.retain(|(e, _)| e.viewed && !e.openings.is_empty());
    both
}

/// The jumps forward. Pressing a key many times in a row is one.
fn jumps(seeks: &[(f64, f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut last = f64::NEG_INFINITY;
    for &(from, to, at) in seeks {
        match out.last_mut() {
            Some(jump) if at - last <= SAME_JUMP && (-2.0..=PLAYED_BETWEEN).contains(&(from - jump.1)) => jump.1 = to,
            _ => out.push((from, to)),
        }
        last = at;
    }
    out.retain(|(from, to)| to - from > 1.0);
    out
}

/// Parts that touch become one.
fn together(mut parts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (from, to) in parts {
        match out.last_mut() {
            Some(last) if from <= last.1 + 1.0 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

impl Episode<'_> {
    /// How many seconds from `a` to `b` played.
    fn played(&self, a: f64, b: f64) -> f64 {
        let parts = self.played.iter().map(|(from, to)| (to.min(b) - from.max(a)).max(0.0));
        parts.sum()
    }

    /// Where the chapter with the opening starts and ends.
    fn chapter(&self) -> Option<(f64, f64)> {
        let n = self.chapters.iter().position(|c| is_opening(&c.title))?;
        let from = self.chapters[n].start;
        let to = self.chapters.get(n + 1).map_or(self.duration, |c| c.start);
        // Not a whole half of the episode with that name.
        (20.0..=300.0).contains(&(to - from)).then_some((from, to))
    }

    fn could_skip_it(&self, (from, to): (f64, f64)) -> bool {
        let mut end = START + LENGTH.end();
        if self.duration > 0.0 {
            end = end.min(self.duration / 2.0);
        }
        from < end && LENGTH.contains(&(to - from))
    }

    fn opening(&self, all: &[Episode]) -> What {
        if let Some((a, b)) = self.chapter() {
            let length = b - a;
            let played = self.played(a, b);
            let over = |(from, to): &(f64, f64)| to.min(b) - from.max(a) >= 0.6 * length;
            if played >= 0.7 * length {
                return What::Watched;
            }
            if played <= 0.3 * length && self.jumps.iter().any(over) {
                return What::Skipped;
            }
        }
        let start = if self.duration > 0.0 {
            START.min(self.duration / 2.0)
        } else {
            START
        };
        if self.played(0.0, start) >= start - (0.02 * start).max(3.0) {
            return What::Watched;
        }
        let same_as = |jump: (f64, f64), other: (f64, f64)| {
            let longer = (other.1 - other.0) - (jump.1 - jump.0);
            (other.0 - jump.0).abs() <= PLACE && longer.abs() <= DIFFERENCE
        };
        let often = |&&jump: &&(f64, f64)| {
            let others = all.iter().filter(|o| {
                let same = |other: &(f64, f64)| o.could_skip_it(*other) && same_as(jump, *other);
                o.show == self.show && !std::ptr::eq(*o, self) && o.jumps.iter().any(same)
            });
            // One or two episodes could be a coincidence.
            others.count() >= 2
        };
        let mut possible = self.jumps.iter().filter(|j| self.could_skip_it(**j));
        if possible.any(|j| often(&j)) {
            What::Skipped
        } else {
            What::Unknown
        }
    }
}

/// "Opening", "OP1", "NC OP", "Intro - Song" or "The Opening", but not
/// "Operation".
fn is_opening(chapter: &str) -> bool {
    let name = chapter.trim().to_lowercase();
    if name.contains("オープニング") {
        return true;
    }
    let t: Vec<char> = name.chars().collect();
    if (0..t.len()).any(|i| text::edge(&t, i) && text::word_at(&t, i, "opening").is_some_and(|end| text::edge(&t, end))) {
        return true;
    }
    let begins = |from: usize| {
        ["op", "opening", "intro"].iter().any(|word| {
            let end = text::word_at(&t, from, word).map(|end| text::digits(&t, end));
            end.is_some_and(|end| end == t.len() || !(t[end].is_ascii_alphanumeric() || t[end] == '_'))
        })
    };
    let nc = text::word_at(&t, 0, "nc").map(|end| text::skip(&t, end, |c| c.is_ascii_whitespace()));
    begins(0) || nc.is_some_and(begins)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: f64 = 1440.0;

    fn op() -> Theme {
        Theme {
            id: 101,
            kind: "OP".into(),
            slug: "OP1".into(),
            exact: true,
            ..Theme::default()
        }
    }

    /// An episode that plays until the end, with these jumps.
    fn watch(n: i64, jumps: &[(f64, f64)]) -> Watch {
        let (mut at, mut played, mut seeks) = (0.0, Vec::new(), Vec::new());
        for &(from, to) in jumps {
            played.push((at, from));
            seeks.push((from, to, from - at));
            at = to;
        }
        played.push((at, LENGTH));
        Watch {
            id: 7,
            title: "Show".into(),
            episode: n.to_string(),
            start: n * 86_400_000,
            duration: LENGTH,
            play: 1300.0,
            played,
            seeks,
            themes: vec![op()],
            ..Watch::default()
        }
    }

    fn what(viewings: &[Watch]) -> Vec<What> {
        let all: Vec<_> = viewings.iter().collect();
        look(&all).into_iter().map(|(_, what)| what).collect()
    }

    #[test]
    fn chapter_names() {
        for yes in [
            "Opening",
            "OP",
            "op1",
            "NC OP",
            "NCOP2",
            "Intro",
            "OP - Song",
            "OP 1",
            "Opening Credits",
            "The Opening",
            " オープニング",
        ] {
            assert!(is_opening(yes), "{yes}");
        }
        for no in ["Operation", "Part A", "Introduction", "ED", "Reopening", "OPv", "", "Stop"] {
            assert!(!is_opening(no), "{no}");
        }
    }

    #[test]
    fn played_from_the_start() {
        assert_eq!(what(&[watch(2, &[])]), [What::Watched]);
        // One jump could be anything, also where the opening is.
        assert_eq!(what(&[watch(2, &[(2.0, 92.0)])]), [What::Unknown]);
        // This one is too late for an opening.
        assert_eq!(what(&[watch(2, &[(800.0, 890.0)])]), [What::Watched]);
    }

    #[test]
    fn always_skipped() {
        let mut all: Vec<_> = [(2, 160.0), (3, 195.0), (4, 210.0), (5, 175.0)]
            .map(|(n, at)| watch(n, &[(at, at + 86.0 + n as f64)]))
            .into();
        all.push(watch(6, &[]));
        let skipped = What::Skipped;
        assert_eq!(what(&all), [skipped, skipped, skipped, skipped, What::Watched]);
        assert_eq!(what(&all[..2]), [What::Unknown; 2]);
    }

    /// The right arrow key again and again is one jump.
    #[test]
    fn small_seeks() {
        let seeks: Vec<_> = (0..18)
            .map(|n| (f64::from(n) * 5.25, f64::from(n) * 5.25 + 5.0, f64::from(n) * 0.25))
            .collect();
        assert_eq!(jumps(&seeks), [(0.0, 94.25)]);
        assert_eq!(
            jumps(&[(10.0, 15.0, 1.0), (30.0, 35.0, 9.0), (50.0, 40.0, 30.0)]),
            [(10.0, 15.0), (30.0, 35.0)]
        );
    }

    #[test]
    fn with_chapters() {
        let chapters = |mut w: Watch| {
            w.chapters = [(0.0, "Prologue"), (150.0, "Opening"), (240.0, "Part A")]
                .map(|(start, title)| Chapter {
                    start,
                    title: title.into(),
                })
                .into();
            w
        };
        // Once is enough here.
        assert_eq!(what(&[chapters(watch(2, &[(150.0, 240.0)]))]), [What::Skipped]);
        assert_eq!(what(&[chapters(watch(2, &[(300.0, 390.0)]))]), [What::Watched]);
    }

    #[test]
    fn counting() {
        // Half of it twice is all of it.
        let (mut a, mut b) = (watch(2, &[]), watch(2, &[]));
        a.played = vec![(0.0, 300.0)];
        b.played = vec![(300.0, LENGTH)];
        assert_eq!(what(&[a.clone(), b.clone()]), [What::Watched]);

        let mut not_sure = watch(3, &[]);
        not_sure.themes[0].exact = false;
        let skipped = watch(4, &[(2.0, 92.0)]);
        let all = [&a, &b, &not_sure, &skipped];
        let [o] = &count(&all)[..] else { panic!() };
        assert_eq!((o.show, &*o.title, o.episodes, o.watched, o.skipped), (7, "Show", 2, 1, 0));
    }
}
