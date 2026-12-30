//! What a viewer shows: the same as if they played it themselves.

use std::collections::HashSet;
use std::thread;
use std::time::Instant;

use super::relay::{Episode, State};
use super::{update, Role};
use crate::anilist::{self, Anime};
use crate::discord::Activity;
use crate::player::{self, Player, Show, Time};
use crate::settings;
use crate::stats::{self, About, Moment, Sample, Seen, Who};
use crate::themes::{self, Shown};

pub struct Viewer {
    code: String,
    pub host_here: bool,
    /// Whether episodes go on the user's list.
    pub saving: bool,
    state: State,
    since: Instant,
    /// The viewer's own list says so.
    rewatching: bool,
    /// Which anime `rewatching` is about.
    known: u32,
    themes: Vec<Shown>,
    /// Which anime and episode `themes` are for.
    themes_for: (u32, String),
    saved: HashSet<(u32, u32)>,
}

impl Viewer {
    pub fn new(code: &str, saving: bool) -> Viewer {
        Viewer {
            code: code.into(),
            host_here: false,
            saving,
            state: State::default(),
            since: Instant::now(),
            rewatching: false,
            known: 0,
            themes: Vec::new(),
            themes_for: Default::default(),
            saved: HashSet::new(),
        }
    }

    pub fn set(&mut self, state: State) {
        (self.state, self.since) = (state, Instant::now());
        self.record();
    }

    /// For statistics: the host's episodes count for the viewer too.
    pub fn record(&self) {
        let Some(s) = self.state().filter(|_| stats::on()) else {
            return stats::stopped(Who::Host, "party-idle");
        };
        let about = About {
            id: s.id,
            title: s.anime.clone(),
            episode: s.episode.clone(),
            total: s.total,
            source: "party".into(),
            found: "host".into(),
            ..About::default()
        };
        let sample = Sample {
            now: Moment::now(),
            position: self.position(),
            duration: s.duration,
            speed: 1.0,
            paused: s.paused,
            playing: !s.paused,
        };
        stats::about(Who::Host, self.key(), about);
        let seen = Seen {
            key: self.key(),
            sample,
            jump: None,
        };
        stats::seen(Who::Host, seen);
    }

    /// What the host plays, in one word.
    fn key(&self) -> String {
        let s = &self.state;
        format!("party:{}:{}:{}:{}", self.code, s.id, s.anime, s.episode)
    }

    fn position(&self) -> f64 {
        let s = &self.state;
        let gone = if s.paused { 0.0 } else { self.since.elapsed().as_secs_f64() };
        (s.position + gone).min(s.duration)
    }

    fn state(&self) -> Option<&State> {
        Some(&self.state).filter(|s| self.host_here && s.is_playing_something())
    }

    fn show(&self) -> Option<(Show, Time)> {
        let s = self.state()?;
        let anime = (s.id > 0).then(|| Anime {
            id: s.id,
            title: s.anime.clone(),
            episodes: Some(s.total).filter(|n| *n > 0),
            cover: s.cover.clone(),
            ..Anime::default()
        });
        let show = Show::from_host(s.anime.trim(), s.episode.trim(), anime, self.rewatching);
        let time = Time {
            position: Some(self.position()),
            duration: s.duration,
            paused: s.paused,
            speed: 1.0,
        };
        Some((show, time))
    }

    pub fn activity(&self) -> Option<Activity> {
        self.show().map(|(show, time)| show.activity(&time))
    }

    pub fn text(&self) -> Option<String> {
        self.show().map(|(show, time)| show.text_at(&time))
    }

    pub fn themes(&self) -> Vec<Shown> {
        self.state().map(|_| self.themes.clone()).unwrap_or_default()
    }

    /// Only true once for every episode.
    pub fn should_save(&mut self, e: &Episode) -> bool {
        self.saving && e.id > 0 && e.episode > 0 && self.saved.insert((e.id, e.episode))
    }
}

/// Finds out what the host doesn't say, when there's another episode.
pub fn look_up(player: &Player, count: u64) {
    let viewer = |f: &mut dyn FnMut(&mut Viewer)| {
        update(count, |now| {
            if let Role::Viewer(viewer) = &mut now.role {
                f(viewer);
            }
        });
    };
    let (mut anime, mut episode) = (None, None);
    viewer(&mut |v| {
        let Some(s) = v.state().cloned() else { return };
        if s.id != v.known {
            (v.known, v.rewatching) = (s.id, false);
            anime = Some(s.id).filter(|id| *id > 0);
        }
        let key = (s.id, s.episode.clone());
        if key != v.themes_for {
            v.themes_for = key;
            v.themes.clear();
            episode = Some(s).filter(|s| s.id > 0);
        }
    });
    if let Some(id) = anime.filter(|_| settings::token().is_some()) {
        let player = player.clone();
        thread::spawn(move || {
            if anilist::rewatching(id) {
                update(count, |now| match &mut now.role {
                    Role::Viewer(v) if v.known == id => v.rewatching = true,
                    _ => {}
                });
                player.refresh();
            }
        });
    }
    if let Some(s) = episode {
        let (number, only) = (s.episode.trim().parse().ok(), s.total == 1);
        themes::look_up(s.id, number, only, move |themes| {
            update(count, |now| match &mut now.role {
                Role::Viewer(v) if v.themes_for == (s.id, s.episode) => {
                    stats::themes(Who::Host, v.key(), themes::for_stats(&themes));
                    v.themes = themes;
                }
                _ => {}
            });
        });
    }
}

/// Puts an episode on the viewer's own list.
pub fn save(e: Episode) {
    let total = Some(e.total).filter(|n| *n > 0);
    // Has nothing to do with "Enable AniList tracking", which is for the
    // user's own player.
    thread::spawn(move || player::save(e.id, e.episode, total, "party", || true));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewer(state: State) -> Viewer {
        let mut v = Viewer::new("TKDE-4829", true);
        v.host_here = true;
        v.set(state);
        v
    }

    #[test]
    fn same_as_the_host() {
        let state = State {
            anime: "Show".into(),
            episode: "5".into(),
            id: 7,
            total: 24,
            cover: "https://example.com/7.jpg".into(),
            position: 700.0,
            duration: 1400.0,
            ready: true,
            ..State::default()
        };
        let mut v = viewer(state.clone());
        assert_eq!(v.text().as_deref(), Some("Show · Ep 5/24 · 50%"));
        let a = v.activity().unwrap();
        assert_eq!((a.title.as_str(), a.state.as_str()), ("Show", "Episode 5/24"));
        assert_eq!(a.link.as_deref(), Some("https://anilist.co/anime/7"));
        assert_eq!(a.cover, state.cover);
        assert!(matches!(a.time, Some((start, Some(end))) if (1399..=1401).contains(&(end - start))));

        v.rewatching = true;
        v.set(State {
            paused: true,
            ..state.clone()
        });
        let a = v.activity().unwrap();
        assert_eq!((a.state.as_str(), a.time), ("Paused - Rewatching - Episode 5/24", None));

        // Only a name, for what AniList doesn't have.
        let v = viewer(State {
            anime: "Show".into(),
            ready: true,
            ..State::default()
        });
        assert_eq!(v.text().as_deref(), Some("Show"));
        assert_eq!(
            (v.activity().unwrap().state.as_str(), v.activity().unwrap().link),
            ("Episode:", None)
        );
    }

    #[test]
    fn nothing_to_show() {
        let state = State {
            anime: "Show".into(),
            ready: true,
            ..State::default()
        };
        let mut v = viewer(state);
        assert!(v.activity().is_some());
        v.host_here = false;
        assert!(v.activity().is_none() && v.text().is_none());
        assert!(viewer(State::default()).activity().is_none());
    }

    #[test]
    fn every_episode_is_saved_once() {
        let mut v = viewer(State::default());
        let e = |id, episode| Episode { id, episode, total: 24 };
        assert!(v.should_save(&e(7, 5)) && !v.should_save(&e(7, 5)) && v.should_save(&e(7, 6)));
        assert!(!v.should_save(&e(0, 5)) && !v.should_save(&e(7, 0)));
        v.saving = false;
        assert!(!v.should_save(&e(7, 7)));
    }
}
