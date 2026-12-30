//! What AniList says about an anime.

use serde::Deserialize;

use super::title::is_later_part;

/// Asked for every anime, so one request is enough to know it.
pub const FIELDS: &str = "id title { romaji english native } coverImage { large medium } startDate { year month day } \
    episodes format status nextAiringEpisode { episode } description(asHtml: false)";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Anime {
    pub id: u32,
    pub title: String,
    /// The Japanese one in our letters, if `title` is something else.
    pub other_title: String,
    pub cover: String,
    pub small_cover: String,
    /// "TV", "MOVIE", "OVA", ...
    pub format: String,
    pub year: Option<u32>,
    /// Not known while a show is still airing without an end in sight.
    pub episodes: Option<u32>,
    /// The next one to air, for shows that are still airing.
    pub next: Option<u32>,
    pub started: bool,
    pub start: Option<(u32, u32, u32)>,
    /// AniList counts an episode 0 too, so episode 1 is the second one.
    pub has_episode_0: bool,
}

impl Anime {
    pub fn link(&self) -> String {
        format!("https://anilist.co/anime/{}", self.id)
    }

    pub fn is_series(&self) -> bool {
        is_series(&self.format)
    }

    /// The second half of a season has its own page on AniList.
    pub fn is_later_part(&self) -> bool {
        is_later_part(&self.title) || is_later_part(&self.other_title)
    }
}

pub fn is_series(format: &str) -> bool {
    matches!(format, "TV" | "TV_SHORT" | "ONA")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    id: u32,
    pub title: Titles,
    cover_image: Option<Cover>,
    start_date: Option<Date>,
    episodes: Option<u32>,
    pub format: Option<String>,
    status: Option<String>,
    next_airing_episode: Option<Airing>,
    description: Option<String>,
    /// Only asked for in a search.
    #[serde(default)]
    pub synonyms: Vec<String>,
}

#[derive(Deserialize)]
pub struct Titles {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

impl Titles {
    /// The one to show comes first.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        let all = [&self.english, &self.romaji, &self.native];
        all.into_iter().flatten().map(|t| t.trim()).filter(|t| !t.is_empty())
    }
}

#[derive(Deserialize)]
struct Cover {
    large: Option<String>,
    medium: Option<String>,
}

#[derive(Deserialize, Clone, Copy, Default)]
pub struct Date {
    year: Option<u32>,
    month: Option<u32>,
    day: Option<u32>,
}

impl Date {
    /// Shows without a date are mostly far away.
    pub fn order(self) -> (u32, u32) {
        (self.year.unwrap_or(9999), self.month.unwrap_or(12))
    }

    fn full(self) -> Option<(u32, u32, u32)> {
        Some((self.year?, self.month?, self.day?))
    }
}

#[derive(Deserialize)]
struct Airing {
    episode: u32,
}

impl Media {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn start(&self) -> Date {
        self.start_date.unwrap_or_default()
    }

    pub fn year(&self) -> Option<u32> {
        self.start().year
    }

    pub fn anime(&self) -> Anime {
        let title = self.title.all().next().unwrap_or_default();
        let other = self.title.romaji.as_deref().map(str::trim).unwrap_or_default();
        let cover = self.cover_image.as_ref();
        let large = cover.and_then(|c| c.large.clone()).unwrap_or_default();
        Anime {
            id: self.id,
            title: title.into(),
            other_title: if other.eq_ignore_ascii_case(title) { "" } else { other }.into(),
            small_cover: cover.and_then(|c| c.medium.clone()).unwrap_or_else(|| large.clone()),
            cover: large,
            format: self.format.clone().unwrap_or_default(),
            year: self.year(),
            episodes: self.episodes.filter(|n| *n > 0),
            next: self.next_airing_episode.as_ref().map(|a| a.episode),
            start: self.start().full(),
            started: !matches!(self.status.as_deref(), Some("NOT_YET_RELEASED" | "CANCELLED")),
            has_episode_0: self.description.as_deref().is_some_and(says_episode_0),
        }
    }
}

/// "Note: Includes episode 0."
fn says_episode_0(description: &str) -> bool {
    let text = description.to_lowercase();
    text.split(['.', '\n', '<', '>', '(', ')']).any(|sentence| {
        let Some((_, rest)) = sentence.split_once("includ") else {
            return false;
        };
        ["episode 0", "episode #0", "episode 00", "episode zero"].iter().any(|e| {
            let after = rest.split_once(e).map(|(_, after)| after);
            after.is_some_and(|a| !a.starts_with(|c: char| c.is_alphanumeric()))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_0() {
        for yes in [
            "A story.<br>\n<br>\n<i>Note: Includes episode 0.</i>",
            "Includes episode 0",
            "(Note: This includes a prologue, episode 00)",
        ] {
            assert!(says_episode_0(yes), "{yes}");
        }
        for no in [
            "Note: Includes episode 05.",
            "Episode 0 aired before the show. It includes a new song.",
            "Not included: episode 1",
            "",
        ] {
            assert!(!says_episode_0(no), "{no}");
        }
    }

    #[test]
    fn later_parts() {
        let part = |t: &str| {
            Anime {
                title: t.into(),
                ..Anime::default()
            }
            .is_later_part()
        };
        assert!(part("SPY×FAMILY Part 2"));
        assert!(part("Re:ZERO Season 2 Part 2"));
        assert!(part("Show 2nd Cour"));
        assert!(part("SPY x FAMILY Cour 2"));
        assert!(!part("Jujutsu Kaisen 2nd Season"));
        assert!(!part("The Best Part of Life"));
    }
}
