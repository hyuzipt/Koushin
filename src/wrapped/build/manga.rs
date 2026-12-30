//! The manga page.

use std::collections::BTreeMap;

use super::anime::per_month;
use super::entries::Seen;
use super::games::most_on_slider;
use super::{round_to, Builder};
use crate::wrapped::doc::{self, ANILIST};

/// The one with the most chapters, and its part of all of them.
fn best_genre(list: &[&Seen], all: i64) -> Option<(String, f64)> {
    let known: Vec<_> = list.iter().filter(|s| !s.media.genres.is_empty()).collect();
    let mut genres = BTreeMap::<&str, i64>::new();
    for s in &known {
        for genre in s.media.genres.iter() {
            *genres.entry(genre).or_default() += s.count;
        }
    }
    // From the end, so the first name wins.
    let (name, chapters) = genres.into_iter().rev().max_by_key(|(_, n)| *n)?;
    let part = round_to(chapters as f64 / all as f64, 1000.0);
    (known.len() >= 3).then(|| (name.into(), part))
}

impl Builder<'_> {
    pub fn manga(&mut self, manga: &[Seen]) {
        let chapters: i64 = manga.iter().map(|s| s.count).sum();
        let mut list: Vec<_> = manga.iter().filter(|s| s.count > 0 && self.visible(s)).collect();
        if chapters < 20 || list.is_empty() {
            return;
        }
        list.sort_by_key(|s| (-s.count, s.media.id));
        let top = list.iter().take(5).map(|s| doc::MangaItem {
            media: self.media(true, s.media, s.entry.private),
            chapters: s.count,
        });
        let top = top.collect();
        let acts = self.acts.iter().filter(|a| a.about.kind == "MANGA_LIST");
        let months = per_month(acts);
        let (genre, genre_share) = best_genre(&list, chapters).unwrap_or_default();
        self.doc.manga = Some(doc::Manga {
            source: ANILIST,
            chapters,
            titles: manga.len() as i64,
            top,
            started: manga.iter().filter(|s| s.started).count() as i64,
            completed: manga.iter().filter(|s| s.completed).count() as i64,
            months: months.map(|(months, _)| months.into()).unwrap_or_default(),
            best_month: months.map_or(0, |(_, best)| best),
            genre,
            genre_share,
            rated: self.best_scored(manga, true),
        });
        if chapters >= 50 {
            self.doc.games.guess_chapters = Some(doc::GuessNumber {
                answer: chapters,
                max: most_on_slider(chapters * 3),
                source: ANILIST,
                estimate: false,
            });
        }
    }
}
