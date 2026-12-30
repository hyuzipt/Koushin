//! When, how fast and in what way things were watched.

use std::collections::{BTreeMap, HashMap, HashSet};

#[cfg(not(feature = "release"))]
use serde::Deserialize;

use super::events::{Event, Watch};
use super::{Show, Window};
use crate::date::{Day, Local};
use crate::stats::event;

/// Faster than this counts as watching faster.
const FASTER: f64 = 1.05;
/// Seeks back within this many seconds are one rewind.
const SAME_REWIND: f64 = 5.0;
/// Rewinds that end up within this many seconds are to the same scene.
const SAME_SCENE: f64 = 10.0;
/// Shorter ones only correct something.
const SHORTEST_REWIND: f64 = 3.0;
/// Going back to the start is starting over.
const START: f64 = 30.0;

/// Empty when there's nothing to say.
#[derive(Debug, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize), serde(default))]
pub struct Habits {
    /// The first viewing with details, like seeks and openings, and the time
    /// zone there.
    pub details_since: Option<(i64, i32)>,
    /// The latest end of a viewing between 22:00 and 8:00.
    pub latest: Option<Episode>,
    /// The day with the most finished episodes, and how many.
    pub best_day: Option<(Day, i64)>,
    /// The most days in a row, and the first one.
    pub streak: Option<(i64, Day)>,
    /// The most finished episodes in one sitting.
    pub most_in_sitting: i64,

    /// How many were watched faster, and the seconds that saved.
    pub faster: i64,
    pub saved: f64,
    /// Its `value` is the speed.
    pub fastest: Option<Episode>,

    pub pauses: i64,
    pub seeks_forward: i64,
    pub seeks_back: i64,
    pub skipped: f64,
    pub rewound: f64,

    /// Scenes that were rewound to more than once, the most often first. The
    /// `value` is where it is.
    pub scenes: Vec<Episode>,
    /// Finished more than once.
    pub rewatched: Vec<Episode>,

    pub filler: i64,
    pub filler_shows: Vec<Show>,
    /// Seconds with Japanese and with other audio.
    pub japanese: f64,
    pub other_audio: f64,
    pub resolutions: Vec<Resolution>,
    pub party_shows: Vec<Show>,
    pub hosted: i64,
    pub most_viewers: i64,
    /// Episodes that went on the AniList list.
    pub saved_episodes: i64,
    pub updates: i64,
}

#[derive(Debug, Clone, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize), serde(default))]
pub struct Episode {
    pub key: String,
    pub id: u32,
    pub title: String,
    pub episode: String,
    pub time: i64,
    pub zone: i32,
    pub count: i64,
    pub value: f64,
}

/// "1080p", and how many finished episodes had it.
#[derive(Debug, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Resolution {
    pub name: String,
    pub count: i64,
}

#[derive(Default)]
pub struct Counter {
    so_far: Habits,
    /// How many minutes after noon the latest one was.
    lateness: i64,
    finished: BTreeMap<Day, i64>,
    rewinds: HashMap<String, Vec<Episode>>,
    seen: HashMap<String, Episode>,
    filler: HashSet<String>,
    filler_shows: HashMap<String, Show>,
    party_shows: HashMap<String, Show>,
    resolutions: HashMap<String, i64>,
}

fn add_show(shows: &mut HashMap<String, Show>, key: &str, w: &Watch) {
    let show = shows.entry(key.into()).or_insert_with(|| Show::new(key, w));
    show.play += w.play;
    show.finished += i64::from(w.finished);
}

impl Counter {
    pub fn sitting(&mut self, finished: i64) {
        self.so_far.most_in_sitting = self.so_far.most_in_sitting.max(finished);
    }

    /// Adds a viewing that wasn't just a look at the file.
    pub fn watch(&mut self, w: &Watch, zone: i32, key: &str) {
        let h = &mut self.so_far;
        let end = Local::new(w.end, zone);
        let this = format!("{key}:{}", w.episode);
        let episode = Episode {
            key: key.into(),
            id: w.id,
            title: w.title().into(),
            episode: w.episode.clone(),
            time: w.end,
            zone,
            ..Episode::default()
        };
        if !w.played.is_empty() && h.details_since.is_none_or(|(since, _)| w.start < since) {
            h.details_since = Some((w.start, zone));
        }
        let minutes = end.second / 60;
        if !(8 * 60..22 * 60).contains(&minutes) {
            let late = (minutes + 12 * 60) % (24 * 60);
            if h.latest.is_none() || late > self.lateness {
                h.latest = Some(episode.clone());
                self.lateness = late;
            }
        }
        if w.play > 0.0 && w.content > w.play * FASTER {
            h.faster += 1;
            h.saved += w.content - w.play;
            // Of the whole viewing, because a short moment at 3x isn't a record.
            let value = (w.content / w.play * 100.0).round() / 100.0;
            if w.play >= 120.0 && h.fastest.as_ref().is_none_or(|f| value > f.value) {
                h.fastest = Some(Episode {
                    value,
                    ..episode.clone()
                });
            }
        }
        h.pauses += w.pauses;
        h.seeks_forward += w.seeks_forward;
        h.seeks_back += w.seeks_back;
        h.skipped += w.skipped;
        h.rewound += w.rewound;
        for value in rewinds(&w.seeks) {
            let list = self.rewinds.entry(this.clone()).or_default();
            list.push(Episode {
                value,
                ..episode.clone()
            });
        }
        let language = w.audio.trim().to_lowercase();
        if matches!(&*language, "ja" | "jp" | "jpn") || language.starts_with("ja-") {
            h.japanese += w.play;
        } else if !matches!(&*language, "" | "und") {
            h.other_audio += w.play;
        }
        if !w.party.is_empty() {
            add_show(&mut self.party_shows, key, w);
        }
        if !w.finished {
            return;
        }
        *self.finished.entry(end.day).or_default() += 1;
        if !w.resolution.is_empty() {
            *self.resolutions.entry(w.resolution.clone()).or_default() += 1;
        }
        if !w.episode.is_empty() {
            self.seen.entry(this.clone()).or_insert(episode).count += 1;
            if w.filler == Some(true) && self.filler.insert(this) {
                h.filler += 1;
                add_show(&mut self.filler_shows, key, w);
            }
        }
    }

    /// Adds something else.
    pub fn event(&mut self, e: &Event) {
        let h = &mut self.so_far;
        match &*e.kind {
            event::PARTY_END => {
                if let Some(party) = &e.party {
                    h.hosted += i64::from(party.role == "host");
                    h.most_viewers = h.most_viewers.max(party.most_viewers);
                }
            }
            event::SAVED => h.saved_episodes += i64::from(e.anilist.as_ref().is_some_and(|a| a.ok)),
            event::UPDATED => h.updates += i64::from(e.update.as_ref().is_some_and(|u| u.result == "installed")),
            _ => {}
        }
    }

    pub fn finish(self, days: &BTreeMap<Day, f64>, window: Window) -> Habits {
        let mut h = self.so_far;
        let time = |day: &Day| days.get(day).copied().unwrap_or(0.0);
        // The earliest one of those that are just as good.
        let in_year = self.finished.iter().rev().filter(|(day, _)| window.contains(**day));
        let best = in_year.max_by(|(a, m), (b, n)| m.cmp(n).then(time(a).total_cmp(&time(b))));
        h.best_day = best.map(|(day, n)| (*day, *n));
        h.streak = longest_streak(days);
        h.scenes = most_often(self.rewinds.into_values().filter_map(busiest));
        h.rewatched = most_often(self.seen.into_values().filter(|e| e.count >= 2));
        h.filler_shows = most(self.filler_shows, |s| s.finished as f64);
        h.party_shows = most(self.party_shows, |s| s.play);
        let mut resolutions: Vec<_> = self.resolutions.into_iter().collect();
        resolutions.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let named = resolutions.into_iter().map(|(name, count)| Resolution { name, count });
        h.resolutions = named.take(3).collect();
        h
    }
}

/// Where every rewind ended up. Pressing a key a few times in a row is one.
fn rewinds(seeks: &[(f64, f64, f64)]) -> Vec<f64> {
    let mut out = Vec::new();
    let back = |(from, to, _): &(f64, f64, f64)| to < from;
    let mut left = seeks.iter().peekable();
    while let Some(&(from, mut to, mut at)) = left.next() {
        if to >= from {
            continue;
        }
        while let Some(next) = left.next_if(|s| back(s) && s.2 - at <= SAME_REWIND) {
            (to, at) = (next.1, next.2);
        }
        if from - to >= SHORTEST_REWIND && to >= START {
            out.push(to);
        }
    }
    out
}

/// The scene of an episode that most rewinds went to, if it's more than one.
fn busiest(mut rewinds: Vec<Episode>) -> Option<Episode> {
    rewinds.sort_by(|a, b| a.value.total_cmp(&b.value));
    let (mut best, mut from, mut i) = (0, 0, 0);
    for j in 0..rewinds.len() {
        while rewinds[j].value - rewinds[i].value > SAME_SCENE {
            i += 1;
        }
        if j - i + 1 > best {
            (best, from) = (j - i + 1, i);
        }
    }
    let mut scene = rewinds.into_iter().nth(from).filter(|_| best >= 2)?;
    scene.count = best as i64;
    Some(scene)
}

/// Days with less than a minute don't count.
fn longest_streak(days: &BTreeMap<Day, f64>) -> Option<(i64, Day)> {
    let mut best = None;
    let mut now: Option<(i64, Day)> = None;
    for (day, _) in days.iter().filter(|(_, seconds)| **seconds >= 60.0) {
        let goes_on = now.filter(|(n, first)| first.0 + n == day.0);
        let (n, first) = goes_on.map_or((1, *day), |(n, first)| (n + 1, first));
        now = Some((n, first));
        if best.is_none_or(|(most, _)| n > most) {
            best = now;
        }
    }
    best
}

/// The 5 that came up most often, or the earliest of those.
fn most_often(episodes: impl Iterator<Item = Episode>) -> Vec<Episode> {
    let mut all: Vec<_> = episodes.collect();
    all.sort_by(|a, b| {
        let count = b.count.cmp(&a.count).then(a.time.cmp(&b.time));
        count.then_with(|| (&a.key, &a.episode).cmp(&(&b.key, &b.episode)))
    });
    all.truncate(5);
    all
}

fn most(shows: HashMap<String, Show>, by: fn(&Show) -> f64) -> Vec<Show> {
    let mut all: Vec<_> = shows.into_values().collect();
    all.sort_by(|a, b| by(b).total_cmp(&by(a)).then_with(|| a.key.cmp(&b.key)));
    all.truncate(5);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaks() {
        let day = |text| Day::read(text).unwrap();
        let days = [
            ("2026-02-27", 100.0),
            ("2026-02-28", 100.0),
            ("2026-03-01", 100.0),
            ("2026-03-02", 30.0),
            ("2026-03-03", 100.0),
        ];
        let days = days.map(|(d, s)| (day(d), s)).into();
        assert_eq!(longest_streak(&days), Some((3, day("2026-02-27"))));
        assert_eq!(longest_streak(&BTreeMap::new()), None);
    }

    #[test]
    fn rewinding() {
        // Two presses in a row are one. Then one more to the same scene, a
        // tiny correction, one to the start, and one forward.
        let seeks = [
            (610.0, 605.0, 100.0),
            (605.0, 600.0, 101.0),
            (620.0, 604.0, 200.0),
            (700.0, 699.0, 300.0),
            (800.0, 5.0, 400.0),
            (100.0, 190.0, 500.0),
        ];
        assert_eq!(rewinds(&seeks), [600.0, 604.0]);
        let at = |value| Episode {
            value,
            ..Episode::default()
        };
        let scene = busiest([900.0, 604.0, 600.0].map(at).into()).unwrap();
        assert_eq!((scene.value, scene.count), (600.0, 2));
        assert!(busiest([900.0, 600.0].map(at).into()).is_none());
    }
}
