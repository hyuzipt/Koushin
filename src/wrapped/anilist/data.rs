//! What AniList says about someone's lists. The names are AniList's.

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

#[derive(Debug, Default)]
#[cfg_attr(not(feature = "release"), derive(Deserialize))]
pub struct AniList {
    pub viewer: Viewer,
    pub anime: Vec<Entry>,
    pub manga: Vec<Entry>,
    pub activities: Vec<Activity>,
    /// By the id of the show.
    pub credits: HashMap<u32, Credits>,
    pub details: HashMap<u32, Details>,
    /// When every episode of a show aired, in seconds since 1970.
    pub airing: HashMap<u32, HashMap<i64, i64>>,
}

/// AniList can leave out everything.
pub(super) fn or_empty<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

/// Things in a list can be missing too.
#[derive(Clone)]
pub struct List<T>(pub Vec<T>);

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List(Vec::new())
    }
}

impl<T: fmt::Debug> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<T> Deref for List<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<List<T>, D::Error> {
        let all = Vec::<Option<T>>::deserialize(from)?;
        Ok(List(all.into_iter().flatten().collect()))
    }
}

macro_rules! data {
    ($($(#[$about:meta])* $name:ident { $($(#[$more:meta])* $field:ident: $type:ty,)* })*) => {$(
        $(#[$about])*
        #[derive(Debug, Clone, Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            $($(#[$more])* #[serde(deserialize_with = "crate::wrapped::anilist::data::or_empty")] pub $field: $type,)*
        }
    )*};
}
pub(super) use data;

data! {
    /// Parts of it can be missing.
    Date {
        year: Option<i64>,
        month: Option<i64>,
        day: Option<i64>,
    }

    Name {
        full: String,
    }

    Image {
        large: String,
    }

    Title {
        romaji: String,
        english: String,
        native: String,
    }

    Cover {
        large: String,
        color: String,
    }

    Media {
        id: u32,
        title: Title,
        cover_image: Cover,
        format: String,
        episodes: i64,
        chapters: i64,
        /// Minutes of an episode.
        duration: i64,
        season: String,
        season_year: i64,
        start_date: Date,
        genres: List<String>,
        /// How many people have it on their list.
        popularity: i64,
        /// From 0 to 100, like every score here.
        mean_score: i64,
        is_adult: bool,
        studios: Studios,
    }

    Studios {
        edges: List<StudioEdge>,
    }

    StudioEdge {
        is_main: bool,
        node: Studio,
    }

    Studio {
        id: u32,
        name: String,
        is_animation_studio: bool,
    }

    Entry {
        id: u32,
        status: String,
        score: f64,
        /// The same score, for the other ways to give one.
        s10d: f64,
        s10: f64,
        s5: f64,
        s3: f64,
        progress: i64,
        private: bool,
        started_at: Date,
        completed_at: Date,
        created_at: i64,
        updated_at: i64,
        media: Media,
    }

    Viewer {
        id: u32,
        name: String,
        avatar: Image,
        options: Options,
        media_list_options: ListOptions,
        statistics: Statistics,
    }

    Options {
        display_adult_content: bool,
        disabled_list_activity: List<DisabledActivity>,
    }

    DisabledActivity {
        #[serde(rename = "type")]
        kind: String,
        disabled: bool,
    }

    ListOptions {
        score_format: String,
    }

    Statistics {
        anime: Totals,
        manga: Totals,
    }

    Totals {
        minutes_watched: i64,
        genres: List<GenreTotal>,
        start_years: List<StartYear>,
    }

    GenreTotal {
        genre: String,
        minutes_watched: i64,
    }

    StartYear {
        start_year: i64,
        count: i64,
        minutes_watched: i64,
        chapters_read: i64,
    }

    Activity {
        id: u32,
        /// "ANIME_LIST" or "MANGA_LIST"
        #[serde(rename = "type")]
        kind: String,
        /// "watched episode"
        status: String,
        /// "12 - 14"
        progress: String,
        created_at: i64,
        media: MediaId,
    }

    MediaId {
        id: u32,
    }

    Person {
        id: u32,
        name: Name,
        image: Image,
        gender: String,
    }

    Credits {
        id: u32,
        characters: Characters,
        staff: Staff,
    }

    Characters {
        edges: List<CharacterEdge>,
    }

    CharacterEdge {
        /// "MAIN"
        role: String,
        node: Person,
        voice_actors: List<Person>,
    }

    Staff {
        edges: List<StaffEdge>,
    }

    StaffEdge {
        role: String,
        node: Person,
    }

    Details {
        id: u32,
        tags: List<Tag>,
        stats: Stats,
    }

    Tag {
        name: String,
        /// How much it's about this, from 0 to 100.
        rank: i64,
        category: String,
        is_general_spoiler: bool,
        is_media_spoiler: bool,
        is_adult: bool,
    }

    Stats {
        status_distribution: List<StatusCount>,
    }

    StatusCount {
        status: String,
        amount: i64,
    }
}

impl Media {
    pub fn name(&self) -> &str {
        let names = [&self.title.english, &self.title.romaji, &self.title.native];
        names.into_iter().map(|t| t.trim()).find(|t| !t.is_empty()).unwrap_or("")
    }

    /// The length of an episode, or how long they usually are.
    pub fn minutes(&self) -> f64 {
        match self.format.as_str() {
            _ if self.duration > 0 => self.duration as f64,
            "TV_SHORT" => 5.0,
            "MOVIE" => 100.0,
            "MUSIC" => 4.0,
            _ => 24.0,
        }
    }
}

impl Date {
    pub fn full(&self) -> Option<crate::date::Day> {
        let parts = [self.year, self.month, self.day];
        match parts.map(|n| n.filter(|n| *n > 0)) {
            [Some(y), Some(m), Some(d)] => Some(crate::date::Day::new(y, m, d)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_missing() {
        let text = r#"{"id": 5, "title": null, "genres": null, "episodes": null, "startDate": {"year": null},
            "studios": {"edges": [null, {"isMain": true, "node": null}]}}"#;
        let media: Media = serde_json::from_str(text).unwrap();
        assert_eq!((media.id, media.name(), media.genres.len()), (5, "", 0));
        assert_eq!((media.studios.edges.len(), media.minutes()), (1, 24.0));
    }
}
