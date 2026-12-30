//! What Koushin itself saw in a year, counted from the statistics.

mod events;
mod habits;
mod openings;
#[cfg(all(test, not(feature = "release")))]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};

#[cfg(not(feature = "release"))]
use serde::Deserialize;

use super::dates::Window;
use crate::date::{Day, Local};
use crate::stats::event;
pub use events::{Event, Watch};
pub use habits::{Episode, Habits};
pub use openings::Opening;

/// Shorter ones are only a look at a file.
const SHORTEST: f64 = 30.0;
/// After a longer break (in milliseconds) it's another evening.
const BREAK: i64 = 30 * 60 * 1000;
/// This many finished episodes without a break are a marathon.
pub const MARATHON: i64 = 3;

/// Times are in milliseconds since 1970, and lengths in seconds.
#[derive(Debug, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Year {
    /// The first thing that was ever recorded, and the time zone there.
    pub first: Option<(i64, i32)>,
    pub play: f64,
    pub paused: f64,
    /// How often an episode was watched, and how often until the end.
    pub viewings: i64,
    pub finished: i64,
    pub days: BTreeMap<Day, f64>,
    pub hours: [f64; 24],
    /// Sunday first.
    pub weekdays: [f64; 7],
    /// The most watched first.
    pub shows: Vec<Show>,
    pub longest: Sitting,
    pub marathons: i64,
    /// The one of the most episodes first.
    pub openings: Vec<Opening>,
    /// Who was there in watch parties, the most time first.
    pub people: Vec<Person>,
    pub starts: i64,
    pub crashes: i64,
    /// How long Koushin was open.
    pub open: f64,
    pub parties: i64,
    pub party: f64,
    pub habits: Habits,
}

#[derive(Debug, Clone, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Show {
    pub key: String,
    /// On AniList, or 0.
    pub id: u32,
    pub title: String,
    pub play: f64,
    pub finished: i64,
    /// Without counting one twice.
    pub episodes: i64,
}

impl Show {
    fn new(key: &str, watch: &Watch) -> Show {
        Show {
            key: key.into(),
            id: watch.id,
            title: watch.title().into(),
            ..Show::default()
        }
    }
}

/// Episodes without a long break.
#[derive(Debug, Clone, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Sitting {
    pub start: i64,
    pub zone: i32,
    pub play: f64,
    pub finished: i64,
}

#[derive(Debug, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub play: f64,
    pub finished: i64,
}

/// The same for every episode of a show.
fn key(id: u32, title: &str) -> String {
    if id > 0 {
        return format!("a{id}");
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if title.is_empty() {
        title
    } else {
        format!("t{title}")
    }
}

impl Watch {
    fn title(&self) -> &str {
        let filled = |t: &&&String| !t.trim().is_empty();
        [&self.title, &self.parsed_title]
            .iter()
            .find(filled)
            .map_or("", |t| t.as_str())
    }

    fn key(&self) -> String {
        key(self.id, self.title())
    }
}

/// Counts the year. The events before it only say which episodes were seen
/// before.
pub fn count(events: &[Event], window: Window) -> Year {
    let mut year = Year::default();
    let mut shows = HashMap::<String, Show>::new();
    let mut people = HashMap::<i64, Person>::new();
    let mut finished = HashSet::<String>::new();
    let mut viewings = Vec::new();
    let mut habits = habits::Counter::default();
    let mut sitting = Sitting::default();
    let mut last_end = 0;

    for e in events {
        if year.first.is_none_or(|(time, _)| e.time < time) {
            year.first = Some((e.time, e.zone));
        }
        let here = window.contains(Local::new(e.time, e.zone).day);
        if here {
            habits.event(e);
        }
        match e.kind.as_str() {
            event::WATCHED => {
                let Some(w) = &e.watch else { continue };
                // One that ended after the year could have begun in it.
                year.add_play(w, e.zone, window);
                if !here || w.play < SHORTEST {
                    continue;
                }
                viewings.push(w);
                let key = w.key();
                let show = shows.entry(key.clone()).or_insert_with(|| Show::new(&key, w));
                habits.watch(w, e.zone, &key);
                show.play += w.play;
                year.viewings += 1;
                year.paused += w.paused;
                if w.finished {
                    year.finished += 1;
                    show.finished += 1;
                    show.episodes += i64::from(finished.insert(format!("{key}:{}", w.episode)));
                }
                if !w.party.is_empty() {
                    year.party += w.play;
                }
                for p in w.with.iter().filter(|p| p.id > 0 && p.together > 0.0) {
                    let person = people.entry(p.id).or_default();
                    person.id = p.id;
                    if !p.name.is_empty() {
                        person.name.clone_from(&p.name);
                    }
                    person.play += p.together;
                    person.finished += i64::from(w.finished);
                }

                if sitting.start == 0 || w.start - last_end > BREAK {
                    sitting = Sitting {
                        start: w.start,
                        zone: e.zone,
                        ..Sitting::default()
                    };
                }
                last_end = w.end;
                sitting.play += w.play;
                if w.finished {
                    sitting.finished += 1;
                    year.marathons += i64::from(sitting.finished == MARATHON);
                }
                habits.sitting(sitting.finished);
                if sitting.play > year.longest.play {
                    year.longest = sitting.clone();
                }
            }
            _ if !here => {}
            event::APP_START => year.starts += 1,
            event::APP_STOP | event::APP_CRASHED => {
                year.crashes += i64::from(e.kind == event::APP_CRASHED);
                let days = e.app.iter().flat_map(|a| &a.days);
                year.open += days.filter(|(day, _)| window.contains(**day)).map(|(_, s)| s).sum::<f64>();
            }
            event::PARTY_END => year.parties += 1,
            _ => {}
        }
    }

    year.shows = shows.into_values().collect();
    year.shows
        .sort_by(|a, b| b.play.total_cmp(&a.play).then_with(|| a.key.cmp(&b.key)));
    year.people = people.into_values().collect();
    year.people.sort_by(|a, b| b.play.total_cmp(&a.play).then(a.id.cmp(&b.id)));
    year.habits = habits.finish(&year.days, window);
    year.openings = openings::count(&viewings);
    year
}

impl Year {
    /// Adds the part of the playing time that's in the year.
    fn add_play(&mut self, w: &Watch, zone: i32, window: Window) {
        let mut add = |time: i64, seconds: f64| {
            let at = Local::new(time, zone);
            if seconds > 0.0 && window.contains(at.day) {
                self.play += seconds;
                self.hours[at.hour()] += seconds;
                self.weekdays[at.day.weekday()] += seconds;
                *self.days.entry(at.day).or_default() += seconds;
            }
        };
        if w.hours.is_empty() {
            add(w.end, w.play);
        }
        for (hour, seconds) in &w.hours {
            add(hour * 1000, *seconds as f64);
        }
    }

    /// The part between 22:00 and 5:00, from 0 to 1.
    pub fn late(&self) -> f64 {
        if self.play <= 0.0 {
            return 0.0;
        }
        let late: f64 = self.hours[22..].iter().chain(&self.hours[..5]).sum();
        late / self.play
    }

    /// The hour with the most playing time, or -1.
    pub fn peak_hour(&self) -> i64 {
        let mut best = -1;
        for (hour, seconds) in (0..).zip(self.hours) {
            if seconds > 0.0 && (best < 0 || seconds > self.hours[best as usize]) {
                best = hour;
            }
        }
        best
    }
}
