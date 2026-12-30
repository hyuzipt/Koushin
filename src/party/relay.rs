//! How to talk to the relay: a small server that passes on what the host
//! plays to everyone in the same room (see relay/).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config;
use crate::stats::Companion;
use crate::windows::http::{self, Response};
use crate::windows::socket::{Connected, Socket};

/// empty = nothing playing
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub anime: String,
    #[serde(rename = "ep")]
    pub episode: String,
    /// 0 if AniList doesn't have it.
    #[serde(rename = "aniId")]
    pub id: u32,
    /// 0 if it's not known.
    pub total: u32,
    pub cover: String,
    pub paused: bool,
    #[serde(rename = "pos")]
    pub position: f64,
    #[serde(rename = "dur")]
    pub duration: f64,
    pub ready: bool,
}

impl State {
    pub fn is_playing_something(&self) -> bool {
        self.ready && !self.anime.trim().is_empty()
    }
}

/// The host saw enough of an episode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    #[serde(rename = "aniId")]
    pub id: u32,
    pub episode: u32,
    /// 0 if it's not known.
    #[serde(rename = "totalEps", default)]
    pub total: u32,
}

pub enum Error {
    /// The room is gone, or doesn't let us in. Trying again won't help.
    Ended(String),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Error::Ended(what) | Error::Other(what)) = self;
        f.write_str(what)
    }
}

fn not_reached(e: impl fmt::Display) -> Error {
    Error::Other(format!("couldn't reach the watch party server: {e}"))
}

/// The relay says what's wrong in its answer.
fn refused(answer: &Response) -> Error {
    let body: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
    let what = body["error"].as_str().map(str::trim).filter(|e| !e.is_empty());
    let what = what.map_or_else(|| format!("relay returned HTTP {}", answer.status), String::from);
    match answer.status {
        403 | 404 => Error::Ended(what),
        _ => Error::Other(what),
    }
}

#[derive(Clone)]
pub struct Room {
    pub code: String,
    /// Only the host has it.
    pub secret: Option<String>,
    /// The name and number on AniList, for those who share it.
    pub me: Option<(i64, String)>,
}

impl Room {
    /// A new room, as its host.
    pub fn new(me: Option<(i64, String)>) -> Result<Room, Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Made {
            code: String,
            host_token: String,
        }
        let answer = http::post(&(config::relay_url() + "/api/rooms")).map_err(not_reached)?;
        if answer.status != 201 {
            return Err(refused(&answer));
        }
        let made: Option<Made> = serde_json::from_slice(&answer.body).ok();
        // It goes in a header, so it can't have line breaks.
        let fine = |m: &Made| !m.host_token.is_empty() && m.host_token.bytes().all(|b| b.is_ascii_graphic());
        let made = made.filter(fine).and_then(|m| Some((code(&m.code)?, m.host_token)));
        let (code, secret) = made.ok_or(Error::Other("the watch party server sent an invalid room".into()))?;
        Ok(Room {
            code,
            secret: Some(secret),
            me,
        })
    }

    pub fn connect(&self) -> Result<Socket, Error> {
        let role = if self.secret.is_some() { "host" } else { "viewer" };
        let url = format!("{}/api/rooms/{}/ws?role={role}", config::relay_url(), self.code);
        let login = self.secret.as_ref().map(|s| format!("Bearer {s}"));
        let headers: Vec<_> = login.iter().map(|l| ("Authorization", l.as_str())).collect();
        match Socket::open(&url, &headers).map_err(not_reached)? {
            Connected::Yes(socket) => Ok(socket),
            Connected::No(answer) => Err(refused(&answer)),
        }
    }

    /// Says who we are. The relay forgets it with every connection.
    pub fn introduction(&self) -> Option<String> {
        let (id, name) = self.me.as_ref()?;
        Some(message("me", json!({"id": id, "name": name})))
    }

    /// Opens Koushin for whoever gets it.
    pub fn invite(&self) -> String {
        format!("{}/join/{}", config::relay_url(), self.code)
    }
}

pub fn message(kind: &str, data: impl Serialize) -> String {
    json!({"t": kind, "d": data}).to_string()
}

#[derive(Debug, PartialEq)]
pub enum News {
    /// The first message for a viewer.
    HelloViewer {
        host_here: bool,
        state: State,
    },
    /// How many are watching. Also the first message for a host.
    Viewers(u32),
    HostHere(bool),
    /// Everyone who shares their AniList account.
    People(Vec<Companion>),
    State(State),
    Enough(Episode),
    Ended,
}

impl News {
    pub fn read(text: &str) -> Option<News> {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Message {
            t: String,
            d: Value,
            role: String,
            viewers: u32,
            online: bool,
            host_online: bool,
            state: Value,
        }
        let m: Message = serde_json::from_str(text).ok()?;
        let state = |v: Value| {
            if v.is_null() {
                return Some(State::default());
            }
            serde_json::from_value(v).ok()
        };
        Some(match m.t.as_str() {
            "hello" if m.role == "viewer" => News::HelloViewer {
                host_here: m.host_online,
                state: state(m.state).unwrap_or_default(),
            },
            "hello" | "count" => News::Viewers(m.viewers),
            "host" => News::HostHere(m.online),
            "people" => News::People(serde_json::from_value(m.d).ok()?),
            "state" => News::State(state(m.d)?),
            "sync" => News::Enough(serde_json::from_value(m.d).ok()?),
            "ended" => News::Ended,
            _ => return None,
        })
    }
}

/// Reads a room code, typed in any way or as a part of a link. Gives it back
/// like "TKDE-4829".
pub fn code(text: &str) -> Option<String> {
    // Without 0/O and 1/I/L, which look the same.
    const LETTERS: &str = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let text = text.trim().split(['?', '#']).next()?.trim_end_matches('/');
    let last = text.rsplit('/').next()?.to_uppercase();
    let code: String = last.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
    let fine = code.len() == 8 && code.chars().all(|c| LETTERS.contains(c));
    fine.then(|| format!("{}-{}", &code[..4], &code[4..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        for text in [
            "TKDE-4829",
            "tkde4829",
            " tkde 4829 ",
            "https://koushin-relay.example.dev/join/TKDE-4829",
            "https://koushin-relay.example.dev/join/TKDE-4829/?x=1#y",
            "koushin://join/TKDE-4829",
            "koushin://join/TKDE-4829/",
        ] {
            assert_eq!(code(text).as_deref(), Some("TKDE-4829"), "{text}");
        }
        for text in [
            "",
            "TKDE-482",
            "TKDE-48299",
            "TKDE-4820",
            "TKDI-4829",
            "TKDE_4829",
            "\u{e9}KDE482",
            "/",
        ] {
            assert_eq!(code(text), None, "{text}");
        }
    }

    #[test]
    fn news() {
        let state = State {
            anime: "Show".into(),
            episode: "5".into(),
            id: 7,
            total: 24,
            position: 12.5,
            duration: 1400.0,
            ready: true,
            ..State::default()
        };
        // older versions leave out empty fields
        let text = r#"{"anime":"Show","ep":"5","aniId":7,"total":24,"pos":12.5,"dur":1400,"ready":true}"#;
        let read = |t: &str| News::read(t);
        assert_eq!(
            read(&format!(r#"{{"t":"state","d":{text}}}"#)),
            Some(News::State(state.clone()))
        );
        assert_eq!(
            read(&format!(
                r#"{{"t":"hello","role":"viewer","hostOnline":true,"state":{text}}}"#
            )),
            Some(News::HelloViewer {
                host_here: true,
                state: state.clone()
            })
        );
        assert_eq!(read(r#"{"t":"hello","role":"host","viewers":3}"#), Some(News::Viewers(3)));
        assert_eq!(read(r#"{"t":"count","viewers":2}"#), Some(News::Viewers(2)));
        assert_eq!(read(r#"{"t":"host","online":false}"#), Some(News::HostHere(false)));
        assert_eq!(read(r#"{"t":"state","d":null}"#), Some(News::State(State::default())));
        assert_eq!(
            read(r#"{"t":"sync","d":{"aniId":7,"episode":5,"totalEps":24}}"#),
            Some(News::Enough(Episode {
                id: 7,
                episode: 5,
                total: 24
            }))
        );
        let ivan = Companion {
            id: 5,
            name: "Ivan".into(),
            host: true,
            ..Companion::default()
        };
        assert_eq!(
            read(r#"{"t":"people","d":[{"id":5,"name":"Ivan","host":true}]}"#),
            Some(News::People(vec![ivan]))
        );
        for other in ["pong", "{}", r#"{"t":"people","d":5}"#, r#"{"t":"state","d":5}"#] {
            assert_eq!(read(other), None, "{other}");
        }
        // And what's sent can be read by everyone.
        assert_eq!(read(&message("state", &state)), Some(News::State(state)));
    }
}
