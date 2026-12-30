//! The parts of the recorded events that Wrapped needs. The names in the
//! files are explained in stats/event.rs.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::date::Day;
pub use crate::stats::Theme;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Event {
    #[serde(rename = "t")]
    pub time: i64,
    #[serde(rename = "z")]
    pub zone: i32,
    #[serde(rename = "k")]
    pub kind: String,
    pub app: Option<App>,
    #[serde(rename = "w")]
    pub watch: Option<Watch>,
    #[serde(rename = "al")]
    pub anilist: Option<AniList>,
    #[serde(rename = "p")]
    pub party: Option<Party>,
    #[serde(rename = "up")]
    pub update: Option<Update>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct App {
    pub days: BTreeMap<Day, f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AniList {
    pub ok: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Party {
    /// "host" or "viewer"
    pub role: String,
    #[serde(rename = "peak")]
    pub most_viewers: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Update {
    pub result: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Watch {
    pub start: i64,
    pub end: i64,
    #[serde(rename = "ani")]
    pub id: u32,
    pub title: String,
    #[serde(rename = "ptitle")]
    pub parsed_title: String,
    #[serde(rename = "ep")]
    pub episode: String,
    #[serde(rename = "res")]
    pub resolution: String,
    pub party: String,
    pub with: Vec<Companion>,
    pub filler: Option<bool>,
    pub play: f64,
    pub content: f64,
    pub paused: f64,
    pub pauses: i64,
    #[serde(rename = "skf")]
    pub seeks_forward: i64,
    #[serde(rename = "skb")]
    pub seeks_back: i64,
    #[serde(rename = "skfs")]
    pub skipped: f64,
    #[serde(rename = "skbs")]
    pub rewound: f64,
    #[serde(rename = "dur")]
    pub duration: f64,
    #[serde(rename = "done")]
    pub finished: bool,
    /// How many seconds it played in every hour (in seconds since 1970).
    pub hours: Vec<(i64, i64)>,
    /// The parts of the file that played.
    pub played: Vec<(f64, f64)>,
    /// From where to where, and when.
    pub seeks: Vec<(f64, f64, f64)>,
    pub chapters: Vec<Chapter>,
    pub themes: Vec<Theme>,
    #[serde(rename = "alang")]
    pub audio: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Companion {
    pub id: i64,
    pub name: String,
    #[serde(rename = "sec")]
    pub together: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Chapter {
    #[serde(rename = "t")]
    pub start: f64,
    pub title: String,
}
