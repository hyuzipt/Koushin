//! The small games between the pages. The options are mixed the same way
//! every time.

use std::collections::{HashMap, HashSet};

use super::entries::{plain, same_show, Kind, Seen};
use super::{Builder, Inputs};
use crate::date::Day;
use crate::wrapped::anilist::data::Media;
use crate::wrapped::doc::{self, ANILIST, KOUSHIN};
use crate::wrapped::year::Opening;

/// The end of a slider: a round number.
pub fn most_on_slider(value: i64) -> i64 {
    let steps = [10, 25, 50, 100, 250, 500, 1000];
    let step = steps.into_iter().find(|step| value <= step * 10).unwrap_or(1000);
    (value + step - 1) / step * step
}

impl Builder<'_> {
    /// Only if the first one is clearly first.
    pub fn guess_top(&mut self, list: &[&Seen]) {
        if list.len() < 6 || list[0].minutes < 1.1 * list[1].minutes {
            return;
        }
        let mut options = self.shows([list[0], list[3], list[5]], 3);
        let answer = options[0].clone();
        options.swap(0, (self.window.year as usize + list[0].media.id as usize) % 3);
        self.doc.games.guess_top = Some(doc::GuessShow { options, answer });
    }

    /// The best scored one, and two that were watched a lot but have at
    /// least 10 points less.
    pub fn guess_rated(&mut self, rated: &doc::Rated, anime: &[Seen]) {
        let best = &rated.items[0];
        let mut others = self.ranked(anime);
        others.retain(|s| s.entry.score > 0.0 && s.entry.score as i64 <= best.score - 10);
        if rated.scored < 5 || others.len() < 2 {
            return;
        }
        let mut options = self.shows(others, 2);
        options.push(best.media.clone());
        options.swap(2, (self.window.year as usize + best.media.len()) % 3);
        self.doc.games.guess_rated = Some(doc::GuessShow {
            options,
            answer: best.media.clone(),
        });
    }

    /// "Put these in the order you started them": shows that were started this
    /// year, at least 3 weeks apart.
    pub fn watch_order(&mut self, anime: &[Seen]) {
        let mut picks: Vec<(i64, Day, &Seen)> = Vec::new();
        for s in self.ranked(anime) {
            let start = &s.entry.started_at;
            // Noon, in seconds since 1970, or exactly when it was watched.
            let first = if start.year.is_some_and(|y| y > 0) {
                // The date on the list is better than the activity.
                start.month.filter(|_| self.date_in_year(start)).map(|month| {
                    let day = start.day.filter(|d| *d > 0).unwrap_or(1);
                    let day = Day::new(self.window.year, month, day);
                    (day.0 * 86400 + 12 * 3600, day)
                })
            } else {
                let first = self.acts_of(s.media).iter().find(|a| a.is_watching());
                let first = first.filter(|a| a.kind == Kind::Watched && a.first == 1);
                first.map(|a| (a.at.day.0 * 86400 + a.at.second, a.at.day))
            };
            let Some((time, day)) = first else { continue };
            if picks.iter().all(|(other, ..)| (time - other).abs() >= 21 * 86400) {
                picks.push((time, day, s));
            }
            if picks.len() == 4 {
                break;
            }
        }
        if picks.len() < 3 {
            return;
        }
        picks.sort_by_key(|(time, ..)| *time);
        let order = picks.iter().map(|(_, day, s)| doc::OrderItem {
            media: self.show(s),
            date: day.to_string(),
        });
        self.doc.games.watch_order = order.collect();
    }

    /// AniList's hours if there are enough, or Koushin's.
    pub fn guess_hours(&mut self) {
        let hours = self.doc.numbers.as_ref().and_then(|n| n.hours.as_ref());
        let anilist = hours.map(|h| h.value).filter(|h| *h >= 10.0);
        let koushin = self.doc.koushin.as_ref().map(|k| k.hours).filter(|h| *h >= 5.0);
        let Some(answer) = anilist.or(koushin).map(|h| h.round() as i64) else {
            return;
        };
        self.doc.games.guess_hours = Some(doc::GuessNumber {
            answer,
            max: most_on_slider(answer * 3),
            source: if anilist.is_some() { ANILIST } else { KOUSHIN },
            estimate: anilist.is_some(),
        });
    }

    /// The show of the opening, and three others.
    pub fn guess_opening(&mut self) {
        let from = self.from;
        let Some(opening) = &from.opening else { return };
        let shows = opening_shows(from);
        let Some(answer) = shows.iter().find(|s| s.id == opening.show) else {
            return;
        };
        let mut picks = vec![answer];
        for s in &shows {
            // Two seasons of a show would be unfair.
            let fits = s.id != answer.id
                && !gives_away(&s.titles, &opening.song, &opening.artist)
                && picks.iter().all(|p| !same_show(p.media, s.media));
            if fits && picks.len() < 4 {
                picks.push(s);
            }
        }
        if picks.len() < 4 {
            return;
        }
        let mut options: Vec<_> = picks.iter().map(|s| self.played_show(s.id, "")).collect();
        let answer = options[0].clone();
        options.swap(0, (self.window.year as usize + opening.show as usize) % 4);
        let heard = self.doc.koushin.as_ref().and_then(|k| k.theme.as_ref());
        self.doc.games.guess_opening = Some(doc::GuessOpening {
            options,
            slug: opening.slug.clone(),
            song: opening.song.clone(),
            artist: opening.artist.clone(),
            of_year: heard.is_some_and(|t| t.media == answer && t.song == opening.song),
            answer,
        });
    }
}

pub struct OpeningShow<'a> {
    pub id: u32,
    pub titles: [&'a str; 4],
    pub media: &'a Media,
    /// The opening that Koushin heard.
    pub heard: Option<&'a Opening>,
}

/// The shows with an opening that Koushin heard first, then the most watched
/// ones. Private and adult ones are never in the game.
pub fn opening_shows(from: &Inputs) -> Vec<OpeningShow<'_>> {
    let mut media: HashMap<u32, (&Media, bool)> = from.others.iter().map(|(id, m)| (*id, (m, false))).collect();
    let mut picks = Vec::new();
    let known = |o: &&Opening| !o.theme.song.is_empty() && o.episodes >= 3;
    let heard = from.koushin.openings.iter().filter(known);
    picks.extend(heard.map(|o| (o.show, o.title.as_str(), Some(o))));
    if let Some(al) = &from.anilist {
        media.extend(al.anime.iter().map(|e| (e.media.id, (&e.media, e.private))));
        let b = Builder::new(from);
        let seen = b.seen(&al.anime, false);
        picks.extend(b.ranked(&seen).iter().map(|s| (s.media.id, "", None)));
    }
    picks.extend(from.koushin.shows.iter().map(|s| (s.id, s.title.as_str(), None)));

    let mut used = HashSet::new();
    let show = |(id, title, heard)| {
        let (media, private) = *media.get(&id)?;
        let fits = !private && !media.is_adult && !matches!(&*media.format, "MOVIE" | "MUSIC");
        let t = &media.title;
        (fits && used.insert(id)).then_some(OpeningShow {
            id,
            titles: [title, &t.english, &t.romaji, &t.native],
            media,
            heard,
        })
    };
    picks.into_iter().filter_map(show).collect()
}

/// Whether a song says which show it's from.
pub fn gives_away(titles: &[&str], song: &str, artist: &str) -> bool {
    let long = |text: &str| text.chars().count() >= 4;
    let (song, artist) = (plain(song), plain(artist));
    let titles = titles.iter().map(|t| plain(t)).filter(|t| !t.is_empty());
    titles.into_iter().any(|title| {
        [&song, &artist]
            .into_iter()
            .filter(|text| !text.is_empty())
            .any(|text| *text == title || long(&title) && text.contains(&title) || long(text) && title.contains(text.as_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_in_the_song() {
        for (title, song, artist, want) in [
            ("Sword Art Online", "crossing field", "LiSA", false),
            ("Naruto", "Naruto Main Theme", "", true),
            ("K-ON!", "Cagayake! GIRLS", "Ho-kago Tea Time", false),
            ("Dan Da Dan", "Otonoke", "Creepy Nuts", false),
            ("Air", "Fresh Air", "", false), // too short to tell
            ("進撃の巨人", "進撃の巨人", "", true),
        ] {
            assert_eq!(gives_away(&[title], song, artist), want, "{title} / {song}");
        }
    }

    #[test]
    fn sliders() {
        let ends = [7, 95, 101, 480, 2600, 31_000].map(most_on_slider);
        assert_eq!(ends, [10, 100, 125, 500, 3000, 31_000]);
    }
}
