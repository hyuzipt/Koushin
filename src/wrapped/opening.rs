//! The song for "guess the opening". It's downloaded from AnimeThemes while
//! Wrapped is made, so the page never waits for it.
//!
//! If that doesn't work, Wrapped waits for it for a day. After that the page
//! shows the title of the song instead.

use std::fs;

use serde::{Deserialize, Serialize};

use super::build::{gives_away, opening_shows, Inputs, OpeningShow};
use super::file::{is_song, Place};
use crate::themes::{self, Opening};
use crate::windows::http;
use crate::{date, files, log};

/// How many shows are looked up. AnimeThemes has a song for almost all.
const LOOK_UPS: usize = 8;
/// Openings have about 3 MB.
const BIGGEST: usize = 16 << 20;
/// How long Wrapped waits for the song, in seconds.
pub const PATIENCE: i64 = 24 * 60 * 60;

/// The opening in the game.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(not(feature = "release"), derive(Deserialize), serde(default))]
pub struct Chosen {
    /// On AniList
    pub show: u32,
    pub slug: String,
    pub song: String,
    pub artist: String,
    /// The address of the song, if there is one.
    pub audio: String,
}

/// Why it's not there yet.
#[derive(Debug, PartialEq)]
pub struct Missing {
    /// It's known which song it is, so only that one has to be asked for.
    pub known: bool,
    pub why: String,
}

/// What Koushin has to know when it starts again. The names are the same in
/// every version.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Since when it's waiting.
    since: String,
    /// The song that's here.
    #[serde(rename = "url", skip_serializing_if = "String::is_empty")]
    here: String,
    /// The one that couldn't be downloaded yet.
    #[serde(skip_serializing_if = "String::is_empty")]
    want: String,
}

impl State {
    fn load(place: &Place) -> State {
        let text = fs::read(place.opening()).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    fn save(&self, place: &Place) -> Result<(), String> {
        let text = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let saved = fs::create_dir_all(place.folder).and_then(|()| files::replace(&place.opening(), &text));
        saved.map_err(|e| e.to_string())
    }

    /// Whether it's still worth waiting.
    fn waiting(&self, now: i64, patience: i64) -> bool {
        date::read(&self.since).is_some_and(|since| (0..patience).contains(&(now - since)))
    }

    /// A song that will never be there isn't an error.
    fn download(&mut self, place: &Place, url: &str) -> Result<(), String> {
        self.want = url.into();
        let song = http::download(url, themes::is_audio, BIGGEST).map_err(|e| e.to_string())?;
        if let Some(song) = song.filter(|s| is_song(s)) {
            let saved = fs::create_dir_all(place.folder).and_then(|()| files::replace(&place.song(), &song));
            saved.map_err(|e| e.to_string())?;
            self.here = url.into();
        }
        self.want.clear();
        Ok(())
    }
}

/// Asks again for a song that couldn't be downloaded before. As long as it's
/// not there, nothing else has to be asked.
pub fn again(place: &Place, now: i64, patience: i64) -> Result<(), Missing> {
    let mut state = State::load(place);
    if state.want.is_empty() || !state.waiting(now, patience) {
        return Ok(());
    }
    let url = state.want.clone();
    let done = state.download(place, &url).and_then(|()| state.save(place));
    done.map_err(|why| Missing { known: true, why })
}

/// Picks an opening and gets its song. It only fails while it's worth waiting.
pub fn prepare(place: &Place, from: &mut Inputs, patience: i64) -> Result<(), Missing> {
    let now = from.now / 1000;
    let mut state = State::load(place);
    if date::read(&state.since).is_none_or(|since| since > now) {
        state.since = date::write(now);
    }
    let (chosen, problem) = pick(from, themes::openings);
    let mut problem = problem;
    if let Some(chosen) = chosen.as_ref().filter(|c| problem.is_none() && !c.audio.is_empty()) {
        if state.here == chosen.audio && place.load_song().is_some() {
            state.want.clear();
        } else {
            problem = state.download(place, &chosen.audio).err();
        }
    }
    from.opening = chosen;
    let saved = state.save(place).err();
    let Some(why) = problem.or(saved) else { return Ok(()) };
    if !state.waiting(now, patience) {
        log::write(&format!("wrapped: opening without its audio: {why}"));
        return Ok(());
    }
    let known = !state.want.is_empty();
    Err(Missing { known, why })
}

/// The first opening with a song, or else one without. There's none if there
/// are too few shows for the game.
fn pick(from: &Inputs, look_up: impl Fn(u32) -> (Vec<Opening>, Option<String>)) -> (Option<Chosen>, Option<String>) {
    let shows = opening_shows(from);
    if shows.len() < 4 {
        return (None, None);
    }
    let (mut silent, mut problem) = (None, None);
    for show in shows.iter().take(LOOK_UPS) {
        let (openings, why) = look_up(show.id);
        problem = why.or(problem);
        let Some(chosen) = opening_of(show, openings) else { continue };
        if !chosen.audio.is_empty() {
            return (Some(chosen), None);
        }
        silent.get_or_insert(chosen);
    }
    (silent, problem)
}

/// An opening that doesn't say which show it's from. If Koushin heard one, it
/// has to be that one.
fn opening_of(show: &OpeningShow, openings: Vec<Opening>) -> Option<Chosen> {
    let fits = |song: &str, artist: &str| !song.is_empty() && !gives_away(&show.titles, song, artist);
    let heard = show.heard.map(|o| &o.theme);
    let mut silent = heard.filter(|t| fits(&t.song, &t.artist)).map(|t| Chosen {
        show: show.id,
        slug: t.slug.clone(),
        song: t.song.clone(),
        artist: t.artist.clone(),
        audio: String::new(),
    });
    for o in openings {
        if !fits(&o.song, &o.artist) || heard.is_some_and(|t| t.id != o.id) {
            continue;
        }
        let chosen = Chosen {
            show: show.id,
            slug: o.slug,
            song: o.song,
            artist: o.artist,
            audio: o.audio,
        };
        if !chosen.audio.is_empty() {
            return Some(chosen);
        }
        silent.get_or_insert(chosen);
    }
    silent
}
