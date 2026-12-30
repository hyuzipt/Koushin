//! The user's own list on AniList. Everything here needs their token.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::de::IgnoredAny;
use serde::Deserialize;
use serde_json::json;

use super::{again, ask, Error};
use crate::settings;

pub fn viewer(token: &str) -> Result<(String, i64), Error> {
    #[derive(Deserialize)]
    struct Found {
        #[serde(rename = "Viewer")]
        viewer: Viewer,
    }
    #[derive(Deserialize)]
    struct Viewer {
        id: i64,
        name: String,
    }
    let found: Found = again(|| ask(Some(token), "query { Viewer { id name } }", json!({})))?;
    Ok((found.viewer.name, found.viewer.id))
}

/// Where an anime is on the list.
#[derive(Deserialize, Default)]
struct Entry {
    /// "CURRENT", "COMPLETED", ...
    status: Option<String>,
    progress: Option<u32>,
}

/// Empty if it's not on the list.
fn entry(token: &str, id: u32) -> Result<Entry, Error> {
    #[derive(Deserialize)]
    struct Found {
        #[serde(rename = "Media")]
        media: Media,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Media {
        media_list_entry: Option<Entry>,
    }
    let query = "query($id: Int) { Media(id: $id, type: ANIME) { mediaListEntry { status progress } } }";
    let found: Found = again(|| ask(Some(token), query, json!({"id": id})))?;
    Ok(found.media.media_list_entry.unwrap_or_default())
}

/// The last answer, for the next episode.
struct Known {
    token: String,
    id: u32,
    rewatching: bool,
    at: Instant,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn remember(token: String, id: u32, status: Option<&str>) -> bool {
    let rewatching = matches!(status, Some("COMPLETED" | "REPEATING"));
    *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Known {
        token,
        id,
        rewatching,
        at: Instant::now(),
    });
    rewatching
}

/// Whether the user has already seen it. `false` when that's not known.
pub fn rewatching(id: u32) -> bool {
    const FRESH: Duration = Duration::from_secs(15 * 60);
    let Some(token) = settings::token() else { return false };
    if let Some(k) = &*KNOWN.lock().unwrap_or_else(PoisonError::into_inner) {
        if k.id == id && k.token == token && k.at.elapsed() < FRESH {
            return k.rewatching;
        }
    }
    match entry(&token, id) {
        Ok(entry) => remember(token, id, entry.status.as_deref()),
        Err(_) => false,
    }
}

pub struct Saved {
    /// Empty if it wasn't on it.
    pub status_before: String,
    pub progress_before: u32,
    pub status_after: &'static str,
}

pub fn save_progress(token: &str, id: u32, episode: u32, total: Option<u32>) -> Result<Saved, Error> {
    let episode = episode.min(total.unwrap_or(episode));
    // Without knowing what's there, a finished show could become a new one.
    let before = entry(token, id)?;
    let status = if total == Some(episode) {
        "COMPLETED"
    } else if matches!(before.status.as_deref(), Some("COMPLETED" | "REPEATING")) {
        "REPEATING"
    } else {
        "CURRENT"
    };
    let query = "mutation($id: Int, $progress: Int, $status: MediaListStatus) {
        SaveMediaListEntry(mediaId: $id, progress: $progress, status: $status) { id }
    }";
    let values = json!({"id": id, "progress": episode, "status": status});
    ask::<IgnoredAny>(Some(token), query, values)?;
    remember(token.into(), id, Some(status));
    Ok(Saved {
        status_before: before.status.unwrap_or_default(),
        progress_before: before.progress.unwrap_or(0),
        status_after: status,
    })
}
