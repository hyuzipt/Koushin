//! Puts an episode on the user's list once 80% of it is over. The moment is
//! known in advance, so this sleeps until then.

use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use super::{Now, Player};
use crate::anilist::{self, Error};
use crate::party::{self, relay::Episode};
use crate::stats::{self, AniList};
use crate::{log, settings};

const ENOUGH: f64 = 0.8;

pub fn run(player: &Player, changes: &Receiver<()>) {
    loop {
        let mut now = player.lock();
        let left = now.until_enough();
        if left == Some(Duration::ZERO) {
            now.saved = true;
            let episode = now.show.as_ref().and_then(|s| s.to_save());
            let episode = episode.map(|(anime, n)| (anime.id, n, anime.episodes));
            drop(now);
            if let Some((id, n, total)) = episode {
                party::enough(&Episode {
                    id,
                    episode: n,
                    total: total.unwrap_or(0),
                });
                if save(id, n, total, "auto", || settings::get().anilist_tracking) {
                    stats::saved(id, n);
                }
            }
            continue;
        }
        drop(now);
        // Pausing, seeking and other changes come through here too.
        let go_on = match left {
            Some(left) => !matches!(
                changes.recv_timeout(left),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ),
            None => changes.recv().is_ok(),
        };
        if !go_on {
            return;
        }
    }
}

impl Now {
    /// How long until this episode is far enough. `None` when it isn't
    /// playing, or when there's nothing to do.
    fn until_enough(&self) -> Option<Duration> {
        self.show.as_ref()?.to_save()?;
        if self.saved || !self.state.is_playing() || self.state.duration <= 0.0 {
            return None;
        }
        let left = self.state.duration * ENOUGH - self.state.position()?;
        if left <= 0.0 {
            return Some(Duration::ZERO);
        }
        // A bit more, so it really is over by then.
        Duration::try_from_secs_f64(left / self.state.speed + 0.05).ok()
    }
}

/// Tries a few times, as long as it's `wanted`, and says if it worked.
/// `method` is for statistics.
pub fn save(id: u32, episode: u32, total: Option<u32>, method: &'static str, wanted: fn() -> bool) -> bool {
    const TRIES: u32 = 3;
    let what = AniList {
        user: settings::get().user_id,
        id,
        episode,
        total: total.unwrap_or(0),
        method: method.into(),
        ..AniList::default()
    };
    for n in 1..=TRIES {
        let Some(token) = settings::token().filter(|_| wanted()) else {
            return false;
        };
        let e = match anilist::save_progress(&token, id, episode, total) {
            Ok(saved) => {
                let what = AniList {
                    ok: true,
                    status_before: saved.status_before,
                    progress_before: saved.progress_before,
                    status_after: saved.status_after.into(),
                    ..what
                };
                stats::anilist(stats::event::SAVED, what);
                return true;
            }
            Err(e) => e,
        };
        log::write(&format!("AniList: episode {episode} of {id} wasn't saved: {e}"));
        let wait = match e {
            Error::TooMany => anilist::pause_left() + Duration::from_secs(1),
            Error::Other(_) => Duration::from_secs(5),
            Error::Missing => Duration::ZERO,
        };
        if n == TRIES || wait.is_zero() {
            let problem = e.short();
            stats::anilist(stats::event::SAVED, AniList { problem, ..what });
            return false;
        }
        thread::sleep(wait);
    }
    false
}
