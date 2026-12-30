//! Everything the pages show. They read it as JSON, so the names have to stay
//! the same: a finished Wrapped is opened by newer versions too. What there
//! isn't enough data for is missing, and its page is left out.

use std::collections::BTreeMap;

use serde::Serialize;

pub const SCHEMA: u32 = 1;

pub const ANILIST: &str = "anilist";
pub const KOUSHIN: &str = "koushin";
pub const BOTH: &str = "animethemes+koushin";

fn empty<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

// so many structsssssssss i'm going insane
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Doc {
    pub schema: u32,
    pub year: i64,
    /// "2026-12-27T10:00:00+01:00"
    pub generated_at: String,
    pub window: Window,
    pub sources: Sources,
    #[serde(skip_serializing_if = "empty")]
    pub user: Option<User>,
    /// "POINT_100", "POINT_10_DECIMAL", "POINT_10", "POINT_5" or "POINT_3"
    #[serde(skip_serializing_if = "empty")]
    pub score_format: String,
    /// All shows ("a" and the AniList id, or "t" and the title) and manga ("m").
    pub media: BTreeMap<String, Media>,
    #[serde(skip_serializing_if = "empty")]
    pub numbers: Option<Numbers>,
    /// Next to other AniList users.
    #[serde(skip_serializing_if = "empty")]
    pub rank: Option<Rank>,
    /// The most watched ones.
    #[serde(skip_serializing_if = "empty")]
    pub top: Option<Top>,
    /// The best scored ones.
    #[serde(skip_serializing_if = "empty")]
    pub rated: Option<Rated>,
    #[serde(skip_serializing_if = "empty")]
    pub months: Option<Months>,
    /// The most watched ones.
    #[serde(skip_serializing_if = "empty")]
    pub genres: Option<Genres>,
    /// The best scored one.
    #[serde(skip_serializing_if = "empty")]
    pub fav_genre: Option<FavGenre>,
    #[serde(skip_serializing_if = "empty")]
    pub people: Option<People>,
    #[serde(skip_serializing_if = "empty")]
    pub seasons: Option<Seasons>,
    #[serde(skip_serializing_if = "empty")]
    pub taste: Option<Taste>,
    #[serde(skip_serializing_if = "empty")]
    pub finished: Option<Finished>,
    #[serde(skip_serializing_if = "empty")]
    pub manga: Option<Manga>,
    /// Every day of the year.
    #[serde(skip_serializing_if = "empty")]
    pub calendar: Option<Calendar>,
    /// Finished in the fewest days.
    #[serde(skip_serializing_if = "empty")]
    pub fast: Option<Fast>,
    /// The least and the most popular show.
    #[serde(skip_serializing_if = "empty")]
    pub gems: Option<Gems>,
    /// Finished, while many others dropped them.
    #[serde(skip_serializing_if = "empty")]
    pub stayed: Option<Stayed>,
    /// When the shows are from.
    #[serde(skip_serializing_if = "empty")]
    pub decades: Option<Decades>,
    /// The director and the composer.
    #[serde(skip_serializing_if = "empty")]
    pub crew: Option<Crew>,
    /// AniList's tags, without spoilers.
    #[serde(skip_serializing_if = "empty")]
    pub tags: Option<Tags>,
    /// What was planned, and what was started of it.
    #[serde(skip_serializing_if = "empty")]
    pub backlog: Option<Backlog>,
    /// How soon after they aired episodes were watched.
    #[serde(skip_serializing_if = "empty")]
    pub simulcast: Option<Simulcast>,
    #[serde(skip_serializing_if = "empty")]
    pub movies: Option<Movies>,
    /// All shows, the most watched one first.
    #[serde(skip_serializing_if = "empty")]
    pub covers: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub koushin: Option<Koushin>,
    #[serde(skip_serializing_if = "empty")]
    pub personality: Option<Personality>,
    pub games: Games,
}

/// From the first day until the day before the last one.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Window {
    pub from: String,
    pub cutoff: String,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Sources {
    pub koushin: FromKoushin,
    pub anilist: FromAniList,
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FromKoushin {
    pub available: bool,
    /// The day it started to count, if that was this year.
    #[serde(skip_serializing_if = "empty")]
    pub tracking_since: String,
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FromAniList {
    pub signed_in: bool,
    /// The user turned off the activity of their list, so there are no dates.
    #[serde(skip_serializing_if = "empty")]
    pub activity_disabled: bool,
}

/// One number, and how sure it is.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Number {
    pub value: f64,
    pub source: &'static str,
    #[serde(skip_serializing_if = "empty")]
    pub estimate: bool,
    /// Some couldn't be counted, so it's really higher.
    #[serde(skip_serializing_if = "empty")]
    pub at_least: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub name: String,
    /// Image key.
    #[serde(skip_serializing_if = "empty")]
    pub avatar: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub title: String,
    /// Image key; missing = draw a typographic cover.
    #[serde(skip_serializing_if = "empty")]
    pub cover: String,
    /// AniList's cover colour.
    #[serde(skip_serializing_if = "empty")]
    pub color: String,
    #[serde(skip_serializing_if = "empty")]
    pub format: String,
    #[serde(skip_serializing_if = "empty")]
    pub episodes: i64,
    #[serde(skip_serializing_if = "empty")]
    pub season: String,
    #[serde(skip_serializing_if = "empty")]
    pub season_year: i64,
    /// Never on share cards.
    #[serde(skip_serializing_if = "empty")]
    pub adult: bool,
    /// A private list entry: never on share cards.
    #[serde(skip_serializing_if = "empty")]
    pub private: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Numbers {
    /// Shows watched in the year.
    #[serde(skip_serializing_if = "empty")]
    pub anime: Option<Number>,
    /// Episodes watched in the year.
    #[serde(skip_serializing_if = "empty")]
    pub episodes: Option<Number>,
    /// Hours (estimate: episodes x episode length).
    #[serde(skip_serializing_if = "empty")]
    pub hours: Option<Number>,
    #[serde(skip_serializing_if = "empty")]
    pub manga: Option<Number>,
    #[serde(skip_serializing_if = "empty")]
    pub chapters: Option<Number>,
}

/// How the year compares with other AniList users (see build/rank.rs): 5 means
/// more than about 95% of them. 0 is not in the top half, or not known.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rank {
    pub source: &'static str,
    pub estimate: bool,
    #[serde(skip_serializing_if = "empty")]
    pub hours: i64,
    #[serde(skip_serializing_if = "empty")]
    pub shows: i64,
    #[serde(skip_serializing_if = "empty")]
    pub chapters: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Top {
    pub source: &'static str,
    /// Hours are estimates.
    #[serde(skip_serializing_if = "empty")]
    pub estimate: bool,
    /// Most watched first, 3-5.
    pub items: Vec<TopItem>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopItem {
    pub media: String,
    pub episodes: i64,
    pub hours: f64,
    /// The user's score, 0-100.
    #[serde(skip_serializing_if = "empty")]
    pub score: i64,
    #[serde(skip_serializing_if = "empty")]
    pub rewatch: bool,
}

/// The best by the user's own scores. `tied` has the same score as the one
/// before it.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rated {
    pub source: &'static str,
    /// Titles scored this year.
    pub scored: i64,
    /// Best first, up to 5.
    pub items: Vec<RatedItem>,
    /// More titles with the last item's score.
    #[serde(skip_serializing_if = "empty")]
    pub more_at_last: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatedItem {
    pub media: String,
    /// 0-100.
    pub score: i64,
    /// The score as the user gave it (8.5, 4★, ...).
    pub shown: String,
    #[serde(skip_serializing_if = "empty")]
    pub average: i64,
    #[serde(skip_serializing_if = "empty")]
    pub hours: f64,
    /// Chapters for manga.
    #[serde(skip_serializing_if = "empty")]
    pub episodes: i64,
    #[serde(skip_serializing_if = "empty")]
    pub tied: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FavGenre {
    pub source: &'static str,
    pub name: String,
    /// Your average score for it, 0-100.
    pub score: f64,
    /// Scored shows of that genre.
    pub count: i64,
    /// Up to 3, best scored first.
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Months {
    pub source: &'static str,
    /// "episodes"
    pub unit: String,
    /// January first.
    pub values: [i64; 12],
    /// Index of the biggest month.
    pub best: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Genres {
    pub source: &'static str,
    /// Top genres, biggest share first.
    pub items: Vec<Genre>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    pub name: String,
    /// Share of the year's hours (shows have several genres).
    pub share: f64,
    /// Share of all-time hours, if AniList has it.
    #[serde(skip_serializing_if = "empty")]
    pub all_time: f64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct People {
    pub source: &'static str,
    #[serde(skip_serializing_if = "empty")]
    pub studio: Option<Studio>,
    #[serde(skip_serializing_if = "empty")]
    pub voice_actor: Option<VoiceActor>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Studio {
    pub name: String,
    /// Shows.
    pub count: i64,
    /// Up to 3.
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceActor {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub image: String,
    pub shows: i64,
    /// Up to 3.
    pub characters: Vec<Character>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub image: String,
    pub media: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seasons {
    pub source: &'static str,
    /// Shows that aired in the year.
    pub seasonal: i64,
    /// Shows from earlier years.
    pub older: i64,
    #[serde(skip_serializing_if = "empty")]
    pub season: String,
    /// Shows from that season.
    #[serde(skip_serializing_if = "empty")]
    pub count: i64,
    /// Up to 3 from that season.
    #[serde(skip_serializing_if = "empty")]
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Taste {
    pub source: &'static str,
    pub scored: i64,
    /// Your score - AniList average, on average (0-100 scale).
    pub mean_delta: f64,
    #[serde(skip_serializing_if = "empty")]
    pub hot_takes: Vec<HotTake>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotTake {
    pub media: String,
    pub score: i64,
    pub shown: String,
    pub average: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub source: &'static str,
    pub completed: Number,
    pub dropped: Number,
    /// Dropped within 3 episodes.
    pub quick_drops: i64,
    #[serde(skip_serializing_if = "empty")]
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manga {
    pub source: &'static str,
    pub chapters: i64,
    pub titles: i64,
    /// Most chapters first, up to 5.
    pub top: Vec<MangaItem>,
    pub started: i64,
    pub completed: i64,
    /// Chapters per month, January first.
    #[serde(skip_serializing_if = "empty")]
    pub months: Vec<i64>,
    #[serde(skip_serializing_if = "empty")]
    pub best_month: i64,
    /// Most read, by chapters.
    #[serde(skip_serializing_if = "empty")]
    pub genre: String,
    #[serde(skip_serializing_if = "empty")]
    pub genre_share: f64,
    #[serde(skip_serializing_if = "empty")]
    pub rated: Option<Rated>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaItem {
    pub media: String,
    pub chapters: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Koushin {
    pub source: &'static str,
    /// Local date Koushin started counting (this year).
    pub since: String,
    pub hours: f64,
    pub episodes: i64,
    pub shows: i64,
    /// Days with anime.
    pub days: i64,
    pub late_share: f64,
    pub peak_hour: i64,
    /// Share of playing time per local hour.
    pub clock: [f64; 24],
    #[serde(skip_serializing_if = "empty")]
    pub longest_sitting: Option<Sitting>,
    #[serde(skip_serializing_if = "empty")]
    pub top: Vec<TopItem>,
    #[serde(skip_serializing_if = "empty")]
    pub theme: Option<Theme>,
    /// The day the first details are from (seeks, openings, audio).
    #[serde(skip_serializing_if = "empty")]
    pub detail_since: String,
    #[serde(skip_serializing_if = "empty")]
    pub when: Option<When>,
    #[serde(skip_serializing_if = "empty")]
    pub binges: Option<Binges>,
    #[serde(skip_serializing_if = "empty")]
    pub speed: Option<Speed>,
    #[serde(skip_serializing_if = "empty")]
    pub skips: Option<Skips>,
    /// The scene gone back to most.
    #[serde(skip_serializing_if = "empty")]
    pub rewound: Option<Moment>,
    #[serde(skip_serializing_if = "empty")]
    pub openings: Option<Openings>,
    #[serde(skip_serializing_if = "empty")]
    pub party: Option<Party>,
    /// Audio and video quality.
    #[serde(skip_serializing_if = "empty")]
    pub setup: Option<Setup>,
    /// The episode finished most often.
    #[serde(skip_serializing_if = "empty")]
    pub rewatched: Option<Moment>,
    #[serde(skip_serializing_if = "empty")]
    pub filler: Option<Filler>,
    #[serde(skip_serializing_if = "empty")]
    pub app: Option<App>,
}

/// An episode that something happened in.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub media: String,
    #[serde(skip_serializing_if = "empty")]
    pub episode: String,
    /// Local date.
    #[serde(skip_serializing_if = "empty")]
    pub date: String,
    /// Local time, "03:12"
    #[serde(skip_serializing_if = "empty")]
    pub time: String,
    /// Seconds into the episode.
    #[serde(skip_serializing_if = "empty")]
    pub position: i64,
    #[serde(skip_serializing_if = "empty")]
    pub count: i64,
    #[serde(skip_serializing_if = "empty")]
    pub speed: f64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct When {
    /// Sunday = 0.
    pub weekday: i64,
    pub weekday_share: f64,
    #[serde(skip_serializing_if = "empty")]
    pub latest: Option<Moment>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binges {
    /// Sittings with 3+ finished episodes.
    pub marathons: i64,
    /// Most episodes finished in one sitting.
    pub most: i64,
    /// The day with the most finished episodes.
    #[serde(skip_serializing_if = "empty")]
    pub day: String,
    pub day_episodes: i64,
    /// Most days in a row with anime.
    pub streak: i64,
    #[serde(skip_serializing_if = "empty")]
    pub streak_from: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Speed {
    /// Watched faster than 1x.
    pub episodes: i64,
    pub saved_minutes: i64,
    /// Speed = the average over that viewing.
    #[serde(skip_serializing_if = "empty")]
    pub fastest: Option<Moment>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skips {
    pub pauses: i64,
    pub paused_minutes: i64,
    pub skipped_minutes: i64,
    pub rewound_minutes: i64,
    pub rewinds: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Openings {
    pub watched: i64,
    pub skipped: i64,
    /// Openings in the episodes, including ones Koushin couldn't tell.
    pub total: i64,
    /// Heard 3+ times, never skipped.
    #[serde(skip_serializing_if = "empty")]
    pub never: Option<Theme>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Party {
    pub parties: i64,
    pub hours: f64,
    pub hosted: i64,
    #[serde(skip_serializing_if = "empty")]
    pub peak: i64,
    /// The person watched with most (never on share cards).
    #[serde(skip_serializing_if = "empty")]
    pub with: String,
    #[serde(skip_serializing_if = "empty")]
    pub with_hours: f64,
    #[serde(skip_serializing_if = "empty")]
    pub with_episodes: i64,
    #[serde(skip_serializing_if = "empty")]
    pub people: i64,
    #[serde(skip_serializing_if = "empty")]
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// Share of the time with a known audio language.
    pub japanese: f64,
    pub has_audio: bool,
    #[serde(skip_serializing_if = "empty")]
    pub resolution: String,
    #[serde(skip_serializing_if = "empty")]
    pub resolution_episodes: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filler {
    pub episodes: i64,
    /// The show with the most.
    #[serde(skip_serializing_if = "empty")]
    pub media: String,
    #[serde(skip_serializing_if = "empty")]
    pub show_episodes: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// Koushin running.
    pub hours: f64,
    pub launches: i64,
    /// AniList updates made.
    pub syncs: i64,
    pub crashes: i64,
    pub updates: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sitting {
    pub minutes: i64,
    pub episodes: i64,
    pub date: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    /// "animethemes+koushin"
    pub source: &'static str,
    /// OP / ED.
    #[serde(rename = "type")]
    pub kind: String,
    pub slug: String,
    pub song: String,
    #[serde(skip_serializing_if = "empty")]
    pub artist: String,
    /// A photo of the artist, if AniList has one.
    #[serde(skip_serializing_if = "empty")]
    pub image: String,
    pub media: String,
    pub episodes: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Personality {
    pub main: Label,
    #[serde(skip_serializing_if = "empty")]
    pub also: Vec<Label>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub id: String,
    pub name: String,
    /// Why: "61% of what you logged was after 22:00"
    pub line: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Games {
    #[serde(skip_serializing_if = "empty")]
    pub guess_hours: Option<GuessNumber>,
    /// Which did you watch most?
    #[serde(skip_serializing_if = "empty")]
    pub guess_top: Option<GuessShow>,
    /// Which did you score highest?
    #[serde(skip_serializing_if = "empty")]
    pub guess_rated: Option<GuessShow>,
    /// How many chapters?
    #[serde(skip_serializing_if = "empty")]
    pub guess_chapters: Option<GuessNumber>,
    /// Which anime is this opening from?
    #[serde(skip_serializing_if = "empty")]
    pub guess_opening: Option<GuessOpening>,
    /// Who else has this character's voice?
    #[serde(skip_serializing_if = "empty")]
    pub same_voice: Option<SameVoice>,
    /// Put these in the order you started them.
    #[serde(skip_serializing_if = "empty")]
    pub watch_order: Vec<OrderItem>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderItem {
    pub media: String,
    /// Local date the user started it (list start date, else first episode logged).
    pub date: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuessNumber {
    pub answer: i64,
    pub max: i64,
    pub source: &'static str,
    #[serde(skip_serializing_if = "empty")]
    pub estimate: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuessShow {
    /// Media keys, already shuffled.
    pub options: Vec<String>,
    pub answer: String,
}

/// Plays an opening, or shows its title if there is no audio.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuessOpening {
    /// Media keys, already shuffled.
    pub options: Vec<String>,
    pub answer: String,
    pub slug: String,
    pub song: String,
    #[serde(skip_serializing_if = "empty")]
    pub artist: String,
    /// It's also the opening heard most.
    #[serde(skip_serializing_if = "empty")]
    pub of_year: bool,
}

/// Asks who else has the voice of the `clue`.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SameVoice {
    /// The voice heard in the most shows this year.
    #[serde(skip_serializing_if = "empty")]
    pub most: bool,
    pub actor: String,
    #[serde(skip_serializing_if = "empty")]
    pub image: String,
    pub clue: Character,
    pub options: Vec<Character>,
    /// Index in Options.
    pub answer: i64,
}

/// One value for every day from 1 January.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub source: &'static str,
    /// "episodes" (AniList) or "minutes" (Koushin).
    pub unit: String,
    pub days: Vec<i64>,
    /// Days with anime.
    pub active: i64,
    /// Index of the biggest day.
    pub best: i64,
    /// Most active days in a row.
    pub streak: i64,
    pub streak_from: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fast {
    pub source: &'static str,
    /// Most episodes a day first, up to 4.
    pub items: Vec<FastItem>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FastItem {
    pub media: String,
    pub episodes: i64,
    /// First to last day, both counted.
    pub days: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gems {
    pub source: &'static str,
    pub rare: Popular,
    pub popular: Popular,
    /// Shows on fewer than 10,000 lists.
    pub under: i64,
    pub shows: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Popular {
    pub media: String,
    /// People with it on their AniList.
    pub lists: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stayed {
    pub source: &'static str,
    /// Most dropped first, up to 4.
    pub items: Vec<StayedItem>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StayedItem {
    pub media: String,
    /// Share of the people who started it.
    pub dropped: f64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decades {
    pub source: &'static str,
    /// Media key.
    pub oldest: String,
    pub year: i64,
    /// Oldest first, without empty ends.
    pub items: Vec<Decade>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decade {
    /// 1990.
    pub decade: i64,
    pub shows: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crew {
    pub source: &'static str,
    #[serde(skip_serializing_if = "empty")]
    pub director: Option<Credit>,
    #[serde(skip_serializing_if = "empty")]
    pub composer: Option<Credit>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub image: String,
    pub shows: i64,
    /// Up to 3.
    pub media: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tags {
    pub source: &'static str,
    /// Shows with tags.
    pub of: i64,
    pub items: Vec<Tag>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub name: String,
    pub shows: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backlog {
    pub source: &'static str,
    /// Put on Planning this year.
    pub added: i64,
    /// Started this year after waiting on the list.
    pub started: i64,
    /// Still on Planning.
    pub waiting: i64,
    /// The started show that waited longest.
    #[serde(skip_serializing_if = "empty")]
    pub longest: String,
    #[serde(skip_serializing_if = "empty")]
    pub days: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulcast {
    pub source: &'static str,
    /// Logged within a week of airing.
    pub episodes: i64,
    pub shows: i64,
    /// The median wait.
    pub hours: f64,
    #[serde(skip_serializing_if = "empty")]
    pub fastest: Option<Moment>,
    /// ...its wait.
    #[serde(skip_serializing_if = "empty")]
    pub minutes: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Movies {
    pub source: &'static str,
    pub count: i64,
    pub hours: f64,
    /// Best scored first, up to 4.
    pub media: Vec<String>,
}
