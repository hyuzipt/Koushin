//! What's playing: hears from mpv, finds out which anime it is, and passes
//! both on to Discord, the tray and the user's list.

mod find;
mod progress;
mod show;

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::anilist::Anime;
use crate::discord::Discord;
use crate::episodes::File;
use crate::stats::{self, Who};
use crate::themes::Shown;
use crate::windows::pipe;
use crate::{log, mpv, party, picks, torbox};
pub use progress::save;
pub use show::{Show, Time};

#[derive(Clone)]
pub struct Player {
    now: Arc<Mutex<Now>>,
    unknown: Sender<File>,
    /// Something changed that matters for when to save an episode.
    progress: Sender<()>,
    discord: Discord,
}

#[derive(Default)]
struct Now {
    state: mpv::State,
    file: Option<File>,
    /// Empty until AniList has answered.
    show: Option<Show>,
    themes: Vec<Shown>,
    /// Shown behind the title while there's no answer.
    waiting: String,
    /// This episode went on the user's list, or doesn't have to.
    saved: bool,
}

/// What the page to pick another anime needs to know.
pub struct Playing {
    /// What the pick is kept under.
    pub key: String,
    pub title: String,
    pub file: String,
    pub anime: Option<Anime>,
}

impl Player {
    pub fn start(discord: Discord) -> Player {
        let (unknown, files) = mpsc::channel();
        let (progress, changes) = mpsc::channel();
        let player = Player {
            now: Arc::default(),
            unknown,
            progress,
            discord,
        };
        let finder = player.clone();
        thread::spawn(move || find::run(&finder, &files));
        let saver = player.clone();
        thread::spawn(move || progress::run(&saver, &changes));
        player
    }

    /// Waits for mpv and follows it, again and again.
    pub fn follow(self, name: String, opened: Receiver<()>, watching: bool) {
        thread::spawn(move || loop {
            if let Ok(pipe) = pipe::open(&name) {
                while opened.try_recv().is_ok() {}
                stats::mpv_opened();
                let end = mpv::listen(pipe, |state| self.changed(state));
                log::write(&end.map_or_else(|e| format!("mpv: {e}"), |()| "mpv: connection closed".into()));
                stats::mpv_closed();
                self.changed(&mpv::State::default());
                torbox::forget();
            }
            if watching {
                let _ = opened.recv();
            } else {
                // Without news from Windows there's no other way than to look.
                thread::sleep(Duration::from_millis(1500));
            }
        });
    }

    pub fn text(&self) -> Option<String> {
        party::watching(party::Viewer::text).unwrap_or_else(|| self.lock().text())
    }

    pub fn themes(&self) -> Vec<Shown> {
        party::watching(party::Viewer::themes).unwrap_or_else(|| self.lock().themes.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self, state: &mpv::State) {
        let mut now = self.lock();
        now.state = state.clone();
        self.update(&mut now);
    }

    /// The user joined or left a watch party, or the host has something new.
    pub fn refresh(&self) {
        self.update(&mut self.lock());
    }

    fn update(&self, now: &mut Now) {
        let state = now.state.clone();
        // The user's own mpv doesn't count while they watch with someone else.
        if let Some(host) = party::watching(party::Viewer::activity) {
            *now = Now { state, ..Now::default() };
            self.discord.show(host);
            stats::stopped(Who::Me, "party-joined");
            return;
        }
        if let Some(link) = state.unknown_link() {
            if state.loaded {
                let player = self.clone();
                torbox::ask(link, move || player.refresh());
            }
            stats::loading();
            *now = Now { state, ..Now::default() };
            return;
        }
        let Some(name) = state.name() else {
            *now = Now::default();
            self.discord.show(None);
            stats::stopped(Who::Me, "idle");
            party::publish(|| Some(party::relay::State::default()), 1.0);
            return;
        };
        if !state.loaded {
            stats::loading();
            return; // the next file is on its way
        }
        if stats::on() {
            if let Some(seen) = seen(&state, name.clone()) {
                stats::seen(Who::Me, seen);
            }
        }
        if now.file.as_ref().is_some_and(|f| f.name == name) {
            self.show(now);
        } else {
            let file = File::new(name, state.title(), state.folder());
            let _ = self.unknown.send(file.clone());
            *now = Now {
                state,
                file: Some(file),
                ..Now::default()
            };
        }
    }

    /// Discord keeps what it had until it's known what to show.
    fn show(&self, now: &Now) {
        if let Some(show) = &now.show {
            self.discord.show(Some(show.activity(&Time::from(&now.state))));
            let _ = self.progress.send(());
        }
        publish(now);
    }

    /// Tells the viewers of a watch party what's playing.
    pub fn publish(&self) {
        publish(&self.lock());
    }

    /// For "Select correct anime…". `None` if there's nothing to pick for.
    pub fn playing(&self) -> Option<Playing> {
        let now = self.lock();
        let file = now.file.as_ref()?;
        Some(Playing {
            key: picks::key(file)?,
            title: file.title.clone(),
            file: file.name.clone(),
            anime: now.show.as_ref().and_then(|s| s.anime.clone()),
        })
    }

    /// The user picked another anime for these files.
    pub fn picked(&self, key: &str) {
        let mut now = self.lock();
        let Some(file) = now.file.clone() else { return };
        // It could have the same name in another way ("Show" and "Show 2015").
        if picks::key(&file).is_some_and(|k| k == key || picks::get(&k) == picks::get(key)) {
            now.saved = true; // not to the wrong one
            let _ = self.unknown.send(file);
        }
    }
}

/// For statistics. `None` while mpv doesn't say where it is.
fn seen(state: &mpv::State, name: String) -> Option<stats::Seen> {
    let sample = stats::Sample {
        now: stats::Moment::now(),
        position: state.position().filter(|_| !state.seeking)?,
        duration: state.duration,
        speed: state.speed,
        paused: state.paused,
        playing: state.is_playing(),
    };
    Some(stats::Seen {
        key: name,
        sample,
        jump: state.jump,
    })
}

fn publish(now: &Now) {
    let state = || match &now.show {
        Some(show) => show.for_viewers(&Time::from(&now.state)),
        // It isn't known yet.
        None if now.file.is_some() => None,
        None => Some(party::relay::State::default()),
    };
    party::publish(state, now.state.speed);
}

impl Now {
    /// "Show · Ep 5/28 · 42%"
    fn text(&self) -> Option<String> {
        let file = self.file.as_ref()?;
        if !self.waiting.is_empty() {
            return Some(format!("{} · {}", Show::unknown(file).text(), self.waiting));
        }
        Some(self.show.as_ref()?.text_at(&Time::from(&self.state)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_text() {
        let file = File::new("[Kumo] Show S2 - 05 (1080p).mkv".into(), "", None);
        let mut now = Now {
            file: Some(file.clone()),
            ..Now::default()
        };
        assert_eq!(now.text(), None);
        now.show = Some(Show::unknown(&file));
        assert_eq!(now.text().unwrap(), "Show · Ep 5/??");
        now.waiting = "AniList rate limited, retrying in 5s (try 1)".into();
        assert_eq!(
            now.text().unwrap(),
            "Show · Ep 5/?? · AniList rate limited, retrying in 5s (try 1)"
        );
    }
}
