//! "Your year in one word": the habits that stand out the most.

use std::collections::{HashMap, HashSet};

use super::entries::{classify, Kind, Seen};
use super::extra::FEW_LISTS;
use super::{percent, Builder};
use crate::date::Day;
use crate::wrapped::doc::{Label, Personality};

/// The labels that fit, with how much they fit.
#[derive(Default)]
struct Labels(Vec<(f64, Label)>);

impl Labels {
    /// Only if `value` is at least `least`.
    fn add(&mut self, id: &str, name: &str, line: String, value: f64, least: f64) {
        if value >= least {
            let label = Label {
                id: id.into(),
                name: name.into(),
                line,
            };
            self.0.push((value / least, label));
        }
    }
}

fn count<'s, 'a: 's>(seen: &'s [Seen<'a>], of: impl Fn(&&Seen<'a>) -> bool) -> i64 {
    seen.iter().filter(of).count() as i64
}

fn median(mut numbers: Vec<i64>) -> i64 {
    numbers.sort_unstable();
    numbers.get(numbers.len() / 2).copied().unwrap_or(0)
}

impl Builder<'_> {
    pub fn personality(&mut self, anime: &[Seen], manga: &[Seen]) {
        let mut labels = Labels::default();
        self.times(&mut labels);
        if self.from.anilist.is_some() {
            self.finishing(&mut labels, anime);
            self.days(&mut labels);
            let again = count(anime, |s| s.again);
            let line = format!("You went back to {again} shows you'd already seen.");
            labels.add("comfort-rewatcher", "Rewatcher", line, again as f64, 2.0);
            self.popularity(&mut labels, anime);
            self.opinions(&mut labels);
            self.other_things(&mut labels, anime, manga);
        }
        let mut all = labels.0;
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut all = all.into_iter().map(|(_, label)| label);
        let Some(main) = all.next() else {
            if self.doc.numbers.is_some() || self.doc.koushin.is_some() {
                let main = Label {
                    id: "explorer".into(),
                    name: "A Bit of Everything".into(),
                    line: "No single habit ran your year. You watched whatever you felt like.".into(),
                };
                self.doc.personality = Some(Personality { main, also: Vec::new() });
            }
            return;
        };
        let also = all.filter(|l| l.name != main.name).take(2).collect();
        self.doc.personality = Some(Personality { main, also });
    }

    // imagine watching anime at 4am (it's me i'm watching anime at 4am)
    /// When things were watched. Koushin knows it best, if it was there for 10
    /// hours or more. AniList only knows when they were logged.
    fn times(&self, labels: &mut Labels) {
        let year = &self.from.koushin;
        let (mut hours, mut weekdays) = (year.hours, year.weekdays);
        let (mut all, mut what) = (year.play, "of your watching was");
        if all < 10.0 * 3600.0 {
            let Some(al) = &self.from.anilist else { return };
            (hours, weekdays, all) = ([0.0; 24], [0.0; 7], 0.0);
            what = "of your episodes were logged";
            for about in &al.activities {
                let watched = matches!(classify(about).0, Kind::Watched | Kind::Again);
                if watched && self.in_year(about.created_at) {
                    let at = self.local(about.created_at);
                    hours[at.hour()] += 1.0;
                    weekdays[at.day.weekday()] += 1.0;
                    all += 1.0;
                }
            }
            if all < 60.0 {
                return;
            }
        }
        let night = hours[22..].iter().chain(&hours[..5]).sum::<f64>() / all;
        let morning = hours[5..10].iter().sum::<f64>() / all;
        let weekend = (weekdays[0] + weekdays[6]) / all;
        let line = format!("{} {what} late at night, between 10 pm and 5 am.", percent(night));
        labels.add("night-owl", "Night Owl", line, night, 0.35);
        let line = format!("{} {what} in the morning, between 5 and 10 am.", percent(morning));
        labels.add("early-bird", "Morning Person", line, morning, 0.20);
        let line = format!("{} {what} on Saturdays and Sundays.", percent(weekend));
        labels.add("weekend-warrior", "Weekend Watcher", line, weekend, 0.55);
    }

    fn finishing(&self, labels: &mut Labels, anime: &[Seen]) {
        let started = count(anime, |s| s.started);
        let done = count(anime, |s| s.started && s.completed);
        if done >= 10 && count(anime, |s| s.dropped) <= 1 {
            let line = format!("You finished {done} of the {started} shows you started.");
            labels.add("completionist", "Completionist", line, done as f64 / started as f64, 0.8);
        }
    }

    /// Whether there were many episodes or many shows in a day.
    fn days(&self, labels: &mut Labels) {
        let mut per_show = HashMap::<(Day, u32), i64>::new();
        // A whole season at once was only logged later.
        for act in self.acts.iter().filter(|a| a.is_anime() && (1..13).contains(&a.count())) {
            *per_show.entry((act.at.day, act.about.media.id)).or_default() += act.count();
        }
        if per_show.values().sum::<i64>() >= 20 {
            let many = per_show.iter().filter(|(_, n)| **n >= 8).map(|((day, _), _)| day);
            let days = many.collect::<HashSet<_>>().len();
            let line = format!("{days} days where you watched 8 or more episodes of one show.");
            labels.add("binge-monster", "Binge Watcher", line, days as f64, 3.0);
        }
        let mut shows = HashMap::<Day, i64>::new();
        for (day, _) in per_show.keys() {
            *shows.entry(*day).or_default() += 1;
        }
        if shows.len() >= 30 {
            let many = shows.values().filter(|n| **n >= 3).count();
            let line = format!("{many} days with three or more shows on the go.");
            labels.add("multitasker", "Show Juggler", line, many as f64, 20.0);
            let one = shows.values().filter(|n| **n == 1).count() as f64 / shows.len() as f64;
            let line = format!("On {} of your anime days, you stuck to a single show.", percent(one));
            labels.add("monogamist", "One at a Time", line, one, 0.7);
        }
    }

    /// Whether the shows are old, new, popular or not, and what they're about.
    fn popularity(&self, labels: &mut Labels, anime: &[Seen]) {
        let list = self.ranked(anime);
        if list.len() < 8 {
            return;
        }
        let year = self.window.year;
        let part = |n: usize| n as f64 / list.len() as f64;
        let starts = list.iter().filter_map(|s| s.media.start_date.year);
        let starts: Vec<_> = starts.filter(|y| *y > 0).collect();
        if starts.len() >= 8 {
            let usual = median(starts);
            let line = format!("Most of what you watched came out around {usual}.");
            labels.add("time-traveller", "Old-School", line, (year - usual) as f64, 15.0);
        }
        let usual = median(list.iter().map(|s| s.media.popularity).collect()) as f64;
        let few = list.iter().filter(|s| s.media.popularity < FEW_LISTS).count();
        if part(few) >= 0.3 {
            let line = format!("{few} of your shows have fewer than 10,000 people on AniList.");
            labels.add("hidden-gems", "Niche Taste", line, part(few), 0.3);
        } else if usual > 0.0 && usual < 25_000.0 {
            let line = "You mostly watched shows few people on AniList have seen.".into();
            labels.add("hidden-gems", "Niche Taste", line, 25_000.0 / usual, 1.0);
        }
        let line = "You watched what everyone else was watching.".into();
        labels.add("hype-train", "Always in the Loop", line, usual, 250_000.0);
        let new = part(list.iter().filter(|s| s.media.season_year == year).count());
        let line = format!("{} of your shows aired in {year}, as you watched them.", percent(new));
        labels.add("simulcast", "Seasonal Watcher", line, new, 0.6);
        if let Some(genre) = self.doc.genres.as_ref().and_then(|g| g.items.first()) {
            let (name, share) = (&genre.name, genre.share);
            let line = format!("{} of your hours had {name} in them.", percent(share));
            labels.add("genre-loyalist", &format!("{name} Fan"), line, share, 0.45);
        }
    }

    fn opinions(&self, labels: &mut Labels) {
        if let Some(taste) = self.doc.taste.as_ref().filter(|t| t.scored >= 10) {
            let more = taste.mean_delta;
            let line = |points: f64, where_| format!("Your scores were {points:.0} points {where_} AniList's average.");
            labels.add("harsh-critic", "Tough Critic", line(-more, "below"), -more, 8.0);
            labels.add("generous-soul", "Easy to Please", line(more, "above"), more, 8.0);
        }
        let quick = self.doc.finished.as_ref().map_or(0, |f| f.quick_drops);
        let line = format!("You dropped {quick} shows within three episodes.");
        labels.add("three-episode-judge", "Quick to Drop", line, quick as f64, 5.0);
    }

    fn other_things(&self, labels: &mut Labels, anime: &[Seen], manga: &[Seen]) {
        let done = count(anime, |s| s.completed);
        let movies = count(anime, |s| s.completed && s.media.format == "MOVIE");
        if done >= 8 {
            let line = format!("{movies} of the {done} things you finished were movies.");
            labels.add("movie-buff", "Movie Lover", line, movies as f64 / done as f64, 0.25);
        }
        let sum = |seen: &[Seen]| seen.iter().map(|s| s.count).sum::<i64>() as f64;
        let (chapters, episodes) = (sum(manga), sum(anime));
        if chapters >= 100.0 {
            // Many, or many more than episodes.
            let next_to_anime = if episodes > 0.0 { chapters / episodes / 3.0 } else { 0.0 };
            let line = format!("You read {chapters} manga chapters.");
            let value = next_to_anime.max(chapters / 1000.0);
            labels.add("manga-goblin", "Bookworm", line, value, 1.0);
        }
    }
}
