//! More pages about the shows of the year.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::entries::{brought_along, Kind, Seen};
use super::{hours, round_to, Builder};
use crate::date::Day;
use crate::wrapped::anilist::data::{AniList, Entry, Tag};
use crate::wrapped::doc::{self, ANILIST};

/// More covers don't fit on the page.
const MOST_COVERS: usize = 60;
/// Shows on fewer lists aren't well known.
pub const FEW_LISTS: i64 = 10_000;

/// Whether a tag says something without giving anything away.
fn is_good(tag: &Tag) -> bool {
    let hidden = tag.is_adult || tag.is_general_spoiler || tag.is_media_spoiler;
    let dull = matches!(&*tag.category, "Demographic" | "Technical" | "Sexual Content");
    tag.rank >= 50 && !hidden && !dull && !tag.category.starts_with("Cast") && tag.name != "Heterosexual"
}

impl Builder<'_> {
    /// The shows with 10 episodes or more that were finished the quickest.
    pub fn fast(&mut self, anime: &[Seen]) {
        let mut picks = Vec::new();
        for s in anime {
            let whole = s.completed && s.started && !s.again;
            if !whole || s.media.episodes < 10 || !self.visible(s) {
                continue;
            }
            let acts = self.acts_of(s.media);
            let logged = acts.iter().filter(|a| a.kind == Kind::Watched).count();
            let last = || acts.iter().find(|a| a.kind == Kind::Completed).map(|a| a.at.day);
            let end = s.entry.completed_at.full().or_else(last);
            let (Some(start), Some(end)) = (self.first_day(s), end) else {
                continue;
            };
            let days = end.0 - start.0 + 1;
            // It was put on the list afterwards.
            let later = days <= 2 && logged < 3 && !self.played.contains(&s.media.id);
            // Nobody watches more than 18 hours a day.
            let possible = s.media.episodes as f64 * s.media.minutes() <= (days * 18 * 60) as f64;
            if days >= 1 && possible && !later {
                picks.push((s, days));
            }
        }
        if picks.is_empty() {
            return;
        }
        let pace = |(s, days): &(&Seen, i64)| s.media.episodes as f64 / *days as f64;
        picks.sort_by(|a, b| pace(b).total_cmp(&pace(a)).then(a.0.media.id.cmp(&b.0.media.id)));
        let items = picks.iter().take(4).map(|(s, days)| doc::FastItem {
            media: self.show(s),
            episodes: s.media.episodes,
            days: *days,
        });
        let items = items.collect();
        self.doc.fast = Some(doc::Fast { source: ANILIST, items });
    }

    pub fn gems(&mut self, anime: &[Seen]) {
        let mut list = self.ranked(anime);
        list.retain(|s| s.media.popularity > 0);
        let rare = list.iter().min_by_key(|s| s.media.popularity).copied();
        // From the end, so the most watched one wins.
        let popular = list.iter().rev().max_by_key(|s| s.media.popularity).copied();
        let (Some(rare), Some(popular)) = (rare, popular) else {
            return;
        };
        if list.len() < 5 || rare.media.id == popular.media.id {
            return;
        }
        let mut on_lists = |s: &Seen| doc::Popular {
            media: self.show(s),
            lists: s.media.popularity,
        };
        let gems = doc::Gems {
            source: ANILIST,
            rare: on_lists(rare),
            popular: on_lists(popular),
            under: list.iter().filter(|s| s.media.popularity < FEW_LISTS).count() as i64,
            shows: list.len() as i64,
        };
        self.doc.gems = Some(gems);
    }

    /// Finished shows that many others dropped.
    pub fn stayed(&mut self, al: &AniList, anime: &[Seen]) {
        let mut picks = Vec::new();
        for s in anime.iter().filter(|s| s.completed && self.visible(s)) {
            let Some(details) = al.details.get(&s.media.id) else {
                continue;
            };
            let counts = &details.stats.status_distribution;
            let sum = |of: fn(&str) -> bool| counts.iter().filter(|c| of(&c.status)).map(|c| c.amount).sum::<i64>();
            let (started, dropped) = (sum(|s| s != "PLANNING"), sum(|s| s == "DROPPED"));
            if started >= 500 && dropped > 0 {
                picks.push((s, dropped as f64 / started as f64));
            }
        }
        picks.sort_by(|a, b| b.1.total_cmp(&a.1));
        if picks.len() < 3 || picks[0].1 < 0.04 {
            return;
        }
        let items = picks.iter().take(4).map(|(s, part)| doc::StayedItem {
            media: self.show(s),
            dropped: round_to(*part, 1000.0),
        });
        let items = items.collect();
        self.doc.stayed = Some(doc::Stayed { source: ANILIST, items });
    }

    pub fn decades(&mut self, anime: &[Seen]) {
        let list = self.ranked(anime);
        let year = |s: &Seen| s.media.start_date.year.filter(|y| *y > 0);
        let years: Vec<_> = list.iter().filter_map(|s| Some((year(s)?, *s))).collect();
        let Some(&(first, oldest)) = years.iter().min_by_key(|(year, _)| *year) else {
            return;
        };
        if years.len() < 3 || first >= self.window.year {
            return;
        }
        let mut decades = BTreeMap::<i64, i64>::new();
        for (year, _) in &years {
            *decades.entry(year / 10 * 10).or_default() += 1;
        }
        let last = decades.keys().next_back().copied().unwrap_or(first);
        let all = (first / 10 * 10..=last).step_by(10);
        self.doc.decades = Some(doc::Decades {
            source: ANILIST,
            oldest: self.show(oldest),
            year: first,
            items: all
                .map(|decade| doc::Decade {
                    decade,
                    shows: decades.get(&decade).copied().unwrap_or(0),
                })
                .collect(),
        });
    }

    pub fn tags(&mut self, al: &AniList, anime: &[Seen]) {
        let mut of = 0;
        // How many shows have it, and how much they're about it.
        let mut tags = HashMap::<&str, (i64, i64)>::new();
        for s in self.ranked(anime) {
            let Some(details) = al.details.get(&s.media.id).filter(|d| !d.tags.is_empty()) else {
                continue;
            };
            of += 1;
            for tag in details.tags.iter().filter(|t| is_good(t)) {
                let (shows, rank) = tags.entry(&tag.name).or_default();
                *shows += 1;
                *rank += tag.rank;
            }
        }
        let mut tags: Vec<_> = tags.into_iter().filter(|(_, (shows, _))| *shows >= 2).collect();
        if of < 5 || tags.len() < 3 {
            return;
        }
        tags.sort_by(|(a, x), (b, y)| y.cmp(x).then(a.cmp(b)));
        let items = tags.iter().take(10).map(|(name, (shows, _))| doc::Tag {
            name: (*name).into(),
            shows: *shows,
        });
        self.doc.tags = Some(doc::Tags {
            source: ANILIST,
            of,
            items: items.collect(),
        });
    }

    /// What was planned this year, and what was started after waiting on the
    /// list.
    pub fn backlog(&mut self, al: &AniList, anime: &[Seen]) {
        let acts = self.acts.iter().filter(|a| a.is_anime());
        let planned = acts.filter(|a| a.about.status.to_lowercase().contains("plans to watch"));
        let mut added: HashSet<u32> = planned.map(|a| a.about.media.id).collect();
        let brought = brought_along(&al.anime);
        let mut waiting = 0;
        for e in al.anime.iter().filter(|e| e.status == "PLANNING") {
            waiting += 1;
            if !brought.contains(&e.id) && self.in_year(e.created_at) {
                added.insert(e.media.id);
            }
        }
        let (mut started, mut days, mut longest) = (0, 0, None);
        for s in anime.iter().filter(|s| s.started && s.entry.created_at > 0) {
            let Some(first) = self.first_day(s) else { continue };
            let waited = first.0 - self.local(s.entry.created_at).day.0;
            started += i64::from(waited >= 1);
            if waited > days && self.visible(s) {
                (days, longest) = (waited, Some(s));
            }
        }
        let added = added.len() as i64;
        if added + started < 3 {
            return;
        }
        self.doc.backlog = Some(doc::Backlog {
            source: ANILIST,
            added,
            started,
            waiting,
            longest: longest.map(|s| self.show(s)).unwrap_or_default(),
            days,
        });
    }

    /// How soon after they aired in Japan episodes were watched, if that was
    /// within a week.
    pub fn simulcast(&mut self, al: &AniList) {
        const WEEK: i64 = 7 * 24 * 60 * 60;
        let mut waits = Vec::new();
        let mut shows = 0;
        let mut fastest: Option<(i64, i64, Day, &Entry)> = None;
        let mut aired: Vec<_> = al.airing.iter().collect();
        aired.sort_by_key(|(id, _)| **id);
        for (id, times) in aired {
            let Some(e) = al.anime.iter().find(|e| e.media.id == *id) else {
                continue;
            };
            if e.media.is_adult && !self.adult {
                continue;
            }
            let before = waits.len();
            let mut known = HashSet::new();
            for act in self.acts_of(&e.media) {
                let episode = match act.kind {
                    // The others of "1 - 3" were watched before.
                    Kind::Watched => act.last,
                    Kind::Completed => e.media.episodes,
                    _ => continue,
                };
                let Some(at) = times.get(&episode).filter(|at| episode > 0 && **at != 0) else {
                    continue;
                };
                let wait = act.time - at;
                if !known.insert(episode) || !(0..=WEEK).contains(&wait) {
                    continue;
                }
                waits.push(wait);
                if fastest.is_none_or(|(least, ..)| wait < least) {
                    fastest = Some((wait, episode, act.at.day, e));
                }
            }
            shows += i64::from(waits.len() > before);
        }
        let Some((wait, episode, day, e)) = fastest.filter(|_| waits.len() >= 5) else {
            return;
        };
        waits.sort_unstable();
        self.doc.simulcast = Some(doc::Simulcast {
            source: ANILIST,
            episodes: waits.len() as i64,
            shows,
            hours: hours(waits[waits.len() / 2] as f64 / 60.0),
            fastest: Some(doc::Moment {
                media: self.media(false, &e.media, e.private),
                episode: episode.to_string(),
                date: day.to_string(),
                ..doc::Moment::default()
            }),
            minutes: (wait as f64 / 60.0).round() as i64,
        });
    }

    pub fn movies(&mut self, anime: &[Seen]) {
        let watched = |s: &&Seen| s.media.format == "MOVIE" && (s.count > 0 || s.completed);
        let mut list: Vec<_> = anime.iter().filter(watched).collect();
        let count = list.len() as i64;
        let minutes = list.iter().map(|s| s.media.minutes()).sum();
        list.retain(|s| self.visible(s));
        if list.is_empty() {
            return;
        }
        list.sort_by(|a, b| b.entry.score.total_cmp(&a.entry.score));
        self.doc.movies = Some(doc::Movies {
            source: ANILIST,
            count,
            hours: hours(minutes),
            media: self.shows(list, 4),
        });
    }

    pub fn covers(&mut self, anime: &[Seen]) {
        let list = self.ranked(anime);
        if list.len() >= 6 {
            self.doc.covers = self.shows(list, MOST_COVERS);
        }
    }
}
