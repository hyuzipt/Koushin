//! What was watched and read this year, from the list and its activity.

use std::collections::HashSet;

use super::Builder;
use crate::date::{Day, Local};
use crate::text;
use crate::wrapped::anilist::data::{Activity, AniList, Date, Entry, Media};

/// Someone who adds this many things within 10 minutes brings a whole list
/// along.
const MANY: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Watched,
    Again,
    Completed,
    /// Completed another time.
    CompletedAgain,
    Dropped,
    Other,
}

#[derive(Clone, Copy)]
pub struct Act<'a> {
    pub about: &'a Activity,
    /// In seconds since 1970.
    pub time: i64,
    pub at: Local,
    pub kind: Kind,
    /// Episodes or chapters.
    pub first: i64,
    pub last: i64,
}

impl Act<'_> {
    pub fn is_watching(&self) -> bool {
        matches!(self.kind, Kind::Watched | Kind::Again)
    }

    pub fn count(&self) -> i64 {
        if self.is_watching() {
            self.last - self.first + 1
        } else {
            0
        }
    }

    pub fn is_anime(&self) -> bool {
        self.about.kind == "ANIME_LIST"
    }
}

pub struct Seen<'a> {
    pub entry: &'a Entry,
    pub media: &'a Media,
    /// Episodes or chapters, this year.
    pub count: i64,
    pub minutes: f64,
    /// It was more, but how much isn't known.
    pub at_least: bool,
    pub again: bool,
    pub started: bool,
    pub completed: bool,
    pub dropped: bool,
    /// Only the day of the last change says that it was dropped.
    pub maybe_dropped: bool,
}

/// "12 - 14", or only "12"
fn episodes(progress: &str) -> Option<(i64, i64)> {
    let mut parts = progress.trim().split('-').map(str::trim);
    let number = |t: &str| t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse::<i64>().ok()).flatten();
    let first = number(parts.next()?)?;
    let last = parts.next().map_or(Some(first), number)?;
    parts.next().is_none().then_some((first.min(last), first.max(last)))
}

pub fn classify(about: &Activity) -> (Kind, i64, i64) {
    let status = about.status.to_lowercase();
    let has = |text| status.contains(text);
    let (first, last) = episodes(&about.progress).unwrap_or((0, 0));
    let kind = if has("rewatched") || has("reread") {
        Kind::Again
    } else if has("watched") || has("read chapter") {
        Kind::Watched
    } else if has("completed") {
        Kind::Completed
    } else if has("dropped") {
        Kind::Dropped
    } else {
        Kind::Other
    };
    if last == 0 && matches!(kind, Kind::Watched | Kind::Again) {
        return (Kind::Other, first, last);
    }
    (kind, first, last)
}

/// The entries that came along with a whole list.
pub fn brought_along(list: &[Entry]) -> HashSet<u32> {
    let mut times: Vec<i64> = list.iter().map(|e| e.created_at).filter(|t| *t > 0).collect();
    times.sort_unstable();
    let mut many = HashSet::<i64>::new();
    for group in times.windows(MANY) {
        if group[MANY - 1] - group[0] <= 600 {
            many.extend(group);
        }
    }
    let with = list.iter().filter(|e| many.contains(&e.created_at));
    with.map(|e| e.id).collect()
}

impl<'a> Builder<'a> {
    pub fn in_year(&self, seconds: i64) -> bool {
        seconds > 0 && self.window.contains(self.local(seconds).day)
    }

    /// Whether a date from the list is in this year. "December 2026" is too.
    pub fn date_in_year(&self, date: &Date) -> bool {
        let (cutoff_year, cutoff_month, cutoff_day) = self.window.cutoff.parts();
        date.year == Some(self.window.year)
            && date.month.is_none_or(|month| {
                let day_fits = || date.day.is_none_or(|day| day < cutoff_day);
                cutoff_year > self.window.year || month < cutoff_month || month == cutoff_month && day_fits()
            })
    }

    /// Finds out what counts. Old shows can be added to a list much later, so
    /// what was finished in an earlier year only counts when it's watched
    /// again. The last episode of that is just "completed".
    pub fn read_activity(&mut self, al: &'a AniList) {
        let year = self.window.year;
        let finished_before = |e: &&Entry| e.completed_at.year.is_some_and(|y| y > 0 && y < year);
        let lists = al.anime.iter().chain(&al.manga);
        let old: HashSet<u32> = lists.filter(finished_before).map(|e| e.media.id).collect();
        let mut all: Vec<&Activity> = al.activities.iter().collect();
        all.sort_by_key(|a| (a.created_at, a.id));
        let mut again = HashSet::new();
        for about in all {
            let id = about.media.id;
            let (mut kind, first, last) = classify(about);
            match kind {
                Kind::Again => {
                    again.insert(id);
                }
                Kind::Completed if again.remove(&id) => kind = Kind::CompletedAgain,
                _ => {
                    if kind == Kind::Watched {
                        again.remove(&id);
                    }
                    if old.contains(&id) {
                        continue;
                    }
                }
            }
            if !self.in_year(about.created_at) {
                continue;
            }
            let act = Act {
                about,
                time: about.created_at,
                at: self.local(about.created_at),
                kind,
                first,
                last,
            };
            self.acts.push(act);
            self.by_media.entry(id).or_default().push(act);
        }
    }

    pub fn acts_of(&self, media: &Media) -> &[Act<'a>] {
        self.by_media.get(&media.id).map_or(&[], Vec::as_slice)
    }

    /// The entries of a list that are from this year.
    pub fn seen(&self, list: &'a [Entry], manga: bool) -> Vec<Seen<'a>> {
        let brought = brought_along(list);
        list.iter().filter_map(|e| self.seen_one(e, manga, &brought)).collect()
    }

    fn seen_one(&self, e: &'a Entry, manga: bool, brought: &HashSet<u32>) -> Option<Seen<'a>> {
        let media = &e.media;
        let acts = self.acts_of(media);
        let all = if manga { media.chapters } else { media.episodes };
        let planned = e.status == "PLANNING";
        let added = || !planned && !brought.contains(&e.id) && self.in_year(e.created_at);
        let mut seen = Seen {
            entry: e,
            media,
            count: 0,
            minutes: 0.0,
            at_least: false,
            again: false,
            started: self.date_in_year(&e.started_at) || e.started_at.year.is_none() && added(),
            completed: false,
            dropped: false,
            maybe_dropped: false,
        };
        // How far the user was, if that's known.
        let mut at = seen.started.then_some(0);
        let mut at_again = 0;
        let mut active = false;
        for act in acts {
            active |= !matches!(act.kind, Kind::Dropped | Kind::Other);
            match act.kind {
                Kind::Watched => {
                    let before = at.map_or(act.first - 1, |at| act.first.max(at + 1) - 1);
                    seen.count += (act.last - before).max(0);
                    at = Some(at.unwrap_or(0).max(act.last));
                }
                Kind::Again => {
                    seen.again = true;
                    if act.last <= at_again {
                        at_again = 0; // and another time
                    }
                    seen.count += (act.last - at_again.max(act.first - 1)).max(0);
                    at_again = act.last;
                }
                Kind::CompletedAgain => {
                    if all > 0 {
                        seen.count += (all - at_again).max(0);
                    }
                    at_again = 0;
                }
                Kind::Completed => {
                    seen.completed = true;
                    match at {
                        Some(before) if all > 0 => {
                            seen.count += (all - before).max(0);
                            at = Some(all);
                        }
                        Some(_) => {}
                        None => seen.at_least = true,
                    }
                }
                Kind::Dropped => seen.dropped = true,
                Kind::Other => {}
            }
        }
        seen.completed |= self.date_in_year(&e.completed_at);
        if !seen.dropped && e.status == "DROPPED" && self.in_year(e.updated_at) {
            (seen.dropped, seen.maybe_dropped) = (true, true);
        }
        let begun = seen.completed || matches!(&*e.status, "CURRENT" | "DROPPED" | "PAUSED");
        if acts.is_empty() && seen.started && begun {
            // The activity is turned off, so the list has to do.
            seen.count = e.progress;
        }
        let played = !manga && self.played.contains(&media.id);
        if !(active || seen.completed || seen.started || played) || planned && !active {
            return None;
        }
        if !manga {
            let count = if media.format == "MOVIE" && media.duration > 0 {
                seen.count.min(1)
            } else {
                seen.count
            };
            seen.minutes = count as f64 * media.minutes();
        }
        Some(seen)
    }

    /// When a show was started: the date on the list, or when the first
    /// episode was watched.
    pub fn first_day(&self, seen: &Seen) -> Option<Day> {
        seen.entry.started_at.full().or_else(|| {
            let first = self.acts_of(seen.media).iter().find(|a| a.kind == Kind::Watched)?;
            (first.first == 1).then_some(first.at.day)
        })
    }

    /// Those with a name to show and episodes, the most watched first.
    pub fn ranked<'s>(&self, seen: &'s [Seen<'a>]) -> Vec<&'s Seen<'a>> {
        let mut list: Vec<_> = seen.iter().filter(|s| s.count > 0 && self.visible(s)).collect();
        list.sort_by(|a, b| {
            let time = b.minutes.total_cmp(&a.minutes).then(b.count.cmp(&a.count));
            time.then(b.entry.score.total_cmp(&a.entry.score))
                .then(a.media.id.cmp(&b.media.id))
        });
        list
    }
}

/// Only letters and digits, so names can be compared.
pub fn plain(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether two titles look like seasons of the same show.
pub fn same_show(a: &Media, b: &Media) -> bool {
    let same = |a: &str, b: &str| {
        let words = |title: &str| -> Vec<String> {
            let text = title.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " ");
            text::tidy(&text)
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(Into::into)
                .collect()
        };
        let (a, b) = (words(a), words(b));
        let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
        same >= 2 || same == 1 && (a.len() == 1 || b.len() == 1 || a[0].len() >= 6)
    };
    same(&a.title.romaji, &b.title.romaji) || same(&a.title.english, &b.title.english)
}
