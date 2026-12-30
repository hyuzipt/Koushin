//! Signing in to AniList: the browser goes to AniList, and comes back to a
//! page here with a token.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::{Response, Server, BAD, NOT_FOUND, OK};
use crate::config::{self, ANILIST_APP_ID};
use crate::discord::Discord;
use crate::stats::{self, AniList};
use crate::windows::browser;
use crate::{anilist, log, settings};

pub const PAGE: &str = include_str!("../../web/login.html");

enum Answer {
    Token(String),
    Failed(String),
    Cancelled,
}

/// The sign-in that's going on, and its number.
struct Now {
    count: u64,
    waiting: Option<Sender<Answer>>,
}

static NOW: Mutex<Now> = Mutex::new(Now { count: 0, waiting: None });

fn now() -> MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn waiting() -> bool {
    now().waiting.is_some()
}

/// Signs in or out, or cancels it.
pub fn click(discord: &Discord) {
    let mut now = now();
    if let Some(waiting) = now.waiting.take() {
        let _ = waiting.send(Answer::Cancelled);
        return;
    }
    if settings::token().is_some() {
        drop(now);
        account_changed(stats::event::SIGNED_OUT);
        settings::change(|s| {
            (s.access_token, s.username, s.user_id) = Default::default();
            s.show_ani_profile = false;
        });
        discord.refresh();
        return;
    }
    let (send, answer) = mpsc::channel();
    now.count += 1;
    now.waiting = Some(send.clone());
    let (count, discord) = (now.count, discord.clone());
    thread::spawn(move || {
        let result = sign_in(send, &answer);
        let mut now = self::now();
        // Someone could have cancelled and clicked again by now.
        if now.count == count {
            now.waiting = None;
        }
        drop(now);
        match result {
            Ok(()) => {
                account_changed(stats::event::SIGNED_IN);
                discord.refresh();
            }
            Err(e) => log::write(&format!("AniList: sign-in: {e}")),
        }
    });
}

fn account_changed(what: &'static str) {
    let user = settings::get().user_id;
    stats::anilist(
        what,
        AniList {
            user,
            ..AniList::default()
        },
    );
}

fn sign_in(send: Sender<Answer>, answer: &mpsc::Receiver<Answer>) -> Result<(), String> {
    let address = config::sign_in_address();
    let send = Mutex::new(send);
    let serve = move |r: &super::Request| match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/callback") => Response::page(super::page(PAGE)),
        ("POST", "/submit") => {
            let (status, result) = submitted(r);
            let _ = send.lock().unwrap_or_else(PoisonError::into_inner).send(result);
            Response::json(status, &json!({"ok": status == OK}))
        }
        _ => Response::error(NOT_FOUND, "not found"),
    };
    let server = Server::start(&address, serve).map_err(|e| format!("can't wait on {address}: {e}"))?;
    browser::open(&format!(
        "https://anilist.co/api/v2/oauth/authorize?client_id={ANILIST_APP_ID}&response_type=token"
    ));
    let result = answer.recv_timeout(Duration::from_secs(120));
    drop(server);
    let token = match result {
        Ok(Answer::Token(token)) => token,
        Ok(Answer::Failed(why)) => return Err(why),
        Ok(Answer::Cancelled) => return Err("cancelled".into()),
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Err("nobody signed in".into()),
    };
    let (name, id) = anilist::viewer(&token).map_err(|e| e.to_string())?;
    if matches!(answer.try_recv(), Ok(Answer::Cancelled)) {
        return Err("cancelled".into());
    }
    settings::change(|s| {
        (s.access_token, s.username, s.user_id) = (token, name, id);
        s.show_ani_profile = true;
    });
    Ok(())
}

/// What the page found in its address.
fn submitted(r: &super::Request) -> (&'static str, Answer) {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Body {
        token: String,
        error: String,
    }
    let Ok(body) = serde_json::from_slice::<Body>(&r.body) else {
        return (BAD, Answer::Failed("the page sent something else".into()));
    };
    let token = body.token.trim();
    // It goes in a header, so it can't have line breaks.
    let fine = !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic());
    if !body.error.is_empty() {
        let why: String = body.error.chars().filter(|c| !c.is_control()).take(200).collect();
        (BAD, Answer::Failed(format!("AniList said: {why}")))
    } else if fine {
        (OK, Answer::Token(token.into()))
    } else {
        (BAD, Answer::Failed("there was no token".into()))
    }
}

/// Finds out if the user has a new name.
pub fn refresh(discord: &Discord) {
    let Some(token) = settings::token() else { return };
    let discord = discord.clone();
    thread::spawn(move || match anilist::viewer(&token) {
        Ok((name, id)) => {
            let s = settings::get();
            let same_user = s.access_token.trim() == token;
            if same_user && (&s.username, s.user_id) != (&name, id) {
                settings::change(|s| (s.username, s.user_id) = (name, id));
                discord.refresh();
            }
        }
        Err(e) => log::write(&format!("AniList: the account: {e}")),
    });
}
