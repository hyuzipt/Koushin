//! Turns AniList's and Koushin's year into what the pages show. It's only
//! counting: the internet and the clock aren't needed here.
//!
//! What is from this year:
//! - The activity on AniList says when something was watched. "12 - 14" are 3
//!   episodes. When an entry was changed the last time says nothing.
//! - Scores and how popular something is are the ones of now.

mod anime;
mod entries;
mod extra;
mod games;
mod koushin;
mod manga;
mod people;
mod personality;
mod rank;

use std::collections::{BTreeMap, HashMap, HashSet};

use super::anilist::data::{AniList, Media};
use super::dates::{Dates, Window, Zone};
use super::doc::{self, Doc};
use super::images;
use super::opening::Chosen;
use super::year::Year;
use crate::date::Local;
use entries::{Act, Seen};
pub use games::{gives_away, opening_shows, OpeningShow};

pub struct Inputs {
    pub dates: Dates,
    /// In milliseconds since 1970.
    pub now: i64,
    pub zone: Zone,
    pub koushin: Year,
    pub anilist: Option<AniList>,
    /// Shows that Koushin saw, but that aren't on the list.
    pub others: HashMap<u32, Media>,
    pub opening: Option<Chosen>,
}

impl Inputs {
    /// Without anything in it yet.
    pub fn new(dates: Dates, now: i64, zone: Zone) -> Inputs {
        Inputs {
            dates,
            now,
            zone,
            koushin: Year::default(),
            anilist: None,
            others: HashMap::new(),
            opening: None,
        }
    }
}

struct Builder<'a> {
    from: &'a Inputs,
    window: Window,
    /// The adult content setting on AniList.
    adult: bool,
    /// What counts as watched and read this year, the oldest first.
    acts: Vec<Act<'a>>,
    by_media: HashMap<u32, Vec<Act<'a>>>,
    played: HashSet<u32>,
    doc: Doc,
    images: BTreeMap<String, String>,
}

/// What the pages show, and the address of every picture in it.
pub fn build(from: &Inputs) -> (Doc, BTreeMap<String, String>) {
    let mut b = Builder::new(from);
    let (mut anime, mut manga) = (Vec::new(), Vec::new());
    if let Some(al) = &from.anilist {
        b.account(al);
        anime = b.seen(&al.anime, false);
        manga = b.seen(&al.manga, true);
        b.numbers(&anime, &manga);
        b.rank(al);
        b.watch_order(&anime);
        b.top(&anime);
        b.rated(&anime);
        b.months();
        b.genres(al, &anime);
        b.fav_genre(&anime);
        b.people(al, &anime);
        b.seasons(&anime);
        b.taste(&anime);
        b.finished(&anime);
        b.manga(&manga);
        b.fast(&anime);
        b.gems(&anime);
        b.stayed(al, &anime);
        b.decades(&anime);
        b.crew(al, &anime);
        b.tags(al, &anime);
        b.backlog(al, &anime);
        b.simulcast(al);
        b.movies(&anime);
        b.same_voice(al, &anime);
        b.covers(&anime);
    }
    b.calendar();
    b.koushin();
    b.guess_opening();
    b.personality(&anime, &manga);
    b.guess_hours();
    (b.doc, b.images)
}

/// The shows that AniList should say more about: the one with the most heard
/// opening, and the most watched ones.
pub fn shows_for_credits(from: &Inputs) -> Vec<u32> {
    let mut ids = Vec::new();
    let opening = from.koushin.openings.iter().find(|o| o.episodes >= 3);
    ids.extend(opening.map(|o| o.show));
    if let Some(al) = &from.anilist {
        let mut b = Builder::new(from);
        b.adult = true;
        let seen = b.seen(&al.anime, false);
        ids.extend(b.ranked(&seen).iter().map(|s| s.media.id));
    }
    let mut known = HashSet::new();
    ids.retain(|id| *id > 0 && known.insert(*id));
    ids.truncate(100);
    ids
}

/// Those that could have aired this year: new ones, and long ones.
pub fn shows_that_aired(from: &Inputs, ids: &[u32]) -> Vec<u32> {
    let year = from.dates.year;
    let aired = |m: &Media| {
        let new = m.season_year == year || m.season_year == year - 1 && m.season == "FALL";
        m.format != "MOVIE" && (new || m.episodes == 0)
    };
    let entries = from.anilist.iter().flat_map(|al| &al.anime);
    let all: HashSet<u32> = entries.filter(|e| aired(&e.media)).map(|e| e.media.id).collect();
    ids.iter().copied().filter(|id| all.contains(id)).take(40).collect()
}

fn round_to(value: f64, steps: f64) -> f64 {
    (value * steps).round() / steps
}

/// "61%"
fn percent(part: f64) -> String {
    format!("{}%", (part * 100.0).round())
}

/// Hours with one digit after the point.
fn hours(minutes: f64) -> f64 {
    (minutes / 6.0).round() / 10.0
}

impl<'a> Builder<'a> {
    fn new(from: &'a Inputs) -> Builder<'a> {
        let dates = from.dates;
        let window = dates.window();
        let zone = (from.zone)(from.now);
        let now = Local::new(from.now, zone);
        let mut ahead = "Z".to_string();
        if zone != 0 {
            let sign = if zone < 0 { '-' } else { '+' };
            ahead = format!("{sign}{:02}:{:02}", zone.abs() / 60, zone.abs() % 60);
        }
        let mut b = Builder {
            from,
            window,
            adult: false,
            acts: Vec::new(),
            by_media: HashMap::new(),
            played: from.koushin.shows.iter().map(|s| s.id).collect(),
            doc: Doc {
                schema: doc::SCHEMA,
                year: dates.year,
                generated_at: format!("{}T{}:{:02}{ahead}", now.day, now.clock(), now.second % 60),
                window: doc::Window {
                    from: window.first().to_string(),
                    cutoff: dates.cutoff.to_string(),
                },
                ..Doc::default()
            },
            images: BTreeMap::new(),
        };
        if let Some(al) = &from.anilist {
            b.adult = al.viewer.options.display_adult_content;
            b.read_activity(al);
        }
        b
    }

    fn account(&mut self, al: &AniList) {
        let user = &al.viewer;
        let off = user.options.disabled_list_activity.iter();
        let source = &mut self.doc.sources.anilist;
        source.signed_in = true;
        source.activity_disabled = off
            .filter(|a| a.disabled)
            .any(|a| a.kind == "CURRENT" || a.kind == "COMPLETED");
        self.doc.score_format.clone_from(&user.media_list_options.score_format);
        self.doc.user = Some(doc::User {
            name: user.name.clone(),
            avatar: self.image("u".into(), &user.avatar.large),
        });
    }

    fn local(&self, seconds: i64) -> Local {
        Local::new(seconds * 1000, (self.from.zone)(seconds * 1000))
    }

    /// If it's from AniList, it gets downloaded, and its key is given back.
    fn image(&mut self, key: String, url: &str) -> String {
        if !images::allowed(url) {
            return String::new();
        }
        self.images.insert(key.clone(), url.into());
        key
    }

    /// AniList has a picture for people without a photo.
    fn photo(&mut self, kind: char, id: u32, url: &str) -> String {
        if url.contains("default") {
            return String::new();
        }
        self.image(format!("{kind}{id}"), url)
    }

    /// The key of a show or manga, which is on a page now.
    fn media(&mut self, manga: bool, media: &Media, private: bool) -> String {
        let key = format!("{}{}", if manga { 'm' } else { 'a' }, media.id);
        if let Some(there) = self.doc.media.get_mut(&key) {
            there.private |= private;
            return key;
        }
        let shown = doc::Media {
            title: media.name().into(),
            cover: self.image(key.clone(), &media.cover_image.large),
            color: media.cover_image.color.clone(),
            format: media.format.clone(),
            episodes: media.episodes.max(media.chapters),
            season: media.season.clone(),
            season_year: media.season_year,
            adult: media.is_adult,
            private,
        };
        self.doc.media.insert(key.clone(), shown);
        key
    }

    fn show(&mut self, seen: &Seen) -> String {
        self.media(false, seen.media, seen.entry.private)
    }

    /// The keys of the first few.
    fn shows<'s>(&mut self, seen: impl IntoIterator<Item = &'s Seen<'s>>, most: usize) -> Vec<String> {
        seen.into_iter().take(most).map(|s| self.show(s)).collect()
    }

    /// Whether it can be on a page by name.
    fn visible(&self, seen: &Seen) -> bool {
        self.adult || !seen.media.is_adult
    }
}

#[cfg(all(test, not(feature = "release")))]
mod tests;
