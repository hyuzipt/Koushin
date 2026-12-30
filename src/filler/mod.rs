//! Warns once when an episode is filler, with the lists of
//! animefillerlist.com. Wrapped counts them too, even without the warning.

mod site;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::anilist::Anime;
use crate::stats::{self, AniList};
use crate::windows::{http, message};
use crate::{config, date, log, settings};
use site::{Episode, Page};

#[derive(Clone, Default)]
pub struct Filler(Arc<Mutex<Known>>);

/// Everything is only asked for once a day.
#[derive(Default)]
struct Known {
    /// The anime and episode numbers that were looked at, and whether that
    /// was for a warning.
    done: HashSet<(u32, u32, bool)>,
    pages: Arc<Vec<Page>>,
    /// The filler episodes of every anime, counted like AniList does.
    filler: HashMap<u32, HashSet<u32>>,
    /// Since when that's known. New episodes are added every week.
    since: Option<Instant>,
    /// Site was down. Wait a bit before trying again.
    failed: Option<Instant>,
}

impl Filler {
    /// Looks up the episode on a thread of its own, and shows the message if
    /// it's turned on and `still_on` says that it's still playing.
    pub fn check(&self, anime: &Anime, episode: u32, still_on: impl FnOnce() -> bool + Send + 'static) {
        let warn = settings::get().warn_filler;
        let useful = warn || stats::on();
        if !useful || !self.lock().done.insert((anime.id, episode, warn)) {
            return;
        }
        let (known, anime) = (self.clone(), anime.clone());
        thread::spawn(move || {
            let Some(filler) = known.is_filler(&anime, episode) else {
                return;
            };
            stats::filler(anime.id, episode, filler);
            if filler && warn && still_on() {
                let what = AniList {
                    id: anime.id,
                    title: anime.title.clone(),
                    episode,
                    ..AniList::default()
                };
                stats::anilist(stats::event::FILLER_WARNING, what);
                let text = format!(
                    "You are watching a filler episode:\n\n{} - episode {episode}\n\n(From animefillerlist.com)",
                    anime.title
                );
                message::info("Koushin: Filler episode", &text);
            }
        });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` if the site doesn't say.
    fn is_filler(&self, anime: &Anime, episode: u32) -> Option<bool> {
        let says = |filler: &HashSet<u32>| (!filler.is_empty()).then(|| filler.contains(&episode));
        const REST: Duration = Duration::from_secs(10 * 60);
        const DAY: Duration = Duration::from_secs(24 * 60 * 60);
        // Looking it up takes a moment, and `check` can't wait for that.
        let mut pages = {
            let mut known = self.lock();
            if known.since.is_none_or(|at| at.elapsed() > DAY) {
                known.since = Some(Instant::now());
                known.pages = Arc::default();
                known.filler.clear();
            }
            if let Some(filler) = known.filler.get(&anime.id) {
                return says(filler);
            }
            if known.failed.is_some_and(|at| at.elapsed() < REST) {
                return None;
            }
            known.pages.clone()
        };
        let found = look_up(anime, &mut pages);
        let mut known = self.lock();
        known.pages = pages;
        match found {
            Ok(filler) => {
                let answer = says(&filler);
                known.filler.insert(anime.id, filler);
                answer
            }
            Err(e) => {
                log::write(&format!("filler: lookup failed: {e}"));
                known.failed = Some(Instant::now());
                None
            }
        }
    }
}

// made for naruto (ahem)
/// The filler episodes of an anime. There are none if the site doesn't have it.
fn look_up(anime: &Anime, pages: &mut Arc<Vec<Page>>) -> Result<HashSet<u32>, String> {
    let none = Ok(HashSet::new());
    let Some((year, month, day)) = anime.start.filter(|_| anime.is_series()) else {
        return none;
    };
    if pages.is_empty() {
        *pages = Arc::new(site::pages(&get("/shows")?));
        if pages.is_empty() {
            return Err("the list of shows is empty".into());
        }
    }
    let Some(page) = site::find(pages, &[&anime.title, &anime.other_title], year) else {
        return none;
    };
    let episodes = site::episodes(&get(&page.path)?);
    if !episodes.iter().any(|e| e.filler) {
        return none;
    }
    let Some(first) = site::season_start(&episodes, date::day(year, month, day)) else {
        return none;
    };
    // The page counts on after the last season, AniList begins at 1.
    let filler = |e: &Episode| (e.filler && e.number >= first).then(|| e.number - first + 1);
    Ok(episodes.iter().filter_map(filler).collect())
}

fn get(path: &str) -> Result<String, String> {
    let url = config::filler_url() + path;
    let answer = http::get(&url, &[], 16 << 20).map_err(|e| e.to_string())?;
    if answer.status != 200 {
        return Err(format!("animefillerlist.com answered {}", answer.status));
    }
    Ok(String::from_utf8_lossy(&answer.body).into_owned())
}
