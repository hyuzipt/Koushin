//! Which episode a file really is. Names and AniList don't always count the
//! same way:
//!
//! - Some releases start at episode 0 (`release`).
//! - AniList counts episode 0 of some shows too, so episode 1 is the second.
//! - Some releases count on over seasons (`anilist::Seasons`).
//! - `S00` files are specials, which AniList mostly has somewhere else. They
//!   stay off the user's list, so they can't change where they are in it.

mod release;

use std::path::{Path, PathBuf};

use crate::anilist::title::plain;
use crate::anilist::{Anime, Error, Seasons};
use crate::log;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct File {
    pub name: String,
    pub title: String,
    /// 0 for specials.
    pub season: Option<u32>,
    pub year: Option<u32>,
    pub episode: Option<String>,
    // Only for statistics.
    pub episode_title: String,
    pub group: String,
    pub resolution: String,
    /// Where it is, if it's on this computer.
    pub folder: Option<PathBuf>,
}

impl File {
    /// `media_title` is what mpv shows as the title. It helps when the name
    /// doesn't say everything.
    pub fn new(name: String, media_title: &str, folder: Option<PathBuf>) -> File {
        // echidna my beloved (both of them)
        let file = echidna::parse(&name);
        let more = echidna::parse(media_title);
        let title = [file.title, more.title, media_title.trim().to_string()]
            .into_iter()
            .find(|t| !t.is_empty());
        File {
            title: title.unwrap_or_else(|| name.clone()),
            season: file.season.or(more.season),
            year: file.year.or(more.year),
            episode: file.episode.or(more.episode),
            episode_title: file.episode_title,
            group: file.group,
            resolution: file.resolution,
            name,
            folder,
        }
    }

    /// Without leading zeros or a dot, like AniList counts.
    fn number(&self) -> Option<u32> {
        self.episode.as_ref()?.parse().ok()
    }
}

/// An episode, the way AniList counts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub anime: Anime,
    pub episode: Option<String>,
    /// Whether it can go on the user's list.
    pub sure: bool,
}

/// The season to look for. Specials belong to the show, unless there's only
/// one of them next to a season.
pub fn season(file: &File) -> Option<u32> {
    match file.season {
        Some(0) => Neighbors::of(file).season_with_one_special(),
        other => other,
    }
}

/// `picked` = chosen with "Select correct anime…"
pub fn count(file: &File, anime: Anime, picked: bool, seasons: &mut Seasons) -> Result<Episode, Error> {
    let mut found = Episode {
        episode: file.episode.clone(),
        anime,
        sure: true,
    };
    let total = found.anime.episodes;
    if file.season == Some(0) && !picked {
        let near = Neighbors::of(file);
        let first = found.anime.has_episode_0 && near.season_with_one_special().is_some() && !near.has_all(total);
        if first {
            found.episode = Some("1".into());
        } else {
            found.sure = false;
        }
        return Ok(found);
    }
    let Some(mut n) = file.number() else {
        if found.episode.is_none() && total == Some(1) {
            found.episode = Some("1".into());
        }
        return Ok(found);
    };

    let near = Neighbors::of(file);
    let starts_at_0 = release::has_episode_0(&file.name, &near.names);
    let too_high = total.is_some_and(|t| n > t);
    // Season 2 has more episodes than that, but this one isn't out yet.
    let too_early = (picked || file.season.is_some_and(|s| s > 1)) && found.anime.next.is_some_and(|next| n > next);
    if found.anime.is_series() && (too_high || too_early) {
        match seasons.count_on(&found.anime, n) {
            // What the user picked stays, whatever the number is.
            Ok(Some((anime, episode))) if !picked || anime.id == found.anime.id => {
                (found.anime, n) = (anime, episode);
                if found.anime.has_episode_0 && found.anime.episodes.is_none_or(|t| n < t) {
                    n += 1;
                }
            }
            Ok(_) => {}
            Err(Error::TooMany) => return Err(Error::TooMany),
            Err(e) => {
                log::write(&format!("AniList: the other seasons of {}: {e}", found.anime.id));
                found.sure = false;
            }
        }
    } else if n == 0 {
        n = 1;
    } else if (starts_at_0 || found.anime.has_episode_0) && total.is_none_or(|t| n < t) && !near.has_all(total) {
        n += 1;
    }
    found.episode = Some(n.to_string());
    Ok(found)
}

/// The files of the same show in the same folder.
struct Neighbors {
    names: Vec<String>,
    numbers: Vec<(Option<u32>, u32)>,
    season: Option<u32>,
}

impl Neighbors {
    fn of(file: &File) -> Neighbors {
        let title = plain(&file.title);
        let mut near = Neighbors {
            names: file.folder.as_deref().map(videos).unwrap_or_default(),
            numbers: Vec::new(),
            season: file.season,
        };
        for name in &near.names {
            let other = File::new(name.clone(), "", None);
            let same = if title.is_empty() {
                other.title == file.title
            } else {
                plain(&other.title) == title
            };
            if let Some(n) = other.number().filter(|_| same) {
                near.numbers.push((other.season, n));
            }
        }
        near.numbers.sort_unstable();
        near.numbers.dedup();
        near
    }

    /// The release has as many episodes as AniList, so it counts the same way.
    fn has_all(&self, total: Option<u32>) -> bool {
        let season = if self.season == Some(0) {
            self.season_with_one_special()
        } else {
            self.season
        };
        let last = self.numbers.iter().filter(|(s, _)| *s == season).map(|(_, n)| *n).max();
        total.is_some_and(|t| last.is_some_and(|n| n >= t))
    }

    /// The only season here, if it has exactly one special next to it.
    fn season_with_one_special(&self) -> Option<u32> {
        let specials = self.numbers.iter().filter(|(s, _)| *s == Some(0)).count();
        let mut seasons = self.numbers.iter().filter_map(|(s, _)| *s).filter(|s| *s > 0);
        let first = seasons.next()?;
        (specials == 1 && seasons.all(|s| s == first)).then_some(first)
    }
}

/// The names of the videos in a folder. Not all of them if there are very many.
fn videos(folder: &Path) -> Vec<String> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().take(2000);
    let names = files.filter_map(|f| f.file_name().into_string().ok());
    names.filter(|n| is_video(n)).take(600).collect()
}

pub fn is_video(name: &str) -> bool {
    let end = name.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase());
    matches!(
        end.as_deref(),
        Some("mkv" | "mp4" | "avi" | "mov" | "webm" | "m4v" | "ts" | "m2ts" | "ogm" | "wmv" | "mpg" | "flv")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with these files, for one test.
    fn folder(name: &str, files: &[String]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("koushin-episodes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for file in files {
            std::fs::write(folder.join(file), "").unwrap();
        }
        folder
    }

    fn anime(episodes: u32, has_episode_0: bool) -> Anime {
        Anime {
            id: 1,
            format: "TV".into(),
            episodes: Some(episodes),
            has_episode_0,
            ..Anime::default()
        }
    }

    /// The episode as text, with "not saved" if it stays off the list.
    fn number(folder: &Path, name: &str, anime: &Anime, picked: bool) -> String {
        let file = File::new(name.into(), "", Some(folder.into()));
        let e = count(&file, anime.clone(), picked, &mut Seasons::default()).unwrap_or_else(|e| panic!("{e}"));
        format!("{}{}", e.episode.unwrap_or_default(), if e.sure { "" } else { ", not saved" })
    }

    fn episodes(season: &str, from: u32, to: u32) -> Vec<String> {
        (from..=to)
            .map(|n| format!("Saekano.{season}E{n:02}.1080p.BluRay.mkv"))
            .collect()
    }

    #[test]
    fn saekano() {
        let mut files = episodes("S01", 1, 12);
        files.extend(["Saekano.S00E01.1080p.BluRay.mkv", "Saekano.S00E01.1080p.BluRay.ass"].map(String::from));
        let season_1 = folder("saekano-1", &files);
        let file = |name: &str| File::new(name.into(), "", Some(season_1.clone()));
        assert_eq!(season(&file("Saekano.S00E01.1080p.BluRay.mkv")), Some(1));
        let a = anime(13, true);
        assert_eq!(number(&season_1, "Saekano.S00E01.1080p.BluRay.mkv", &a, false), "1");
        assert_eq!(number(&season_1, "Saekano.S01E01.1080p.BluRay.mkv", &a, false), "2");
        assert_eq!(number(&season_1, "Saekano.S01E12.1080p.BluRay.mkv", &a, false), "13");

        let mut files = episodes("S02", 1, 11);
        files.push("Saekano.S00E02.1080p.BluRay.mkv".into());
        let season_2 = folder("saekano-2", &files);
        let a = anime(12, true);
        assert_eq!(number(&season_2, "Saekano.S00E02.1080p.BluRay.mkv", &a, false), "1");
        assert_eq!(number(&season_2, "Saekano.S02E11.1080p.BluRay.mkv", &a, false), "12");

        // Another release counts the same way as AniList.
        let same = folder("saekano-3", &episodes("S01", 1, 13));
        let a = anime(13, true);
        for (name, want) in [
            ("Saekano.S01E01.1080p.BluRay.mkv", "1"),
            ("Saekano.S01E13.1080p.BluRay.mkv", "13"),
        ] {
            assert_eq!(number(&same, name, &a, false), want);
        }
        for f in [season_1, season_2, same] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn specials() {
        let two = folder("specials", &[episodes("S01", 1, 12), episodes("S00", 1, 2)].concat());
        let name = "Saekano.S00E02.1080p.BluRay.mkv";
        assert_eq!(season(&File::new(name.into(), "", Some(two.clone()))), None);
        assert_eq!(number(&two, name, &anime(13, true), false), "2, not saved");
        assert_eq!(number(&two, name, &anime(2, false), true), "2"); // picked
        let nowhere = Path::new("no such folder");
        assert_eq!(number(nowhere, name, &anime(13, true), false), "2, not saved");
        // One special, but AniList doesn't count it.
        let one = folder("special", &[episodes("S01", 1, 12), episodes("S00", 1, 1)].concat());
        let name = "Saekano.S00E01.1080p.BluRay.mkv";
        assert_eq!(number(&one, name, &anime(12, false), false), "1, not saved");
        for f in [two, one] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn what_a_name_says() {
        let file = |name: &str, media_title| File::new(name.into(), media_title, None);
        let f = file("05.mkv", "Show S3 - 05");
        assert_eq!(
            (f.title.as_str(), f.season, f.episode.as_deref()),
            ("Show", Some(3), Some("5"))
        );
        assert_eq!(file("[Kumo] Show S2 - 05.mkv", "Something else").title, "Show");
    }

    #[test]
    fn other_numbers() {
        let nowhere = Path::new("no such folder");
        let n = |name: &str, a: &Anime| number(nowhere, name, a, false);
        assert_eq!(n("[Kumo] Show - 05.mkv", &anime(12, false)), "5");
        assert_eq!(n("[Kumo] Show - 05.mkv", &anime(12, true)), "6");
        assert_eq!(n("[Kumo] Show - 12.mkv", &anime(12, true)), "12");
        assert_eq!(n("[Kumo] Show - 05.5.mkv", &anime(12, true)), "5.5");
        assert_eq!(n("[Kumo] Some Movie.mkv", &anime(1, false)), "1");
        assert_eq!(n("[Kumo] Some Show.mkv", &anime(12, false)), "");
        let endless = Anime {
            episodes: None,
            ..anime(1, false)
        };
        assert_eq!(n("[Kumo] Show - 1122.mkv", &endless), "1122");
    }
}
