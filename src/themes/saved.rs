//! What AnimeThemes said, kept in `animethemes.json`. It's only read when an
//! episode starts, so it doesn't take up memory.

use std::fs;

use serde::{Deserialize, Serialize};

use crate::discord::unix_time;
use crate::{date, files, log};

const NAME: &str = "animethemes.json";
/// Files with another number are from older versions, and are made again.
const VERSION: u32 = 3;
const MOST: usize = 400;

/// Don't rename these, old files use the same names.
#[derive(Serialize, Deserialize)]
struct Saved {
    v: u32,
    /// The newest one first.
    anime: Vec<Anime>,
}

#[derive(Serialize, Deserialize)]
pub struct Anime {
    ani: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<Theme>,
    #[serde(default, skip_serializing_if = "no")]
    pub missing: bool,
    fetched: String,
}

#[derive(Serialize, Deserialize)]
pub struct Theme {
    pub id: u32,
    /// "OP" or "ED"
    #[serde(rename = "type")]
    pub kind: String,
    /// "OP1"
    pub slug: String,
    /// Dubs and others.
    #[serde(rename = "group", default, skip_serializing_if = "no")]
    pub other_version: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub song: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Entry>,
}

/// A theme can change a bit during a season.
#[derive(Serialize, Deserialize)]
pub struct Entry {
    #[serde(rename = "v", default, skip_serializing_if = "zero")]
    pub version: u32,
    /// "1-7, 9-11"
    #[serde(rename = "eps", default, skip_serializing_if = "String::is_empty")]
    pub episodes: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio: String,
}

fn no(value: &bool) -> bool {
    !value
}

fn zero(value: &u32) -> bool {
    *value == 0
}

impl Anime {
    /// Without anything, asked for just now.
    pub fn new(id: u32) -> Anime {
        Anime {
            ani: id,
            url: String::new(),
            themes: Vec::new(),
            missing: true,
            fetched: date::write(unix_time() as i64),
        }
    }

    /// Shows that are on TV get new themes, and new shows get added.
    pub fn is_fresh(&self) -> bool {
        const DAY: i64 = 24 * 60 * 60;
        let most = if self.missing { 3 * DAY } else { 7 * DAY };
        let age = date::read(&self.fetched).map(|at| unix_time() as i64 - at);
        age.is_some_and(|age| (0..most).contains(&age))
    }
}

fn load() -> Vec<Anime> {
    let text = fs::read(files::path(NAME)).unwrap_or_default();
    let saved = serde_json::from_slice(&text).ok().filter(|s: &Saved| s.v == VERSION);
    saved.map(|s| s.anime).unwrap_or_default()
}

pub fn get(id: u32) -> Option<Anime> {
    load().into_iter().find(|a| a.ani == id)
}

pub fn add(anime: &Anime) {
    let mut all = load();
    all.retain(|a| a.ani != anime.ani);
    all.truncate(MOST - 1);
    #[derive(Serialize)]
    struct Saving<'a> {
        v: u32,
        anime: Vec<&'a Anime>,
    }
    let saving = Saving {
        v: VERSION,
        anime: [anime].into_iter().chain(&all).collect(),
    };
    let text = serde_json::to_vec(&saving).map_err(Into::into);
    if let Err(e) = text.and_then(|text| files::write(NAME, &text)) {
        log::write(&format!("animethemes: couldn't be saved: {e}"));
    }
}
