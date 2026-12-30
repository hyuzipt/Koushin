//! Makes a Wrapped: reads the statistics, asks AniList, picks the song and
//! downloads the pictures. It's only saved when nothing is missing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use super::anilist::data::AniList;
use super::anilist::fetch::{self, Who};
use super::anilist::{Asker, Problem, WAITS};
use super::build::{self, Inputs};
use super::dates::{midnight, Dates, Zone};
use super::file::{Finished, Place};
use super::images::{self, File};
use super::opening::{self, Missing};
use super::year;
use crate::date::Day;
use crate::settings;
use crate::stats::vault::Vault;
use crate::stats::{self, Moment};
use crate::windows::clock;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

#[derive(Debug, PartialEq)]
pub enum Failed {
    /// There's no AniList account, and Koushin saw nothing this year.
    Nothing,
    /// Only the song isn't there.
    Song(Missing),
    AniList(Problem),
    Other(String),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failed::Nothing => f.write_str("nothing to show (no AniList account and no Koushin statistics this year)"),
            Failed::Song(e) => write!(f, "opening: {}", e.why),
            Failed::AniList(e) => e.fmt(f),
            Failed::Other(e) => f.write_str(e),
        }
    }
}

impl From<Problem> for Failed {
    fn from(problem: Problem) -> Failed {
        Failed::AniList(problem)
    }
}

pub struct Maker {
    pub dates: Dates,
    pub folder: PathBuf,
    pub vault: Vault,
    /// How long it can wait for the song, in seconds.
    pub patience: i64,
}

impl Maker {
    pub fn place(&self) -> Place<'_> {
        Place {
            folder: &self.folder,
            year: self.dates.year,
        }
    }

    /// Also says how often AniList was asked.
    pub fn make(&self) -> (u32, Result<(), Failed>) {
        let mut ask = Asker::new();
        let result = self.with(&mut ask);
        (ask.asked, result)
    }

    fn with(&self, ask: &mut Asker) -> Result<(), Failed> {
        let events = stats::read(&self.vault).map_err(|e| Failed::Other(format!("reading statistics: {e}")))?;
        let koushin = year::count(&events, self.dates.window());
        drop(events);
        let account = settings::get();
        let id = u32::try_from(account.user_id).unwrap_or(0);
        let token = account.access_token.trim();
        let who = (!token.is_empty() && id > 0).then_some(Who::Me { token, id });
        let now = Moment::now().time;
        let place = self.place();
        opening::again(&place, now / 1000, self.patience).map_err(Failed::Song)?;
        if who.is_none() && koushin.viewings == 0 {
            return Err(Failed::Nothing);
        }
        let mut inputs = Inputs {
            koushin,
            ..Inputs::new(self.dates, now, clock::zone)
        };
        fill(ask, who.as_ref(), &mut inputs)?;
        opening::prepare(&place, &mut inputs, self.patience).map_err(Failed::Song)?;
        let finished = finish(&inputs)?;
        place.save(&self.vault, &finished).map_err(|e| Failed::Other(e.to_string()))
    }
}

/// Everything that AniList knows about the year.
pub fn fill(ask: &mut Asker, who: Option<&Who>, from: &mut Inputs) -> Result<(), Problem> {
    let first = from.dates.window().first();
    let cutoff = from.dates.cutoff;
    let utc: Zone = |_| 0;
    if let Some(who) = who {
        // A bit more, because the time could have been another one there.
        // What doesn't belong to the year is left out later.
        let start = midnight(first, from.zone) - 14 * HOUR;
        let lists = fetch::lists(ask, who, start, midnight(cutoff, from.zone) + 14 * HOUR)?;
        from.anilist = Some(lists);
        let ids = build::shows_for_credits(from);
        let aired = build::shows_that_aired(from, &ids);
        let (start, end) = (midnight(Day(first.0 - 8), utc), midnight(cutoff, utc) + DAY);
        if let Some(about) = &mut from.anilist {
            fetch::more(ask, Some(who), about, &ids, &aired, start, end)?;
        }
    }
    let missing = not_on_list(from);
    from.others = if missing.is_empty() {
        HashMap::new()
    } else {
        fetch::shows(ask, &missing)?
    };
    Ok(())
}

/// The shows that Koushin saw, but that AniList didn't say anything about.
fn not_on_list(from: &Inputs) -> Vec<u32> {
    let list = |al: &AniList| al.anime.iter().map(|e| e.media.id).collect::<HashSet<_>>();
    let mut known = from.anilist.as_ref().map(list).unwrap_or_default();
    let shows = from.koushin.shows.iter().map(|s| s.id);
    let openings = from.koushin.openings.iter().map(|o| o.show);
    let new = shows.chain(openings).filter(|id| *id > 0 && known.insert(*id));
    new.take(100).collect()
}

/// Makes the pages and gets their pictures. One that doesn't exist is left
/// out, and the page draws something else there.
pub fn finish(from: &Inputs) -> Result<Finished, Failed> {
    let (doc, addresses) = build::build(from);
    let doc = serde_json::to_value(doc).map_err(|e| Failed::Other(e.to_string()))?;
    let mut pictures = BTreeMap::new();
    for (key, url) in addresses {
        let picture = picture(&url).map_err(|e| Failed::Other(format!("images: {e}")))?;
        pictures.extend(picture.map(|p| (key, p)));
    }
    Ok(Finished {
        doc,
        images: pictures,
        song: None,
    })
}

fn picture(url: &str) -> std::io::Result<Option<File>> {
    let mut waits = WAITS[..3].iter().copied();
    loop {
        let problem = match images::download(url) {
            Ok(picture) => return Ok(picture),
            Err(e) => e,
        };
        let wait: Option<Duration> = waits.next();
        thread::sleep(wait.ok_or(problem)?);
    }
}
