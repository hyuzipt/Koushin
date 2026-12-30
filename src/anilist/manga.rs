//! Finds a manga on AniList.

use serde::Deserialize;
use serde_json::json;

use super::{again, ask, Error};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manga {
    pub id: u32,
    pub title: String,
    pub cover: String,
    /// Not known while it's still going.
    pub chapters: Option<u32>,
}

impl Manga {
    pub fn link(&self) -> String {
        format!("https://anilist.co/manga/{}", self.id)
    }
}

#[derive(Deserialize)]
struct Found {
    #[serde(rename = "Media")]
    media: Option<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: u32,
    title: Titles,
    cover_image: Option<Cover>,
    chapters: Option<u32>,
}

#[derive(Deserialize)]
struct Titles {
    english: Option<String>,
    romaji: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cover {
    extra_large: Option<String>,
    large: Option<String>,
}

/// The best match for a title. Novels often have the same name as their manga,
/// and AniList has them in one list.
pub fn find_manga(title: &str) -> Result<Manga, Error> {
    let query = "query($search: String) { Media(search: $search, type: MANGA, format_not: NOVEL, sort: SEARCH_MATCH) { \
        id title { english romaji } coverImage { extraLarge large } chapters } }";
    let found: Found = again(|| ask(None, query, json!({"search": title})))?;
    let media = found.media.ok_or(Error::Missing)?;
    let first = |texts: [Option<String>; 2]| {
        let mut texts = texts.into_iter().flatten().map(|t| t.trim().to_string());
        texts.find(|t| !t.is_empty()).unwrap_or_default()
    };
    let cover = media.cover_image.map(|c| first([c.extra_large, c.large]));
    Ok(Manga {
        id: media.id,
        title: first([media.title.english, media.title.romaji]),
        cover: cover.unwrap_or_default(),
        chapters: media.chapters.filter(|n| *n > 0),
    })
}
