//! AniList: finding the anime or manga, and the user's list.

mod account;
mod manga;
mod media;
mod search;
mod seasons;
pub mod title;

pub use account::{rewatching, save_progress, viewer};
pub use manga::{find_manga, Manga};
pub use media::Anime;
pub use search::{by_id, find, find_all};
pub use seasons::Seasons;

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fmt, io};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::config;
use crate::stats::{self, AniList};
use crate::windows::http::{self, Response};

pub enum Error {
    /// AniList takes about 90 requests a minute, sometimes fewer.
    // bro let me innnnnnn
    TooMany,
    Missing,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::TooMany => f.write_str("too many requests"),
            Error::Missing => f.write_str("not on AniList"),
            Error::Other(what) => f.write_str(what),
        }
    }
}

impl Error {
    pub fn short(&self) -> String {
        match self {
            Error::TooMany => "rate-limited".into(),
            Error::Missing => "no match".into(),
            Error::Other(what) => stats::short(what),
        }
    }
}

type Post = fn(&str, &[u8], &[(&str, &str)]) -> io::Result<Response>;

/// Set when AniList rate limits us. No requests until then.
static PAUSED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// How long AniList can't be asked. Mostly 0.
pub fn pause_left() -> Duration {
    let until = *PAUSED_UNTIL.lock().unwrap_or_else(PoisonError::into_inner);
    until.map_or(Duration::ZERO, |u| u.saturating_duration_since(Instant::now()))
}

fn pause(time: Duration) {
    if pause_left().is_zero() && !time.is_zero() {
        let waited = time.as_secs_f64();
        stats::anilist(
            stats::event::TOO_MANY,
            AniList {
                waited,
                ..AniList::default()
            },
        );
    }
    let mut until = PAUSED_UNTIL.lock().unwrap_or_else(PoisonError::into_inner);
    // An hour is far more than AniList ever asks for.
    *until = (*until).max(Instant::now().checked_add(time.min(Duration::from_secs(3600))));
}

/// Tries once more, in case the internet was away for a moment.
fn again<T>(ask: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    match ask() {
        Err(Error::Other(_)) => ask(),
        other => other,
    }
}

/// Sends a GraphQL query, unless we're rate limited. `token` is only needed
/// for the user's own account.
fn send(token: Option<&str>, query: &str, variables: Value, how: Post) -> Result<Response, Error> {
    if !pause_left().is_zero() {
        return Err(Error::TooMany);
    }
    let body = json!({"query": query, "variables": variables}).to_string();
    let login = token.map(|t| format!("Bearer {t}"));
    let headers: Vec<_> = login.iter().map(|l| ("Authorization", l.as_str())).collect();
    let answer = how(&config::anilist_url(), body.as_bytes(), &headers).map_err(|e| Error::Other(e.to_string()))?;
    let number = |name| answer.header(name).and_then(|v| v.parse::<u64>().ok());
    if answer.status == 429 {
        pause(Duration::from_secs(number("Retry-After").filter(|s| *s > 0).unwrap_or(60)));
        return Err(Error::TooMany);
    }
    if number("X-RateLimit-Remaining") == Some(0) {
        // This answer still counts, the next one wouldn't.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        pause(Duration::from_secs(number("X-RateLimit-Reset").unwrap_or(0)).saturating_sub(now));
    }
    Ok(answer)
}

/// For Wrapped, which asks for whole lists and can wait: the answer the way
/// it is.
pub fn send_big(token: Option<&str>, query: &str, variables: Value) -> Result<Response, Error> {
    send(token, query, variables, http::post_big)
}

/// For when the rate limit error is inside the answer instead of the status.
pub fn rest() {
    pause(Duration::from_secs(60));
}

/// Asks AniList something and gives back its `data`.
fn ask<T: DeserializeOwned>(token: Option<&str>, query: &str, variables: Value) -> Result<T, Error> {
    #[derive(Deserialize)]
    struct Answer<T> {
        data: T,
    }
    let answer = send(token, query, variables, http::post_json)?;
    if answer.status == 404 {
        return Err(Error::Missing);
    }
    if answer.status != 200 {
        let start = String::from_utf8_lossy(&answer.body[..answer.body.len().min(300)]).into_owned();
        return Err(Error::Other(format!("AniList answered {}: {}", answer.status, start.trim())));
    }
    let answer: Answer<T> = serde_json::from_slice(&answer.body).map_err(|e| Error::Other(e.to_string()))?;
    Ok(answer.data)
}
