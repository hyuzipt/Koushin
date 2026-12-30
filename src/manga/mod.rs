//! Shows the manga that's being read in Suwayomi on Discord.
//!
//! Suwayomi has no events for page turns, so this has to poll. Slower while
//! Suwayomi is closed, and not at all when it's turned off.

mod server;

use std::collections::HashMap;
use std::sync::OnceLock;
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use crate::anilist::{self, Error, Manga};
use crate::discord::{unix_time, Activity, Discord};
use crate::{config, log, settings, stats};
use server::Chapter;

static THREAD: OnceLock<Thread> = OnceLock::new();

// read rent a girlfriend
pub fn start(discord: Discord) {
    let thread = thread::spawn(move || {
        let mut reader = Reader::default();
        loop {
            let s = settings::get();
            if s.discord_rpc && s.suwayomi_enabled {
                let activity = reader.look();
                // It could have been turned off in the meantime.
                if settings::get().suwayomi_enabled {
                    discord.show_manga(activity);
                }
                thread::park_timeout(reader.wait);
            } else {
                discord.show_manga(None);
                reader.shown = None;
                reader.count(None);
                thread::park();
            }
        }
    });
    let _ = THREAD.set(thread.thread().clone());
}

pub fn refresh() {
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

#[derive(Default)]
struct Reader {
    wait: Duration,
    open: bool,
    /// The last chapter, and when its last page was turned (if that's not too
    /// long ago to say).
    last: Option<(Chapter, Option<Instant>)>,
    /// What went wrong, to log it only once.
    problem: String,
    /// The last page that's in the statistics.
    counted: Option<Instant>,
    /// The manga on Discord, and since when.
    shown: Option<(i64, i64)>,
    known: HashMap<i64, Known>,
}

/// What AniList said about a manga, or when it can be asked again.
enum Known {
    Manga(Manga),
    Failed(Instant),
}

impl Reader {
    fn look(&mut self) -> Option<Activity> {
        const CLOSED: Duration = Duration::from_secs(10);
        let chapter = self.ask();
        let poll = config::suwayomi_poll();
        self.wait = if self.open { poll } else { poll.max(CLOSED) };
        let activity = chapter.as_ref().and_then(|c| self.activity(c));
        self.count(chapter.as_ref());
        activity
    }

    /// For statistics: every page once, and when nobody's reading anymore.
    fn count(&mut self, chapter: Option<&Chapter>) {
        let Some(c) = chapter else {
            if self.counted.take().is_some() {
                stats::not_reading();
            }
            return;
        };
        let at = self.last.as_ref().and_then(|(_, at)| *at);
        if at == self.counted {
            return;
        }
        self.counted = at;
        let known = match self.known.get(&c.manga.id) {
            Some(Known::Manga(manga)) => Some(manga),
            _ => None,
        };
        let title = known.map(|m| m.title.clone()).filter(|t| !t.is_empty());
        stats::reading(stats::Manga {
            id: c.manga.id,
            anilist: known.map_or(0, |m| m.id),
            title: title.unwrap_or_else(|| c.manga.title.trim().into()),
            chapter: c.chapter_number,
            status: c.manga.status.clone().unwrap_or_default(),
            ..stats::Manga::default()
        });
    }

    /// The last chapter, if someone's reading it.
    fn ask(&mut self) -> Option<Chapter> {
        self.open = self.open || server::is_open();
        if !self.open {
            return None;
        }
        match server::last_read() {
            Ok(chapter) => {
                self.problem.clear();
                self.turned(chapter?);
            }
            Err(e) => {
                self.open = server::is_open();
                if !self.open {
                    return None;
                }
                if self.problem != e {
                    log::write(&format!("suwayomi: {e}"));
                    self.problem = e;
                }
            }
        }
        let (chapter, at) = self.last.as_ref()?;
        let reading = at.is_some_and(|at| at.elapsed() < config::suwayomi_timeout());
        reading.then(|| chapter.clone())
    }

    /// Finds out if a page was turned since the last time.
    fn turned(&mut self, chapter: Chapter) {
        let now = Instant::now();
        let at = match &self.last {
            Some((last, at)) if last.last_read_at == chapter.last_read_at => *at,
            Some(_) => Some(now),
            // The first time, that could have been long ago.
            None => now.checked_sub(read_ago(&chapter.last_read_at)),
        };
        self.last = Some((chapter, at));
    }

    fn activity(&mut self, chapter: &Chapter) -> Option<Activity> {
        let id = chapter.manga.id;
        let manga = self.manga(chapter);
        let since = match self.shown {
            Some((shown, since)) if shown == id => since,
            _ => unix_time() as i64,
        };
        self.shown = Some((id, since));
        let titles = [
            manga.as_ref().map_or("", |m| &m.title),
            chapter.manga.title.trim(),
            "Suwayomi",
        ];
        let title = titles.into_iter().find(|t| !t.is_empty()).unwrap_or_default();
        Some(Activity {
            title: title.into(),
            state: state(chapter, manga.as_ref()),
            cover: manga.as_ref().map(|m| m.cover.clone()).unwrap_or_default(),
            link: manga.as_ref().map(Manga::link),
            profile: None,
            time: Some((since, None)),
        })
    }

    fn manga(&mut self, chapter: &Chapter) -> Option<Manga> {
        let id = chapter.manga.id;
        match self.known.get(&id) {
            Some(Known::Manga(manga)) => return Some(manga.clone()),
            Some(Known::Failed(until)) if Instant::now() < *until => return None,
            _ => {}
        }
        let title = chapter.manga.title.trim();
        let found = if title.is_empty() {
            Err(Error::Missing)
        } else {
            anilist::find_manga(title)
        };
        let known = match found {
            Ok(manga) => Known::Manga(manga),
            Err(e) => {
                log::write(&format!("AniList: manga {title:?}: {e}"));
                let wait = match e {
                    Error::TooMany => anilist::pause_left(),
                    Error::Missing => Duration::from_secs(6 * 60 * 60),
                    Error::Other(_) => Duration::from_secs(60),
                };
                Known::Failed(Instant::now() + wait)
            }
        };
        self.known.insert(id, known);
        match self.known.get(&id) {
            Some(Known::Manga(manga)) => Some(manga.clone()),
            _ => None,
        }
    }
}

/// How long ago that was. Suwayomi has said it in seconds and in milliseconds.
fn read_ago(at: &str) -> Duration {
    let at = at.trim().parse::<f64>().unwrap_or(0.0);
    let at = if at < 1e12 { at } else { at / 1000.0 };
    Duration::from_secs_f64((unix_time() - at).max(0.0))
}

/// "Reading: Ch. 5 / 100 chapters"
fn state(chapter: &Chapter, manga: Option<&Manga>) -> String {
    // 10.0 is 10, and 10.5 stays.
    let number = format!("{:.1}", chapter.chapter_number);
    let mut text = format!("Reading: Ch. {}", number.trim_end_matches(".0"));
    let completed = chapter
        .manga
        .status
        .as_ref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("COMPLETED"));
    if let Some(total) = manga.and_then(|m| m.chapters).filter(|_| completed) {
        text += &format!(" / {total} chapters");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let state = |chapter_number: f64, status: &str, chapters: Option<u32>| {
            let chapter = Chapter {
                chapter_number,
                last_read_at: "1".into(),
                manga: server::Manga {
                    id: 1,
                    title: "Show".into(),
                    status: Some(status.into()),
                },
            };
            let manga = Manga {
                chapters,
                ..Manga::default()
            };
            state(&chapter, Some(&manga))
        };
        assert_eq!(state(5.0, "ONGOING", None), "Reading: Ch. 5");
        assert_eq!(state(10.0, "ONGOING", Some(100)), "Reading: Ch. 10");
        assert_eq!(state(10.5, "COMPLETED", Some(100)), "Reading: Ch. 10.5 / 100 chapters");
        assert_eq!(state(0.0, "COMPLETED", None), "Reading: Ch. 0");
    }

    #[test]
    fn ages() {
        let now = unix_time();
        let near = |at: String, want: f64| (read_ago(&at).as_secs_f64() - want).abs() < 2.0;
        assert!(near(format!("{:.0}", now - 90.0), 90.0));
        assert!(near(format!("{:.0}", (now - 90.0) * 1000.0), 90.0));
        assert!(near(format!("{:.0}", now + 90.0), 0.0));
        assert!(near("x".into(), now));
    }
}
