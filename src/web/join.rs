//! "Join a watch party…": a page to type the code of a room, or to confirm
//! the one from a link.

use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::{Request, Response, Server, BAD, FORBIDDEN, NOT_FOUND, OK};
use crate::party::{self, relay, Status};
use crate::player::Player;
use crate::windows::{browser, secret};
use crate::{log, settings};

pub const PAGE: &str = include_str!("../../web/party.html");

/// Opens the page for a link, or without a code.
pub fn open(player: &Player, link: &str) {
    let code = relay::code(link).unwrap_or_default();
    if code.is_empty() && !link.is_empty() {
        return; // something else
    }
    let (send, joined) = mpsc::channel();
    let page = Page {
        code,
        player: player.clone(),
        secret: secret(),
        joined: Mutex::new(send),
    };
    let secret = page.secret.clone();
    let server = match Server::start("127.0.0.1:0", move |r| page.answer(r)) {
        Ok(server) => server,
        Err(e) => return log::write(&format!("party: join page: {e}")),
    };
    // What's behind the "#" stays in the browser, so nobody else sees it.
    browser::open(&format!("http://{}/#t={secret}", server.address));
    thread::spawn(move || {
        if joined.recv_timeout(Duration::from_secs(10 * 60)).is_ok() {
            thread::sleep(Duration::from_secs(5)); // the page still has to show it
        }
        drop(server);
    });
}

struct Page {
    code: String,
    player: Player,
    /// Only the page that was opened knows it.
    secret: String,
    joined: Mutex<mpsc::Sender<()>>,
}

impl Page {
    fn answer(&self, r: &Request) -> Response {
        if r.path == "/" {
            return Response::page(super::page(PAGE));
        }
        if r.header("x-koushin-token") != self.secret {
            return Response::error(FORBIDDEN, "forbidden");
        }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/context") => {
                let s = settings::get();
                let signed_in = !s.access_token.is_empty();
                let context = json!({
                    "code": self.code,
                    "signedIn": signed_in,
                    "username": s.username,
                    "syncAniList": signed_in && s.party_sync_anilist,
                    "shareAniList": signed_in && s.party_share_anilist,
                    "hosting": matches!(party::status(), Status::Hosting { .. }),
                    "configured": true,
                });
                Response::json(OK, &context)
            }
            ("POST", "/api/join") => self.join(r),
            _ => Response::error(NOT_FOUND, "not found"),
        }
    }

    fn join(&self, r: &Request) -> Response {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            code: String,
            #[serde(default, rename = "syncAniList")]
            save: bool,
            #[serde(rename = "shareAniList")]
            share: Option<bool>,
        }
        let Ok(body) = serde_json::from_slice::<Body>(&r.body) else {
            return Response::error(BAD, "Invalid request.");
        };
        // The boxes can't be used without an account, so they say nothing.
        let s = settings::get();
        let signed_in = !s.access_token.is_empty();
        let share = body.share.filter(|_| signed_in).unwrap_or(s.party_share_anilist);
        match party::join(&self.player, &body.code, body.save && signed_in, share) {
            Ok(()) => {
                let _ = self.joined.lock().unwrap_or_else(PoisonError::into_inner).send(());
                Response::json(OK, &json!({"ok": true}))
            }
            Err(e) => Response::error(OK, &e),
        }
    }
}
