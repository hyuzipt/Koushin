//! What the user picked with "Select correct anime…", kept in
//! `overrides.json` and used for the whole series.

use std::collections::BTreeMap;
use std::fs;
use std::sync::{LazyLock, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::anilist::title::{clean, plain};
use crate::episodes::File;
use crate::{files, log};

const NAME: &str = "overrides.json";

/// Don't rename, old files use this name.
#[derive(Default, Serialize, Deserialize)]
struct Picks {
    /// "show#y2015#s2" and the id on AniList.
    #[serde(default)]
    by_key: BTreeMap<String, u32>,
}

static PICKS: LazyLock<Mutex<Picks>> = LazyLock::new(|| {
    let text = fs::read(files::path(NAME)).unwrap_or_default();
    Mutex::new(serde_json::from_slice(&text).unwrap_or_default())
});

/// What a file's pick is kept under. Nothing if the name says nothing.
pub fn key(file: &File) -> Option<String> {
    let mut key = clean(&file.title);
    if key.is_empty() {
        return None;
    }
    if let Some(year) = file.year {
        key += &format!("#y{year}");
    }
    if let Some(season) = file.season {
        key += &format!("#s{season}");
    }
    Some(key)
}

pub fn get(key: &str) -> Option<u32> {
    let picks = PICKS.lock().unwrap_or_else(PoisonError::into_inner);
    picks.find(key).filter(|id| *id > 0)
}

pub fn set(key: &str, id: u32) {
    let mut picks = PICKS.lock().unwrap_or_else(PoisonError::into_inner);
    picks.by_key.insert(key.into(), id);
    let saved = serde_json::to_vec_pretty(&*picks).map_err(Into::into);
    if let Err(e) = saved.and_then(|text| files::write(NAME, &text)) {
        log::write(&format!("picks: couldn't be saved: {e}"));
    }
}

impl Picks {
    fn find(&self, key: &str) -> Option<u32> {
        if let Some(id) = self.by_key.get(key) {
            return Some(*id);
        }
        // Older versions read some names a bit differently.
        let (title, year, season) = parts(key);
        let title = Some(plain(title)).filter(|t| !t.is_empty())?;
        let same = |other: &str| {
            let (t, y, s) = parts(other);
            s == season && plain(t) == title && (y == year || y.is_none() || year.is_none())
        };
        self.by_key.iter().find(|(k, _)| same(k)).map(|(_, id)| *id)
    }
}

/// The title, year and season of a key.
fn parts(key: &str) -> (&str, Option<&str>, Option<&str>) {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let cut = |key: &'static str, text| -> (&str, Option<&str>) {
        let text: &str = text;
        match text.rsplit_once(key) {
            Some((rest, n)) if number(n) => (rest, Some(n)),
            _ => (text, None),
        }
    };
    let (rest, season) = cut("#s", key);
    let (title, year) = cut("#y", rest);
    (title, year, season)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_older_versions() {
        let list = [
            ("spy x family#y2022#s2", 1),
            ("re:zero", 2),
            ("saekano#s1", 3),
            ("葬送のフリーレン", 4),
        ];
        let picks = Picks {
            by_key: list.map(|(k, id)| (k.to_string(), id)).into(),
        };
        assert_eq!(picks.find("spy x family#y2022#s2"), Some(1));
        assert_eq!(picks.find("spy x family#s2"), Some(1));
        assert_eq!(picks.find("re zero"), Some(2));
        assert_eq!(picks.find("葬送のフリーレン"), Some(4));
        for other in [
            "spy x family",
            "spy x family#y2023#s2",
            "saekano",
            "saekano#s0",
            "葬送",
            "re zero#s2",
        ] {
            assert_eq!(picks.find(other), None, "{other}");
        }
    }
}
