//! Finds the anime of every file, on its own thread, so mpv never waits.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{Player, Show};
use crate::anilist::{self, Anime, Error, Seasons};
use crate::episodes::{self, File};
use crate::filler::Filler;
use crate::stats::{self, AniList, Who};
use crate::{log, picks, themes};

pub fn run(player: &Player, files: &Receiver<File>) {
    let mut finder = Finder::default();
    let mut next = files.recv().ok();
    while let Some(mut file) = next.take() {
        // Only the newest one matters when someone skips through files.
        if let Some(newer) = files.try_iter().last() {
            file = newer;
        }
        next = find_one(player, file, files, &mut finder).or_else(|| files.recv().ok());
    }
}

/// Gives back the next file when it comes before this one is done.
fn find_one(player: &Player, file: File, files: &Receiver<File>, finder: &mut Finder) -> Option<File> {
    const WAIT: u64 = 5;
    const TRIES: u64 = 60 / WAIT;
    let mut result = finder.find(&file);
    let mut waited = 0;
    for n in 1..=TRIES {
        if !matches!(result, Err(Error::TooMany)) {
            break;
        }
        {
            let mut now = player.lock();
            if now.file.as_ref() == Some(&file) {
                now.waiting = format!("AniList rate limited, retrying in {WAIT}s (try {n})");
            }
        }
        match files.recv_timeout(Duration::from_secs(WAIT)) {
            Err(RecvTimeoutError::Timeout) => {
                waited += WAIT;
                result = finder.find(&file);
            }
            newer => {
                player.lock().waiting.clear();
                return newer.ok();
            }
        }
    }
    let mut problem = String::new();
    let (show, found) = match result {
        Ok((show, false)) => (show, "auto"),
        Ok((show, true)) => (show, "manual"),
        Err(e) => {
            log::write(&format!("AniList lookup failed: {e}"));
            problem = e.short();
            (Show::unknown(&file), "failed")
        }
    };
    let mut now = player.lock();
    now.waiting.clear();
    let about = show.about(&file, found, now.state.is_stream());
    let what = AniList {
        id: about.id,
        title: about.title.clone(),
        method: found.into(),
        waited: waited as f64,
        problem,
        ..AniList::default()
    };
    stats::anilist(stats::event::MATCH, what);
    stats::about(Who::Me, file.name.clone(), about);
    if now.file.as_ref() == Some(&file) {
        if let Some(anime) = &show.anime {
            let (player, file, id) = (player.clone(), file.clone(), anime.id);
            let only = anime.episodes == Some(1);
            themes::look_up(id, show.number(), only, move |themes| {
                stats::themes(Who::Me, file.name.clone(), themes::for_stats(&themes));
                let mut now = player.lock();
                let anime = now.show.as_ref().and_then(|s| s.anime.as_ref());
                if now.file.as_ref() == Some(&file) && anime.is_some_and(|a| a.id == id) {
                    now.themes = themes;
                }
            });
        }
        now.themes.clear();
        (now.show, now.saved) = (Some(show), false);
        player.show(&now);
        if let Some((anime, n)) = now.show.as_ref().and_then(Show::to_save) {
            let player = player.clone();
            finder
                .filler
                .check(anime, n, move || player.lock().file.as_ref() == Some(&file));
        }
    }
    None
}

/// Keeps what AniList said, for the next episodes.
#[derive(Default)]
struct Finder {
    known: HashMap<Question, (Anime, Instant)>,
    seasons: Seasons,
    filler: Filler,
}

#[derive(PartialEq, Eq, Hash)]
enum Question {
    Id(u32),
    Name(String, Option<u32>, Option<u32>),
}

impl Finder {
    /// Also says whether the user picked it.
    fn find(&mut self, file: &File) -> Result<(Show, bool), Error> {
        let (anime, picked) = self.anime(file)?;
        let found = episodes::count(file, anime, picked, &mut self.seasons)?;
        let mut show = Show::new(file, found);
        show.rewatching = show.anime.as_ref().is_some_and(|a| anilist::rewatching(a.id));
        Ok((show, picked))
    }

    /// The anime, and whether the user picked it.
    fn anime(&mut self, file: &File) -> Result<(Anime, bool), Error> {
        if let Some(id) = picks::key(file).and_then(|key| picks::get(&key)) {
            match self.ask(Question::Id(id)) {
                Err(Error::Missing) => {} // AniList doesn't have it anymore
                result => return Ok((result?, true)),
            }
        }
        let name = Question::Name(file.title.clone(), episodes::season(file), file.year);
        Ok((self.ask(name)?, false))
    }

    fn ask(&mut self, question: Question) -> Result<Anime, Error> {
        const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
        self.known.retain(|_, (_, at)| at.elapsed() < FRESH);
        if let Some((anime, _)) = self.known.get(&question) {
            return Ok(anime.clone());
        }
        let anime = match &question {
            Question::Id(id) => anilist::by_id(*id),
            Question::Name(title, season, year) => anilist::find(title, *season, *year),
        }?;
        self.known.insert(question, (anime.clone(), Instant::now()));
        Ok(anime)
    }
}
