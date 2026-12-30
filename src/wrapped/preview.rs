//! `--wrapped-preview`, to work on the pages without a real Wrapped:
//!
//! - `anilist-2026`, `no-anilist-2026`, `almost-empty-2026` and `rich-2027`
//!   are made up (see tests/wrapped). They have no pictures.
//! - `@name` is someone's public list on AniList.
//! - `file.json` has what the pages show.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::anilist::data::{AniList, Media};
use super::anilist::fetch::Who;
use super::anilist::Asker;
use super::build::{build, Inputs};
use super::dates::{self, Dates};
use super::file::{Finished, Place};
use super::opening::{self, Chosen};
use super::year::Year;
use super::{make, trial};
use crate::log;
use crate::stats::Moment;
use crate::windows::{clock, message};

pub fn show(name: &str) {
    let shown = find(name).and_then(|finished| trial::show(finished).map_err(|e| e.to_string()));
    if let Err(e) = shown {
        log::write(&format!("wrapped preview: {e}"));
        message::error("Koushin Wrapped preview", &e);
    }
}

fn find(name: &str) -> Result<Finished, String> {
    if let Some(name) = name.strip_prefix('@') {
        return someone(name);
    }
    let doc = if name.to_lowercase().ends_with(".json") {
        let text = fs::read(name).map_err(|e| e.to_string())?;
        serde_json::from_slice(&text).map_err(|e| e.to_string())?
    } else {
        let (inputs, _) = made_up(name).ok_or_else(|| {
            format!(
                "unknown preview {name:?} (try anilist-2026, no-anilist-2026, almost-empty-2026, rich-2027, @user \
                 or a .json file)"
            )
        })?;
        serde_json::to_value(build(&inputs).0).map_err(|e| e.to_string())?
    };
    Ok(Finished {
        doc,
        images: BTreeMap::new(),
        song: None,
    })
}

/// A year from tests/wrapped, and what 0.4 made of it.
pub fn made_up(name: &str) -> Option<(Inputs, Value)> {
    #[derive(Deserialize)]
    struct MadeUp {
        year: i64,
        now: i64,
        koushin: Year,
        anilist: Option<AniList>,
        others: Vec<Media>,
        opening: Option<Chosen>,
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/wrapped");
    let text = fs::read(folder.join(format!("{name}.json"))).ok()?;
    let want: Value = serde_json::from_slice(&text).ok()?;
    let from = MadeUp::deserialize(&want).unwrap_or_else(|e| panic!("{name}: {e}"));
    let inputs = Inputs {
        koushin: from.koushin,
        anilist: from.anilist,
        others: from.others.into_iter().map(|m| (m.id, m)).collect(),
        opening: from.opening,
        ..Inputs::new(Dates::of(from.year), from.now, |_| 0)
    };
    Some((inputs, want))
}

/// Nothing is saved.
fn someone(name: &str) -> Result<Finished, String> {
    let now = Moment::now().time;
    let dates = dates::current().unwrap_or_else(dates::until_today);
    let mut inputs = Inputs::new(dates, now, clock::zone);
    let mut ask = Asker::new();
    make::fill(&mut ask, Some(&Who::Someone(name)), &mut inputs).map_err(|e| e.to_string())?;
    log::write(&format!("wrapped preview: {} AniList requests", ask.asked));
    let folder: PathBuf = env::temp_dir().join("koushin-wrapped-preview");
    let place = Place {
        folder: &folder,
        year: dates.year,
    };
    let song = opening::prepare(&place, &mut inputs, 0).map(|()| place.load_song());
    let _ = fs::remove_dir_all(&folder);
    let song = song.map_err(|e| e.why)?;
    let finished = make::finish(&inputs).map_err(|e| e.to_string())?;
    Ok(Finished { song, ..finished })
}
