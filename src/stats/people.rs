//! Who else was in the watch party, and when. Only people who share their
//! AniList account, and only in memory until it's known who was there for an
//! episode.

use std::collections::BTreeMap;

use super::event::{Companion, Watch};

const DAY: i64 = 24 * 60 * 60 * 1000;
const MOST_PEOPLE: usize = 200;
const MOST_STAYS: usize = 64;

#[derive(Default)]
pub struct People(BTreeMap<i64, Person>);

#[derive(Default)]
struct Person {
    name: String,
    host: bool,
    /// In milliseconds since 1970. The last one has no end yet if they're
    /// still there.
    stays: Vec<(i64, Option<i64>)>,
}

impl People {
    /// These are the ones who are there now.
    pub fn set(&mut self, here: &[Companion], now: i64) {
        for (id, person) in &mut self.0 {
            if !here.iter().any(|c| c.id == *id) {
                if let Some((_, end @ None)) = person.stays.last_mut() {
                    *end = Some(now);
                }
            }
        }
        for c in here.iter().filter(|c| c.id > 0) {
            if self.0.len() >= MOST_PEOPLE && !self.0.contains_key(&c.id) {
                continue;
            }
            let person = self.0.entry(c.id).or_default();
            (person.name, person.host) = (c.name.clone(), c.host);
            if !matches!(person.stays.last(), Some((_, None))) {
                person.stays.push((now, None));
            }
        }
        self.0.retain(|_, person| {
            person.stays.retain(|(_, end)| end.is_none_or(|end| end >= now - DAY));
            let too_many = person.stays.len().saturating_sub(MOST_STAYS);
            person.stays.drain(..too_many);
            !person.stays.is_empty()
        });
    }

    /// Who was there between these two times, and for how long.
    pub fn between(&self, from: i64, to: i64) -> Vec<Companion> {
        let seconds = |p: &Person| {
            let stay = |(start, end): &(i64, Option<i64>)| (end.unwrap_or(to).min(to) - *start.max(&from)).max(0);
            p.stays.iter().map(stay).sum::<i64>() as f64 / 1000.0
        };
        let all = self.0.iter().map(|(id, p)| Companion {
            id: *id,
            name: p.name.clone(),
            host: p.host,
            seconds: seconds(p),
        });
        all.filter(|c| c.seconds > 0.0).collect()
    }

    /// Who watched this too. Everyone gets as much of the time it played as
    /// they were there for.
    pub fn with(&self, watch: &Watch) -> Vec<Companion> {
        let all = self.between(watch.start, watch.end).into_iter().map(|c| Companion {
            seconds: watch.play * (c.seconds * 1000.0 / (watch.end - watch.start) as f64).min(1.0),
            ..c
        });
        all.filter(|c| c.seconds >= 1.0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_was_there() {
        const START: i64 = 1_700_000_000_000;
        let at = |minutes: i64| START + minutes * 60_000;
        let someone = |id: i64, name: &str| Companion {
            id,
            name: name.into(),
            host: id == 1,
            ..Companion::default()
        };
        let (ivan, helder) = (someone(1, "Ivan"), someone(2, "Helder"));
        let mut people = People::default();
        people.set(std::slice::from_ref(&ivan), at(0));
        people.set(&[ivan.clone(), helder.clone()], at(10));
        people.set(&[ivan], at(20));
        people.set(&[], at(30));

        // An episode of 24 minutes, and 20 of them played.
        let watch = Watch {
            start: at(0),
            end: at(24),
            play: 1200.0,
            ..Watch::default()
        };
        let with = people.with(&watch);
        assert_eq!(with.len(), 2);
        assert_eq!((with[0].seconds, with[0].host, &*with[0].name), (1200.0, true, "Ivan"));
        assert!((with[1].seconds - 500.0).abs() < 0.01 && !with[1].host);

        let seconds = |from, to| -> Vec<f64> { people.between(at(from), at(to)).iter().map(|c| c.seconds).collect() };
        assert_eq!(seconds(0, 30), [1800.0, 600.0]);
        assert_eq!(seconds(25, 26), [60.0]);
        assert!(seconds(31, 40).is_empty());

        // Still there
        people.set(&[helder], at(50));
        assert_eq!(people.between(at(50), at(55))[0].seconds, 300.0);
        // Forgotten after a day
        people.set(&[], at(60));
        people.set(&[], at(60 + 25 * 60));
        assert!(people.0.is_empty());
    }
}
