//! What is recorded. Don't rename anything here or old statistics break. New
//! fields are fine. Bump `VERSION` when an old one changes its meaning.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 1;

pub const APP_START: &str = "app.start";
pub const APP_STOP: &str = "app.stop";
/// The last time, Koushin didn't close the normal way.
pub const APP_CRASHED: &str = "app.unclean";
pub const SLEEP: &str = "app.sleep";
pub const MPV_OPENED: &str = "mpv.connect";
pub const MPV_CLOSED: &str = "mpv.disconnect";
pub const WATCHED: &str = "watch";
pub const MATCH: &str = "anilist.match";
pub const SAVED: &str = "anilist.sync";
/// "Select correct anime…"
pub const PICKED: &str = "anilist.fix";
pub const SIGNED_IN: &str = "anilist.login";
pub const SIGNED_OUT: &str = "anilist.logout";
/// Rate limited.
pub const TOO_MANY: &str = "anilist.limit";
pub const FILLER_WARNING: &str = "filler.warning";
pub const PARTY_START: &str = "party.start";
pub const PARTY_END: &str = "party.end";
pub const PARTY_FAILED: &str = "party.fail";
pub const CHAPTER: &str = "manga.chapter";
pub const READ: &str = "manga.session";
pub const SETTING: &str = "setting";
pub const FEATURE: &str = "feature";
pub const UPDATE_CHECK: &str = "update.check";
pub const UPDATED: &str = "update.install";

fn empty<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

type Text = Cow<'static, str>;

/// Times are in milliseconds since 1970, and lengths in seconds.
#[derive(Clone, Default, Serialize)]
pub struct Event {
    #[serde(rename = "v")]
    pub version: u32,
    /// Always higher than the one before.
    #[serde(rename = "s")]
    pub number: u64,
    #[serde(rename = "t")]
    pub time: i64,
    /// How many minutes the time was ahead of UTC.
    #[serde(rename = "z", skip_serializing_if = "empty")]
    pub zone: i32,
    #[serde(rename = "k")]
    pub kind: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<App>,
    /// A `Watch`
    #[serde(rename = "w", skip_serializing_if = "Value::is_null")]
    pub watch: Value,
    #[serde(rename = "al", skip_serializing_if = "Option::is_none")]
    pub anilist: Option<AniList>,
    #[serde(rename = "p", skip_serializing_if = "Option::is_none")]
    pub party: Option<Party>,
    /// A `Manga`
    #[serde(rename = "m", skip_serializing_if = "Value::is_null")]
    pub manga: Value,
    #[serde(rename = "set", skip_serializing_if = "Option::is_none")]
    pub setting: Option<Setting>,
    #[serde(rename = "up", skip_serializing_if = "Option::is_none")]
    pub update: Option<Update>,
    #[serde(rename = "f", skip_serializing_if = "empty")]
    pub feature: Text,
}

#[derive(Clone, Default, Serialize)]
pub struct App {
    #[serde(rename = "ver", skip_serializing_if = "empty")]
    pub version: Text,
    /// Another one for every run.
    #[serde(rename = "id", skip_serializing_if = "empty")]
    pub run: String,
    #[serde(rename = "auto", skip_serializing_if = "empty")]
    pub autostart: bool,
    #[serde(rename = "first", skip_serializing_if = "empty")]
    pub first_run: bool,
    #[serde(skip_serializing_if = "empty")]
    pub start: i64,
    /// How long it ran, the computer slept, or mpv was open.
    #[serde(rename = "sec", skip_serializing_if = "empty")]
    pub seconds: f64,
    /// The part of it with mpv open.
    #[serde(rename = "mpv", skip_serializing_if = "empty")]
    pub with_mpv: f64,
    #[serde(rename = "why", skip_serializing_if = "empty")]
    pub reason: Text,
    /// The seconds of every date here ("2026-12-27").
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub days: BTreeMap<String, f64>,
}

/// One file, from when it started until something else came.
#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Watch {
    pub id: String,
    pub start: i64,
    pub end: i64,

    #[serde(flatten)]
    pub about: About,
    #[serde(flatten)]
    pub tracks: Tracks,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<Theme>,

    /// "host" or "viewer"
    #[serde(skip_serializing_if = "empty")]
    pub party: Text,
    /// The others who share their AniList account.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<Companion>,
    #[serde(rename = "rpc", skip_serializing_if = "empty")]
    pub on_discord: bool,
    #[serde(rename = "sync", skip_serializing_if = "empty")]
    pub saved: bool,
    /// Only if that's known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filler: Option<bool>,
    #[serde(rename = "why", skip_serializing_if = "empty")]
    pub reason: Text,

    /// Time that went by while it played.
    pub play: f64,
    /// How much of the file played. At double speed it's twice as much.
    pub content: f64,
    #[serde(skip_serializing_if = "empty")]
    pub paused: f64,
    #[serde(skip_serializing_if = "empty")]
    pub pauses: u32,
    #[serde(rename = "skf", skip_serializing_if = "empty")]
    pub seeks_forward: u32,
    #[serde(rename = "skb", skip_serializing_if = "empty")]
    pub seeks_back: u32,
    #[serde(rename = "skfs", skip_serializing_if = "empty")]
    pub skipped: f64,
    #[serde(rename = "skbs", skip_serializing_if = "empty")]
    pub again: f64,
    #[serde(skip_serializing_if = "empty")]
    pub restarts: u32,
    #[serde(rename = "spmin", skip_serializing_if = "empty")]
    pub slowest: f64,
    #[serde(rename = "spmax", skip_serializing_if = "empty")]
    pub fastest: f64,
    #[serde(rename = "dur", skip_serializing_if = "empty")]
    pub duration: f64,
    #[serde(rename = "p0")]
    pub first_position: f64,
    #[serde(rename = "p1")]
    pub last_position: f64,
    /// The furthest one that was played, not only jumped to.
    #[serde(rename = "pmax")]
    pub furthest: f64,
    /// How much of the file played, from 0 to 1.
    #[serde(rename = "cov", skip_serializing_if = "empty")]
    pub coverage: f64,
    #[serde(rename = "done", skip_serializing_if = "empty")]
    pub completed: bool,
    #[serde(rename = "end95", skip_serializing_if = "empty")]
    pub reached_end: bool,
    /// When each hour began (UTC, seconds since 1970), and the seconds of it
    /// that something played.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hours: Vec<(i64, i64)>,
    /// The parts that played, from and to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub played: Vec<(f64, f64)>,
    /// From, to, and how long after the start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seeks: Vec<(f64, f64, f64)>,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct About {
    #[serde(rename = "ani", skip_serializing_if = "empty")]
    pub id: u32,
    #[serde(skip_serializing_if = "empty")]
    pub title: String,
    /// The one from the file's name.
    #[serde(rename = "ptitle", skip_serializing_if = "empty")]
    pub file_title: String,
    #[serde(rename = "ep", skip_serializing_if = "empty")]
    pub episode: String,
    #[serde(rename = "eptitle", skip_serializing_if = "empty")]
    pub episode_title: String,
    #[serde(skip_serializing_if = "empty")]
    pub total: u32,
    #[serde(skip_serializing_if = "empty")]
    pub season: u32,
    #[serde(skip_serializing_if = "empty")]
    pub year: u32,
    #[serde(skip_serializing_if = "empty")]
    pub group: String,
    #[serde(rename = "res", skip_serializing_if = "empty")]
    pub resolution: String,
    /// Never the folder.
    #[serde(skip_serializing_if = "empty")]
    pub file: String,
    /// "local", "stream" or "party"
    #[serde(rename = "src", skip_serializing_if = "empty")]
    pub source: Text,
    /// How the anime was found: "auto", "manual", "failed" or "host".
    #[serde(rename = "how", skip_serializing_if = "empty")]
    pub found: Text,
    /// The user's list says so.
    #[serde(rename = "rw", skip_serializing_if = "empty")]
    pub rewatching: bool,
}

/// What mpv says about the file.
#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Tracks {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<Chapter>,
    /// "jpn", or whatever the file says.
    #[serde(rename = "alang", skip_serializing_if = "empty")]
    pub audio: String,
    #[serde(rename = "slang", skip_serializing_if = "empty")]
    pub subtitles: String,
    #[serde(rename = "subs", skip_serializing_if = "empty")]
    pub has_subtitles: bool,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Chapter {
    #[serde(rename = "t")]
    pub start: f64,
    #[serde(skip_serializing_if = "empty")]
    pub title: String,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub id: u32,
    /// "OP" or "ED"
    #[serde(rename = "type")]
    pub kind: String,
    /// "OP1"
    #[serde(skip_serializing_if = "empty")]
    pub slug: String,
    #[serde(skip_serializing_if = "empty")]
    pub song: String,
    #[serde(skip_serializing_if = "empty")]
    pub artist: String,
    /// The episode has it for sure.
    #[serde(skip_serializing_if = "empty")]
    pub exact: bool,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Companion {
    pub id: i64,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub host: bool,
    /// How long they were there too.
    #[serde(rename = "sec")]
    pub seconds: f64,
}

#[derive(Clone, Default, Serialize)]
pub struct AniList {
    #[serde(rename = "uid", skip_serializing_if = "empty")]
    pub user: i64,
    #[serde(rename = "ani", skip_serializing_if = "empty")]
    pub id: u32,
    /// The wrong one, before the user picked another.
    #[serde(rename = "from", skip_serializing_if = "empty")]
    pub before: u32,
    #[serde(skip_serializing_if = "empty")]
    pub title: String,
    #[serde(rename = "ep", skip_serializing_if = "empty")]
    pub episode: u32,
    #[serde(skip_serializing_if = "empty")]
    pub total: u32,
    #[serde(rename = "how", skip_serializing_if = "empty")]
    pub method: Text,
    #[serde(rename = "st0", skip_serializing_if = "empty")]
    pub status_before: String,
    #[serde(rename = "pr0", skip_serializing_if = "empty")]
    pub progress_before: u32,
    #[serde(rename = "st1", skip_serializing_if = "empty")]
    pub status_after: Text,
    #[serde(skip_serializing_if = "empty")]
    pub ok: bool,
    #[serde(rename = "err", skip_serializing_if = "empty")]
    pub problem: String,
    #[serde(rename = "wait", skip_serializing_if = "empty")]
    pub waited: f64,
}

#[derive(Clone, Default, Serialize)]
pub struct Party {
    /// "host" or "viewer"
    pub role: Text,
    #[serde(skip_serializing_if = "empty")]
    pub code: String,
    #[serde(skip_serializing_if = "empty")]
    pub start: i64,
    #[serde(rename = "sec", skip_serializing_if = "empty")]
    pub seconds: f64,
    #[serde(rename = "peak", skip_serializing_if = "empty")]
    pub most_viewers: u32,
    #[serde(rename = "reconn", skip_serializing_if = "empty")]
    pub reconnects: u32,
    #[serde(rename = "why", skip_serializing_if = "empty")]
    pub reason: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Companion>,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize)]
pub struct Manga {
    /// Suwayomi's number.
    #[serde(skip_serializing_if = "empty")]
    pub id: i64,
    #[serde(rename = "ani", skip_serializing_if = "empty")]
    pub anilist: u32,
    #[serde(skip_serializing_if = "empty")]
    pub title: String,
    #[serde(rename = "ch", skip_serializing_if = "empty")]
    pub chapter: f64,
    #[serde(rename = "chs", skip_serializing_if = "empty")]
    pub chapters: u32,
    #[serde(skip_serializing_if = "empty")]
    pub start: i64,
    /// From the first to the last page that was turned.
    #[serde(rename = "sec", skip_serializing_if = "empty")]
    pub seconds: f64,
    #[serde(skip_serializing_if = "empty")]
    pub status: String,
}

#[derive(Clone, Serialize)]
pub struct Setting {
    pub key: Text,
    pub on: bool,
}

#[derive(Clone, Default, Serialize)]
pub struct Update {
    #[serde(skip_serializing_if = "empty")]
    pub manual: bool,
    /// "current", "available", "failed", "declined" or "installed"
    pub result: Text,
    #[serde(skip_serializing_if = "empty")]
    pub from: Text,
    #[serde(skip_serializing_if = "empty")]
    pub to: String,
}
