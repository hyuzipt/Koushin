//! The opening and ending of the episode that's playing, from AnimeThemes
//! (animethemes.moe).

mod episode;
mod saved;
mod site;

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::log;
use crate::stats::{self, Theme};
use crate::windows::{browser, http};
use crate::wrapped::is_for_tests;
use site::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// "OP: song - artist"
    pub text: String,
    page: String,
    anime_page: String,
    about: Theme,
}

pub fn for_stats(themes: &[Shown]) -> Vec<Theme> {
    themes.iter().map(|t| t.about.clone()).collect()
}

#[cfg(test)]
impl Shown {
    pub fn new(text: &str) -> Shown {
        Shown {
            text: text.into(),
            page: String::new(),
            anime_page: String::new(),
            about: Theme::default(),
        }
    }
}

/// Rate limited or down. No requests until then.
static REST: Mutex<Option<Instant>> = Mutex::new(None);

// idol - yoasobi
/// Finds them on a thread of its own, and gives them to `show`. `only` is for
/// an anime with just one episode.
pub fn look_up(id: u32, episode: Option<u32>, only: bool, show: impl FnOnce(Vec<Shown>) + Send + 'static) {
    thread::spawn(move || {
        if let Some(anime) = get(id) {
            show(episode::themes(&anime, episode, only));
        }
    });
}

pub struct Opening {
    pub id: u32,
    pub slug: String,
    pub song: String,
    pub artist: String,
    /// The address of the song, if it's there.
    pub audio: String,
}

/// The openings of an anime, and why they could be old or missing.
pub fn openings(id: u32) -> (Vec<Opening>, Option<String>) {
    let (anime, problem) = find(id);
    let themes = anime.map(|a| a.themes).unwrap_or_default().into_iter();
    let openings = themes.filter(|t| t.kind == "OP" && !t.other_version).map(|t| Opening {
        id: t.id,
        slug: t.slug,
        song: t.song,
        artist: t.artist,
        audio: t
            .entries
            .into_iter()
            .map(|e| e.audio)
            .find(|a| !a.is_empty())
            .unwrap_or_default(),
    });
    (openings.collect(), problem)
}

/// Whether a song can be downloaded from there.
pub fn is_audio(url: &str) -> bool {
    url.starts_with("https://a.animethemes.moe/") || is_for_tests(url)
}

fn get(id: u32) -> Option<saved::Anime> {
    find(id).0
}

fn find(id: u32) -> (Option<saved::Anime>, Option<String>) {
    // Only one at a time, so the next episode finds what this one asked for.
    let mut rest = REST.lock().unwrap_or_else(PoisonError::into_inner);
    let old = saved::get(id);
    if old.as_ref().is_some_and(saved::Anime::is_fresh) {
        return (old, None);
    }
    if rest.is_some_and(|until| Instant::now() < until) {
        return (old, Some("AnimeThemes can't be asked for a while".into()));
    }
    match site::ask(id) {
        Ok(anime) => {
            saved::add(&anime);
            (Some(anime), None)
        }
        Err(e) => {
            log::write(&format!("animethemes: {e}"));
            let problem = Some(format!("AnimeThemes: {e}"));
            let time = match e {
                Error::TooMany(time) => time.min(Duration::from_secs(60 * 60)),
                Error::Other(_) => Duration::from_secs(5 * 60),
            };
            *rest = Instant::now().checked_add(time);
            (old, problem)
        }
    }
}

/// Opens the page of the theme, or of the anime if that one is gone.
pub fn open(theme: Shown) {
    stats::feature(if theme.about.kind == "ED" {
        "animethemes.ed"
    } else {
        "animethemes.op"
    });
    thread::spawn(move || {
        let gone = theme.page != theme.anime_page && matches!(http::status(&theme.page), Ok(404 | 410));
        if gone {
            log::write(&format!("animethemes: {} is gone", theme.page));
        }
        browser::open(if gone { &theme.anime_page } else { &theme.page });
    });
}
