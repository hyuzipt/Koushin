//! "Select correct anime…": a page to search AniList and pick the right one.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use super::{Request, Response, Server, BAD, FORBIDDEN, NOT_FOUND, OK};
use crate::anilist::{self, Anime, Error};
use crate::player::{Player, Playing};
use crate::stats::{self, AniList};
use crate::windows::{browser, secret};
use crate::{log, picks};

pub const PAGE: &str = include_str!("../../web/selector.html");

const TOO_MANY: &str = "429 Too Many Requests";

enum News {
    Used,
    Picked,
}

/// Opens the page for what's playing now.
pub fn open(player: &Player) {
    let Some(playing) = player.playing() else { return };
    stats::feature("select-anime");
    let (send, news) = mpsc::channel();
    let page = Page {
        playing,
        player: player.clone(),
        secret: secret(),
        found: Mutex::default(),
        news: Mutex::new(send),
    };
    let secret = page.secret.clone();
    let server = match Server::start("127.0.0.1:0", move |r| page.answer(r)) {
        Ok(server) => server,
        Err(e) => return log::write(&format!("select anime: {e}")),
    };
    // What's behind the "#" stays in the browser, so nobody else sees it.
    browser::open(&format!("http://{}/#t={secret}", server.address));
    thread::spawn(move || {
        const UNUSED: Duration = Duration::from_secs(10 * 60);
        loop {
            match news.recv_timeout(UNUSED) {
                Ok(News::Used) => {}
                // The page still has to show that it worked.
                Ok(News::Picked) => return thread::sleep(Duration::from_secs(5)),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        drop(server);
    });
}

struct Page {
    playing: Playing,
    player: Player,
    /// Only the page that was opened knows it.
    secret: String,
    /// Earlier searches, in small letters.
    found: Mutex<HashMap<String, Value>>,
    news: Mutex<mpsc::Sender<News>>,
}

impl Page {
    fn answer(&self, r: &Request) -> Response {
        if r.path == "/" {
            self.tell(News::Used);
            return Response::page(super::page(PAGE));
        }
        if r.header("x-koushin-token") != self.secret {
            return Response::error(FORBIDDEN, "forbidden");
        }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/context") => {
                let p = &self.playing;
                let current = p
                    .anime
                    .as_ref()
                    .map(|a| json!({"id": a.id, "title": a.title, "cover": a.cover}));
                Response::json(OK, &json!({"query": p.title, "file": p.file, "current": current}))
            }
            ("GET", "/api/search") => {
                self.tell(News::Used);
                self.search(r.value("q").trim())
            }
            ("POST", "/api/select") => self.select(r),
            _ => Response::error(NOT_FOUND, "not found"),
        }
    }

    fn tell(&self, news: News) {
        let _ = self.news.lock().unwrap_or_else(PoisonError::into_inner).send(news);
    }

    fn search(&self, text: &str) -> Response {
        if text.chars().count() < 2 {
            return Response::error(BAD, "Type at least 2 characters.");
        }
        let found = || self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let key = text.to_lowercase();
        if let Some(rows) = found().get(&key) {
            return Response::json(OK, &json!({"results": rows}));
        }
        match anilist::find_all(text) {
            Ok(all) => {
                let rows = Value::from_iter(all.iter().map(row));
                found().insert(key, rows.clone());
                Response::json(OK, &json!({"results": rows}))
            }
            Err(Error::TooMany) => {
                let wait = anilist::pause_left().as_secs_f64().ceil().max(1.0) as u64;
                Response::json(TOO_MANY, &json!({"error": "AniList rate limit reached.", "retryAfter": wait}))
            }
            Err(e) => {
                log::write(&format!("select anime: {e}"));
                Response::error("502 Bad Gateway", "Could not reach AniList. Try again in a moment.")
            }
        }
    }

    fn select(&self, r: &Request) -> Response {
        #[derive(Deserialize)]
        struct Body {
            id: u32,
        }
        let id = serde_json::from_slice::<Body>(&r.body).map_or(0, |b| b.id);
        if id == 0 {
            return Response::error(BAD, "invalid id");
        }
        let what = AniList {
            id,
            before: self.playing.anime.as_ref().map_or(0, |a| a.id),
            title: self.playing.title.clone(),
            ..AniList::default()
        };
        stats::anilist(stats::event::PICKED, what);
        picks::set(&self.playing.key, id);
        self.player.picked(&self.playing.key);
        self.tell(News::Picked);
        Response::json(OK, &json!({"ok": true}))
    }
}

fn row(a: &Anime) -> Value {
    json!({
        "id": a.id,
        "title": a.title,
        "altTitle": a.other_title,
        "year": a.year,
        "format": a.format,
        "episodes": a.episodes,
        "cover": a.small_cover,
    })
}
