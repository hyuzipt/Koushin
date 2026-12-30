//! Koushin Wrapped: the user's year in anime.
//!
//! In its days (see dates.rs) it's made once, from the statistics and AniList,
//! and saved with everything it needs (make.rs, file.rs). From then on it's in
//! the menu, and opening it doesn't ask the internet for anything (page.rs).
//! After its last day, everything that was made for it is deleted.
//!
//! Without AniList's part it's never saved. It's tried again later, and at
//! every start.

mod anilist;
mod build;
mod dates;
mod doc;
mod file;
mod images;
mod make;
mod opening;
mod page;
#[cfg(not(feature = "release"))]
mod preview;
pub mod trial;
mod year;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::windows::{browser, message};
use crate::{config, log, stats};
use dates::Dates;
use file::Place;
use make::{Failed, Maker};
use page::Page;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
/// How long to wait after every time it didn't work.
const WAITS: [Duration; 4] = [
    MINUTE.saturating_mul(5),
    MINUTE.saturating_mul(30),
    HOUR.saturating_mul(2),
    HOUR.saturating_mul(6),
];
/// When only the song isn't there. That's one small request.
const SONG_WAIT: Duration = MINUTE.saturating_mul(10);
/// Windows can't wait longer than 49 days.
const LONGEST: Duration = HOUR.saturating_mul(24 * 30);

/// The year that's ready to be opened.
static READY: Mutex<Option<i64>> = Mutex::new(None);
/// Wakes up the thread that waits for the next day that matters.
static WAKE: OnceLock<Sender<()>> = OnceLock::new();
/// The one that's open in the browser, and its year.
static OPEN: Mutex<Option<(i64, Page)>> = Mutex::new(None);

pub fn start() {
    let (wake, woken) = mpsc::channel();
    if WAKE.set(wake).is_ok() {
        thread::spawn(move || Waiting::default().run(&woken));
    }
}

/// The computer was asleep, and it could be another day now.
pub fn wake() {
    if let Some(wake) = WAKE.get() {
        let _ = wake.send(());
    }
}

/// What the menu says, if there's one to open.
pub fn menu_text() -> Option<String> {
    let ready = (*READY.lock().unwrap_or_else(PoisonError::into_inner))?;
    let still_open = dates::current().is_some_and(|d| d.year == ready);
    still_open.then(|| format!("Koushin Wrapped {ready}"))
}

pub fn click() {
    if let Some(year) = *READY.lock().unwrap_or_else(PoisonError::into_inner) {
        thread::spawn(move || open(year));
    }
}

fn open(year: i64) {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, page)) = open.as_ref().filter(|(y, _)| *y == year) {
        page.keep();
        browser::open(&page.url);
        return;
    }
    let folder = stats::folder();
    let place = Place { folder: &folder, year };
    let finished = match stats::vault().map(|vault| place.load(&vault)) {
        Some(Ok(finished)) => finished,
        Some(Err(e)) => {
            // The message stays open, and shouldn't hold up anything.
            drop(open);
            log::write(&format!("wrapped: can't open {year}: {e}"));
            return message::error("Koushin Wrapped", &format!("Your Wrapped couldn't be opened.\n\n{e}"));
        }
        None => return,
    };
    let closed = move || {
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.take_if(|(y, _)| *y == year);
    };
    match Page::open(finished, closed) {
        Ok(page) => {
            stats::feature("wrapped.open");
            browser::open(&page.url);
            *open = Some((year, page));
        }
        Err(e) => log::write(&format!("wrapped: page: {e}")),
    }
}

#[derive(Default)]
struct Waiting {
    failures: usize,
    /// Not before this moment.
    next_try: Option<Instant>,
    /// There's nothing to show for this year.
    nothing: Option<i64>,
}

impl Waiting {
    fn run(mut self, woken: &Receiver<()>) {
        self.next_try = Instant::now().checked_add(config::wrapped_wait());
        loop {
            let wait = self.look().min(LONGEST);
            if woken.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                return;
            }
        }
    }

    /// Does what has to be done today, and says when to look again.
    fn look(&mut self) -> Duration {
        let now = dates::current();
        let folder = stats::folder();
        file::remove_others(&folder, now.map(|d| d.year));
        let there = |d: &Dates| {
            let year = d.year;
            Place { folder: &folder, year }.exists()
        };
        let vault = stats::vault();
        let ready = now.filter(there).filter(|_| vault.is_some());
        *READY.lock().unwrap_or_else(PoisonError::into_inner) = ready.map(|d| d.year);
        let next_day = dates::until_change();
        let (Some(dates), Some(vault), None) = (now, vault, ready) else {
            return next_day;
        };
        if self.nothing == Some(dates.year) {
            return next_day;
        }
        let left = self.next_try.map(|t| t.saturating_duration_since(Instant::now()));
        if let Some(left) = left.filter(|left| !left.is_zero()) {
            return left.min(next_day);
        }
        self.make(Maker {
            dates,
            folder,
            vault,
            patience: opening::PATIENCE,
        });
        // Then the menu gets it.
        Duration::ZERO
    }

    fn make(&mut self, maker: Maker) {
        let (start, year) = (Instant::now(), maker.dates.year);
        let (asked, result) = maker.make();
        match result {
            Ok(()) => {
                self.failures = 0;
                let time = start.elapsed().as_secs();
                log::write(&format!("wrapped: {year} is ready ({asked} AniList requests, {time} s)"));
                stats::feature("wrapped.generated");
            }
            Err(Failed::Nothing) => {
                self.nothing = Some(year);
                log::write(&format!("wrapped: {}", Failed::Nothing));
            }
            Err(why) => {
                let wait = self.wait_after(&why);
                self.next_try = Instant::now().checked_add(wait);
                let minutes = wait.as_secs() / 60;
                log::write(&format!(
                    "wrapped: generating {year} failed ({why}); trying again in {minutes} min"
                ));
            }
        }
    }

    fn wait_after(&mut self, why: &Failed) -> Duration {
        let normal = WAITS[self.failures.min(WAITS.len() - 1)];
        self.failures += 1;
        match why {
            Failed::Song(missing) if missing.known => {
                // Everything else worked.
                self.failures = 0;
                SONG_WAIT
            }
            // AnimeThemes doesn't rest for longer.
            Failed::Song(_) => normal.min(HOUR * 2),
            _ => normal,
        }
    }
}

/// Whether something is on the fake site of a test.
pub fn is_for_tests(url: &str) -> bool {
    let site = config::files_url();
    !site.is_empty() && url.starts_with(&site)
}

#[cfg(test)]
mod tests {
    use super::opening::Missing;
    use super::*;

    #[test]
    fn waits_longer_every_time() {
        let song = |known| {
            Failed::Song(Missing {
                known,
                why: String::new(),
            })
        };
        let other = || Failed::Other(String::new());
        let mut w = Waiting::default();
        let mut minutes = |why| w.wait_after(&why).as_secs() / 60;
        assert_eq!(
            [other(), other(), other(), other(), other()].map(&mut minutes),
            [5, 30, 120, 360, 360]
        );
        assert_eq!(minutes(song(false)), 120);
        assert_eq!([song(true), song(true)].map(&mut minutes), [10, 10]);
        assert_eq!([song(false), other()].map(&mut minutes), [5, 30]);
    }
}
