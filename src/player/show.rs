//! What Discord and the tray say about a file.

use crate::anilist::Anime;
use crate::discord::{unix_time, Activity};
use crate::episodes::{Episode, File};
use crate::mpv;
use crate::party::relay as party;
use crate::stats::About;

pub struct Time {
    pub position: Option<f64>,
    pub duration: f64,
    pub paused: bool,
    pub speed: f64,
}

impl From<&mpv::State> for Time {
    fn from(s: &mpv::State) -> Time {
        Time {
            position: s.position(),
            duration: s.duration,
            paused: s.paused,
            speed: s.speed,
        }
    }
}

pub struct Show {
    title: String,
    episode: Option<String>,
    pub anime: Option<Anime>,
    /// Whether it can go on the user's list.
    sure: bool,
    pub rewatching: bool,
}

impl Show {
    pub fn new(file: &File, found: Episode) -> Show {
        let title = Some(found.anime.title.clone()).filter(|t| !t.is_empty());
        Show {
            title: title.unwrap_or_else(|| file.title.clone()),
            episode: found.episode,
            anime: Some(found.anime),
            sure: found.sure,
            rewatching: false,
        }
    }

    pub fn unknown(file: &File) -> Show {
        Show {
            title: file.title.clone(),
            episode: file.episode.clone(),
            anime: None,
            sure: false,
            rewatching: false,
        }
    }

    pub fn from_host(title: &str, episode: &str, anime: Option<Anime>, rewatching: bool) -> Show {
        Show {
            title: title.into(),
            episode: Some(episode.into()).filter(|e: &String| !e.is_empty()),
            anime,
            sure: false,
            rewatching,
        }
    }

    /// For statistics. `found` is how.
    pub fn about(&self, file: &File, found: &'static str, stream: bool) -> About {
        let name = file.name.rsplit(['/', '\\']).next().unwrap_or_default();
        About {
            id: self.anime.as_ref().map_or(0, |a| a.id),
            title: self.title.clone(),
            file_title: file.title.clone(),
            episode: self.episode.clone().unwrap_or_default(),
            episode_title: file.episode_title.clone(),
            total: self.anime.as_ref().and_then(|a| a.episodes).unwrap_or(0),
            season: file.season.unwrap_or(0),
            year: file.year.unwrap_or(0),
            group: file.group.clone(),
            resolution: file.resolution.clone(),
            file: name.into(),
            source: if stream { "stream" } else { "local" }.into(),
            found: found.into(),
            rewatching: self.rewatching,
        }
    }

    /// For the viewers of a watch party. `None` while mpv hasn't said where
    /// it is.
    pub fn for_viewers(&self, time: &Time) -> Option<party::State> {
        if time.duration <= 0.0 {
            return Some(party::State::default());
        }
        let round = |seconds: f64| (seconds * 10.0).round() / 10.0;
        let anime = self.anime.as_ref();
        Some(party::State {
            anime: self.title.trim().into(),
            episode: self.episode.clone().unwrap_or_default(),
            id: anime.map_or(0, |a| a.id),
            total: anime.and_then(|a| a.episodes).unwrap_or(0),
            cover: anime.map(|a| a.cover.clone()).unwrap_or_default(),
            paused: time.paused,
            position: round(time.position?),
            duration: round(time.duration),
            ready: true,
        })
    }

    /// The anime and the number of the episode, if it can go on the list.
    pub fn to_save(&self) -> Option<(&Anime, u32)> {
        Some((self.anime.as_ref()?, self.number()?))
    }

    /// The number of the episode, unless it could be another one.
    pub fn number(&self) -> Option<u32> {
        self.episode.as_ref()?.parse().ok().filter(|n| *n > 0 && self.sure)
    }

    /// "Ep 5/28", with another word for "Ep".
    fn episode(&self, word: &str) -> Option<String> {
        let episode = self.episode.as_ref()?;
        let total = self.anime.as_ref().and_then(|a| a.episodes);
        let total = total.map_or("??".into(), |n| n.to_string());
        Some(format!("{word} {episode}/{total}"))
    }

    /// "Show · Ep 5/28"
    pub fn text(&self) -> String {
        match self.episode("Ep") {
            Some(e) => format!("{} · {e}", self.title),
            None => self.title.clone(),
        }
    }

    /// "Show · Ep 5/28 · 42%"
    pub fn text_at(&self, time: &Time) -> String {
        let text = self.text();
        match time.position.filter(|_| time.duration > 0.0) {
            Some(at) => {
                let percent = (at / time.duration * 100.0).round().clamp(0.0, 100.0);
                format!("{text} · {percent}%")
            }
            None => text,
        }
    }

    pub fn activity(&self, now: &Time) -> Activity {
        let episode = self.episode("Episode").unwrap_or_else(|| "Episode:".into());
        let words = [
            now.paused.then_some("Paused"),
            self.rewatching.then_some("Rewatching"),
            Some(&*episode),
        ];
        let time = now.position.filter(|_| !now.paused && now.duration > 0.0).map(|at| {
            // At double speed an episode takes half the time.
            let start = unix_time() - at / now.speed;
            (start as i64, Some((start + now.duration / now.speed) as i64))
        });
        Activity {
            title: self.title.clone(),
            state: words.into_iter().flatten().collect::<Vec<_>>().join(" - "),
            cover: self.anime.as_ref().map(|a| a.cover.clone()).unwrap_or_default(),
            link: self.anime.as_ref().map(Anime::link),
            profile: None,
            time,
        }
    }
}
