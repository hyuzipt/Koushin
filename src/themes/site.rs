//! Asks AnimeThemes for the openings and endings of an anime.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::saved::{Anime, Entry, Theme};
use crate::config;
use crate::windows::http;

pub enum Error {
    /// Rate limited, for this long.
    TooMany(Duration),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::TooMany(time) => write!(f, "too many requests, waiting {} s", time.as_secs()),
            Error::Other(what) => f.write_str(what),
        }
    }
}

const QUERY: &str = "query ($id: Int!) { findAnimeByExternalSite(site: ANILIST, id: [$id]) { \
    siteUrl resources(site: ANILIST) { nodes { externalId } } \
    animethemes { id type sequence slug group { slug } \
    song { title { romaji native } performances { alias relevance artist { name { main } } } } \
    animethemeentries { version episodes videos { nodes { tags priority audio { link } } } } } } }";

/// Only the id on AniList is sent.
pub fn ask(id: u32) -> Result<Anime, Error> {
    let other = |e: String| Error::Other(e);
    let body = json!({"query": QUERY, "variables": {"id": id}}).to_string();
    let answer = http::post_json(&config::themes_url(), body.as_bytes(), &[]).map_err(|e| other(e.to_string()))?;
    match answer.status {
        200 => read(id, &answer.body).map_err(other),
        429 => {
            let time = answer.header("Retry-After").and_then(|s| s.parse().ok()).filter(|s| *s > 0);
            Err(Error::TooMany(Duration::from_secs(time.unwrap_or(60))))
        }
        status => Err(other(format!("the site answered {status}"))),
    }
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    message: String,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "findAnimeByExternalSite")]
    found: Option<Vec<Found>>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    site_url: Option<String>,
    resources: Nodes<Link>,
    animethemes: Vec<FoundTheme>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    external_id: Option<u32>,
}

#[derive(Deserialize)]
struct FoundTheme {
    id: u32,
    r#type: Option<String>,
    sequence: Option<u32>,
    slug: Option<String>,
    group: Option<Group>,
    song: Option<Song>,
    animethemeentries: Vec<FoundEntry>,
}

#[derive(Deserialize)]
struct Group {
    slug: Option<String>,
}

#[derive(Deserialize)]
struct Song {
    title: Option<Title>,
    performances: Option<Vec<Performance>>,
}

#[derive(Deserialize)]
struct Title {
    romaji: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct Performance {
    alias: Option<String>,
    relevance: Option<i64>,
    artist: Option<Artist>,
}

#[derive(Deserialize)]
struct Artist {
    name: Name,
}

#[derive(Deserialize)]
struct Name {
    main: Option<String>,
}

#[derive(Deserialize)]
struct FoundEntry {
    version: Option<u32>,
    episodes: Option<String>,
    videos: Nodes<Video>,
}

#[derive(Deserialize)]
struct Video {
    /// "NCBD1080", or nothing when it's just from TV.
    tags: Option<String>,
    /// Higher is better.
    priority: Option<i64>,
    audio: Option<Audio>,
}

#[derive(Deserialize)]
struct Audio {
    link: Option<String>,
}

fn read(id: u32, answer: &[u8]) -> Result<Anime, String> {
    let answer: Answer = serde_json::from_slice(answer).map_err(|e| e.to_string())?;
    if let Some(problem) = answer.errors.into_iter().next() {
        return Err(problem.message);
    }
    let found = answer.data.and_then(|d| d.found).ok_or("the answer is empty")?;
    let mut anime = Anime::new(id);
    for f in found {
        let url = f.site_url.unwrap_or_default();
        // Only what really belongs to this anime.
        let right_one = f.resources.nodes.iter().any(|n| n.external_id == Some(id));
        if right_one && url.starts_with("https://animethemes.moe/") {
            (anime.url, anime.missing) = (url, false);
            anime.themes = f.animethemes.into_iter().filter_map(theme).collect();
            break;
        }
    }
    Ok(anime)
}

fn theme(t: FoundTheme) -> Option<Theme> {
    let kind = t.r#type.filter(|k| k == "OP" || k == "ED")?;
    let slug = t.slug.filter(|s| !s.is_empty()).unwrap_or_else(|| {
        let number = t.sequence.map(|n| n.to_string()).unwrap_or_default();
        format!("{kind}{number}")
    });
    // A theme without a number has a 1 in its address.
    let number = t.sequence.filter(|n| *n > 0).unwrap_or(1);
    let name = format!("{kind}{number}");
    let group = t.group.as_ref().and_then(|g| g.slug.as_deref()).unwrap_or_default();
    let entry = |e: FoundEntry| Entry {
        version: e.version.unwrap_or(0),
        page: page(&name, e.version, group, &e.videos.nodes),
        audio: audio(e.videos.nodes),
        episodes: e.episodes.unwrap_or_default().trim().into(),
    };
    let entries = t.animethemeentries.into_iter().map(entry).collect();
    let (title, performances) = t.song.map_or((None, None), |s| (s.title, s.performances));
    let title = title.and_then(|t| [t.romaji, t.native].into_iter().flatten().find(|t| !t.is_empty()));
    Some(Theme {
        id: t.id,
        kind,
        slug,
        other_version: t.group.is_some(),
        song: title.unwrap_or_default(),
        artist: artists(performances.unwrap_or_default()),
        entries,
    })
}

/// The best video, or the first one of those that are just as good.
fn best<'a>(videos: impl DoubleEndedIterator<Item = &'a Video>) -> Option<&'a Video> {
    videos.rev().max_by_key(|v| v.priority)
}

/// The last part of the address of the best video's page. The site only has
/// pages for videos, with exactly this name: "OP2v2-NCBD1080".
fn page(name: &str, version: Option<u32>, group: &str, videos: &[Video]) -> String {
    let Some(best) = best(videos.iter()) else {
        return String::new();
    };
    let mut page = name.to_string();
    if let Some(v) = version.filter(|v| *v > 1) {
        page += &format!("v{v}");
    }
    for part in [group, best.tags.as_deref().unwrap_or_default()] {
        if !part.is_empty() {
            page += &format!("-{part}");
        }
    }
    page
}

/// The address of the best video's sound.
fn audio(mut videos: Vec<Video>) -> String {
    let link = |v: &Video| v.audio.as_ref().and_then(|a| a.link.clone()).unwrap_or_default();
    videos.retain(|v| super::is_audio(&link(v)));
    best(videos.iter()).map(link).unwrap_or_default()
}

/// "A, B & C", the most important one first.
fn artists(mut all: Vec<Performance>) -> String {
    all.sort_by_key(|p| p.relevance);
    let mut names: Vec<String> = Vec::new();
    for p in all {
        let main = p.artist.and_then(|a| a.name.main);
        let name = [p.alias, main].into_iter().flatten().find(|n| !n.is_empty());
        let name = name.unwrap_or_default().trim().to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} & {last}", rest.join(", ")),
        Some((only, _)) => only.clone(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(tags: &str, priority: i64, sound: &str) -> Video {
        Video {
            tags: Some(tags.into()).filter(|t: &String| !t.is_empty()),
            priority: Some(priority),
            audio: Some(Audio {
                link: Some(sound.into()),
            }),
        }
    }

    #[test]
    fn reads_an_answer() {
        let answer = br#"{"data":{"findAnimeByExternalSite":[
            {"siteUrl":"https://animethemes.moe/anime/wrong","resources":{"nodes":[{"externalId":1}]},"animethemes":[]},
            {"siteUrl":"https://animethemes.moe/anime/show","resources":{"nodes":[{"externalId":7}]},"animethemes":[
                {"id":11,"type":"OP","sequence":null,"slug":"OP1","group":null,
                 "song":{"title":{"romaji":"Song","native":null},"performances":[
                    {"alias":null,"relevance":3,"artist":{"name":{"main":"C"}}},
                    {"alias":"A","relevance":1,"artist":{"name":{"main":"X"}}},
                    {"alias":null,"relevance":2,"artist":{"name":{"main":"B"}}},
                    {"alias":null,"relevance":4,"artist":{"name":{"main":"B"}}}]},
                 "animethemeentries":[{"version":1,"episodes":" 1-7, 9-11","videos":{"nodes":[
                    {"tags":null,"priority":20,"audio":{"link":"https://a.animethemes.moe/a.ogg"}},
                    {"tags":"NCBD1080","priority":60,"audio":null}]}}]},
                {"id":12,"type":"ED","sequence":2,"slug":"","group":{"slug":"dub"},"song":null,
                 "animethemeentries":[{"version":null,"episodes":null,"videos":{"nodes":[]}}]},
                {"id":13,"type":"IN","sequence":1,"slug":"IN1","group":null,"song":null,"animethemeentries":[]}]}]}}"#;
        let anime = read(7, answer).unwrap();
        assert_eq!((&*anime.url, anime.missing), ("https://animethemes.moe/anime/show", false));
        let [op, ed] = &anime.themes[..] else {
            panic!("{}", anime.themes.len())
        };
        assert_eq!((&*op.slug, &*op.song, &*op.artist), ("OP1", "Song", "A, B & C"));
        let e = &op.entries[0];
        assert_eq!(
            (&*e.episodes, &*e.page, &*e.audio),
            ("1-7, 9-11", "OP1-NCBD1080", "https://a.animethemes.moe/a.ogg")
        );
        assert_eq!((&*ed.slug, ed.other_version, &*ed.entries[0].page), ("ED2", true, ""));
        // Nobody else's themes
        assert!(read(5, answer).unwrap().missing);
        assert_eq!(
            read(7, br#"{"errors":[{"message":"no"}],"data":null}"#).err().as_deref(),
            Some("no")
        );
    }

    /// The names of real pages.
    #[test]
    fn pages() {
        let (bd, tv) = (video("NCBD1080", 60, ""), video("", 20, ""));
        assert_eq!(page("OP2", Some(1), "", &[bd]), "OP2-NCBD1080");
        let bd = video("NCBD1080", 60, "");
        assert_eq!(page("OP1", Some(2), "", &[tv, bd]), "OP1v2-NCBD1080");
        let (lyrics, tv) = (video("Lyrics", 19, ""), video("", 20, ""));
        assert_eq!(page("OP14", Some(1), "", &[lyrics, tv]), "OP14");
        assert_eq!(page("OP1", Some(1), "EN", &[video("DVD480", 50, "")]), "OP1-EN-DVD480");
        assert_eq!(page("ED7", None, "ShounenHen", &[video("", 20, "")]), "ED7-ShounenHen");
        assert_eq!(page("OP1", Some(1), "", &[]), "");
    }

    #[test]
    fn sound() {
        let (a, b) = ("https://a.animethemes.moe/a.ogg", "https://a.animethemes.moe/b.ogg");
        let other = "https://example.com/c.ogg";
        assert_eq!(audio(vec![video("", 1, a), video("", 1, b), video("", 9, other)]), a);
        assert_eq!(audio(vec![video("", 9, other)]), "");
    }
}
