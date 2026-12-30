//! The numbers of the year, and the best and most watched shows.

use std::collections::{BTreeMap, HashMap};

use super::entries::{Act, Kind, Seen};
use super::{hours, round_to, Builder};
use crate::date::Day;
use crate::wrapped::anilist::data::{AniList, Entry};
use crate::wrapped::doc::{self, Number, ANILIST, KOUSHIN};

fn number(value: f64) -> Number {
    Number {
        value,
        source: ANILIST,
        ..Number::default()
    }
}

/// The score the way the user gave it. If AniList only says how much it is out
/// of 100, that's changed into the others.
pub fn shown_score(format: &str, e: &Entry) -> String {
    let pick = |score: f64, most: f64, other: f64| {
        let score = if score > 0.0 && score <= most { score } else { other };
        score.clamp(0.0, most)
    };
    match format {
        "POINT_10_DECIMAL" => round_to(pick(e.s10d, 10.0, e.score / 10.0), 10.0).to_string(),
        "POINT_10" => pick(e.s10, 10.0, (e.score / 10.0).round()).trunc().to_string(),
        "POINT_5" => format!("{}★", pick(e.s5, 5.0, ((e.score + 10.0) / 20.0).round()).trunc()),
        "POINT_3" => {
            let other = match e.score {
                s if s > 70.0 => 3.0,
                s if s > 45.0 => 2.0,
                _ => 1.0,
            };
            match pick(e.s3, 3.0, other) as u8 {
                3 => "🙂",
                2 => "😐",
                _ => "🙁",
            }
            .into()
        }
        _ => e.score.round().to_string(),
    }
}

/// How many episodes or chapters every month had, and the best one, if there
/// are enough months.
pub fn per_month<'a>(acts: impl Iterator<Item = &'a Act<'a>>) -> Option<([i64; 12], i64)> {
    let mut months = [0; 12];
    for act in acts {
        months[act.at.day.parts().1 as usize - 1] += act.count();
    }
    let used = months.iter().filter(|n| **n > 0).count();
    (used >= 3).then(|| (months, best(&months)))
}

/// Where the highest number is. The first one, if there are more.
fn best(numbers: &[i64]) -> i64 {
    let most = numbers.iter().max();
    numbers.iter().position(|n| Some(n) == most).unwrap_or(0) as i64
}

fn is_scored(seen: &Seen) -> bool {
    seen.entry.score > 0.0 && (seen.count > 0 || seen.completed)
}

impl Builder<'_> {
    pub fn numbers(&mut self, anime: &[Seen], manga: &[Seen]) {
        if anime.is_empty() && manga.is_empty() {
            return;
        }
        let count = |seen: &[Seen]| Number {
            at_least: seen.iter().any(|s| s.at_least),
            ..number(seen.iter().map(|s| s.count).sum::<i64>() as f64)
        };
        let some = |seen: &[Seen], number: Number| (!seen.is_empty()).then_some(number);
        let minutes: f64 = anime.iter().map(|s| s.minutes).sum();
        self.doc.numbers = Some(doc::Numbers {
            anime: some(anime, number(anime.len() as f64)),
            episodes: some(anime, count(anime)),
            hours: some(
                anime,
                Number {
                    value: (minutes / 60.0).round(),
                    estimate: true,
                    ..count(anime)
                },
            ),
            manga: some(manga, number(manga.len() as f64)),
            chapters: some(manga, count(manga)),
        });
    }

    pub fn top(&mut self, anime: &[Seen]) {
        let list = self.ranked(anime);
        if list.len() < 3 {
            return;
        }
        let items = list.iter().take(5).map(|s| doc::TopItem {
            media: self.show(s),
            episodes: s.count,
            hours: hours(s.minutes),
            score: s.entry.score as i64,
            rewatch: s.again,
        });
        let top = doc::Top {
            source: ANILIST,
            estimate: true,
            items: items.collect(),
        };
        self.guess_top(&list);
        self.doc.top = Some(top);
    }

    /// The best scored ones. If scores are the same, those that were finished
    /// this year come first, then those with the most time.
    pub fn best_scored(&mut self, seen: &[Seen], manga: bool) -> Option<doc::Rated> {
        let scored: Vec<_> = seen.iter().filter(|s| is_scored(s)).collect();
        let mut shown: Vec<_> = scored.iter().copied().filter(|s| self.visible(s)).collect();
        if scored.len() < 3 || shown.is_empty() {
            return None;
        }
        shown.sort_by(|a, b| {
            let score = b.entry.score.total_cmp(&a.entry.score);
            score
                .then(b.completed.cmp(&a.completed))
                .then(b.minutes.total_cmp(&a.minutes))
                .then(b.count.cmp(&a.count))
                .then(b.media.mean_score.cmp(&a.media.mean_score))
                .then(a.media.id.cmp(&b.media.id))
        });
        let mut items = Vec::new();
        let mut before = 0.0;
        for s in shown.iter().take(5) {
            let score = s.entry.score;
            items.push(doc::RatedItem {
                media: self.media(manga, s.media, s.entry.private),
                score: score as i64,
                shown: shown_score(&self.doc.score_format, s.entry),
                average: s.media.mean_score,
                hours: hours(s.minutes),
                episodes: s.count,
                tied: score == before,
            });
            before = score;
        }
        Some(doc::Rated {
            source: ANILIST,
            scored: scored.len() as i64,
            items,
            more_at_last: shown.iter().skip(5).filter(|s| s.entry.score == before).count() as i64,
        })
    }

    pub fn rated(&mut self, anime: &[Seen]) {
        let Some(rated) = self.best_scored(anime, false) else {
            return;
        };
        self.guess_rated(&rated, anime);
        self.doc.rated = Some(rated);
    }

    /// The genre with the best scores. A few good ones can't win against one
    /// that the user watches all the time: every genre gets 8 average shows
    /// added to it.
    pub fn fav_genre(&mut self, anime: &[Seen]) {
        const ADDED: f64 = 8.0;
        let scored: Vec<_> = anime.iter().filter(|s| is_scored(s)).collect();
        if scored.len() < 6 {
            return;
        }
        let sum = |seen: &[&Seen]| seen.iter().map(|s| s.entry.score).sum::<f64>();
        let average = sum(&scored) / scored.len() as f64;
        let mut genres = BTreeMap::<&str, Vec<&Seen>>::new();
        for s in &scored {
            for genre in s.media.genres.iter() {
                genres.entry(genre).or_default().push(s);
            }
        }
        let least = (scored.len() as f64 * 0.08).ceil().max(3.0) as usize;
        let points = |seen: &[&Seen]| (sum(seen) + ADDED * average) / (seen.len() as f64 + ADDED);
        // From the end, so the first name wins.
        let enough = genres.into_iter().rev().filter(|(_, seen)| seen.len() >= least);
        let best = enough.max_by(|(_, a), (_, b)| points(a).total_cmp(&points(b)).then(a.len().cmp(&b.len())));
        let Some((name, mut seen)) = best else { return };
        seen.sort_by(|a, b| b.entry.score.total_cmp(&a.entry.score));
        let score = round_to(sum(&seen) / seen.len() as f64, 10.0);
        let count = seen.len() as i64;
        seen.retain(|s| self.visible(s));
        self.doc.fav_genre = Some(doc::FavGenre {
            source: ANILIST,
            name: name.into(),
            score,
            count,
            media: self.shows(seen, 3),
        });
    }

    pub fn months(&mut self) {
        let months = per_month(self.acts.iter().filter(|a| a.is_anime()));
        self.doc.months = months.map(|(values, best)| doc::Months {
            source: ANILIST,
            unit: "episodes".into(),
            values,
            best,
        });
    }

    pub fn genres(&mut self, al: &AniList, anime: &[Seen]) {
        let known: Vec<_> = anime
            .iter()
            .filter(|s| s.minutes > 0.0 && !s.media.genres.is_empty())
            .collect();
        if known.len() < 4 {
            return;
        }
        let mut all = 0.0;
        let mut minutes = BTreeMap::<&str, f64>::new();
        for s in known {
            all += s.minutes;
            for genre in s.media.genres.iter() {
                *minutes.entry(genre).or_default() += s.minutes;
            }
        }
        let ever = &al.viewer.statistics.anime;
        let all_time = |name: &str| {
            let genre = ever.genres.iter().find(|g| g.genre == name);
            let share = genre.map(|g| g.minutes_watched as f64 / ever.minutes_watched as f64);
            share.filter(|_| ever.minutes_watched > 0).unwrap_or(0.0)
        };
        let genre = |(name, part): (&str, f64)| doc::Genre {
            name: name.into(),
            share: round_to(part / all, 1000.0),
            all_time: round_to(all_time(name), 1000.0),
        };
        let mut items: Vec<_> = minutes.into_iter().map(genre).collect();
        items.sort_by(|a, b| b.share.total_cmp(&a.share));
        items.truncate(5);
        self.doc.genres = Some(doc::Genres { source: ANILIST, items });
    }

    /// Whether the shows are new, and the season with the most of them.
    pub fn seasons(&mut self, anime: &[Seen]) {
        let list = self.ranked(anime);
        let year = self.window.year;
        let (mut new, mut older) = (0, 0);
        let mut seasons = HashMap::<&str, Vec<&Seen>>::new();
        for &s in &list {
            let start = s.media.start_date.year.unwrap_or(0);
            if s.media.season_year == year || s.media.season_year == 0 && start == year {
                new += 1;
                if s.media.season_year == year {
                    seasons.entry(&s.media.season).or_default().push(s);
                }
            } else if (1..year).contains(&start) {
                older += 1;
            }
        }
        if new + older < 3 {
            return;
        }
        let minutes = |seen: &[&Seen]| seen.iter().map(|s| s.minutes).sum::<f64>();
        let named = ["FALL", "SUMMER", "SPRING", "WINTER"]
            .into_iter()
            .filter_map(|name| Some((name, seasons.remove(name)?)));
        let best = named.max_by(|(_, a), (_, b)| a.len().cmp(&b.len()).then(minutes(a).total_cmp(&minutes(b))));
        let (season, seen) = best.filter(|(_, seen)| seen.len() >= 2).unwrap_or_default();
        self.doc.seasons = Some(doc::Seasons {
            source: ANILIST,
            seasonal: new,
            older,
            season: season.into(),
            count: seen.len() as i64,
            media: self.shows(seen, 3),
        });
    }

    /// How different the scores are from everyone else's.
    pub fn taste(&mut self, anime: &[Seen]) {
        let scored = anime.iter().filter(|s| s.entry.score > 0.0 && s.media.mean_score > 0);
        let mut scored: Vec<_> = scored.map(|s| (s, s.entry.score as i64 - s.media.mean_score)).collect();
        if scored.len() < 5 {
            return;
        }
        let sum: i64 = scored.iter().map(|(_, d)| d).sum();
        scored.sort_by_key(|(s, d)| (-d.abs(), s.media.id));
        let mut hot_takes = Vec::new();
        for (s, d) in &scored {
            if hot_takes.len() == 3 || d.abs() < 15 {
                break;
            }
            if !self.visible(s) {
                continue;
            }
            hot_takes.push(doc::HotTake {
                media: self.show(s),
                score: s.entry.score as i64,
                shown: shown_score(&self.doc.score_format, s.entry),
                average: s.media.mean_score,
            });
        }
        self.doc.taste = Some(doc::Taste {
            source: ANILIST,
            scored: scored.len() as i64,
            mean_delta: round_to(sum as f64 / scored.len() as f64, 10.0),
            hot_takes,
        });
    }

    pub fn finished(&mut self, anime: &[Seen]) {
        let mut done: Vec<_> = anime.iter().filter(|s| s.completed).collect();
        let dropped: Vec<_> = anime.iter().filter(|s| s.dropped).collect();
        if done.len() + dropped.len() < 3 {
            return;
        }
        let completed = number(done.len() as f64);
        done.retain(|s| self.visible(s));
        done.sort_by(|a, b| b.minutes.total_cmp(&a.minutes));
        self.doc.finished = Some(doc::Finished {
            source: ANILIST,
            completed,
            dropped: Number {
                estimate: dropped.iter().any(|s| s.maybe_dropped),
                ..number(dropped.len() as f64)
            },
            quick_drops: dropped.iter().filter(|s| s.entry.progress <= 3).count() as i64,
            media: self.shows(done, 3),
        });
    }

    /// The episodes of every day, or the minutes if only Koushin knows them.
    pub fn calendar(&mut self) {
        let first = self.window.first();
        let mut days = vec![0; (self.window.cutoff.0 - first.0) as usize];
        let mut add = |day: Day, count: i64| {
            let place = usize::try_from(day.0 - first.0).ok();
            if let Some(there) = place.and_then(|n| days.get_mut(n)) {
                *there += count;
            }
        };
        let (mut source, mut unit) = (ANILIST, "episodes");
        if self.from.anilist.is_some() {
            for act in self.acts.iter().filter(|a| a.is_anime()) {
                // The last episode is only logged as "completed".
                let last = matches!(act.kind, Kind::Completed | Kind::CompletedAgain);
                add(act.at.day, act.count() + i64::from(last));
            }
        } else {
            (source, unit) = (KOUSHIN, "minutes");
            for (day, seconds) in self.from.koushin.days.iter().filter(|(_, s)| **s >= 60.0) {
                add(*day, (seconds / 60.0).round() as i64);
            }
        }
        let active = days.iter().filter(|n| **n > 0).count() as i64;
        if active < 5 {
            return;
        }
        let (mut streak, mut streak_from, mut now) = (0, 0, 0);
        for (n, count) in (0..).zip(&days) {
            now = if *count > 0 { now + 1 } else { 0 };
            if now > streak {
                (streak, streak_from) = (now, n + 1 - now);
            }
        }
        self.doc.calendar = Some(doc::Calendar {
            source,
            unit: unit.into(),
            active,
            best: best(&days),
            streak,
            streak_from,
            days,
        });
    }
}
