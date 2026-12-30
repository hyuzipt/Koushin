//! Shows a finished Wrapped in the browser. The server only runs while the
//! page is open, and only gives something to someone with the right token.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use super::file::Finished;
use super::images::File;
use crate::stats;
use crate::text::decode;
use crate::web::{Request, Response, Server, FORBIDDEN, NOT_FOUND};
use crate::windows::secret;

/// The browser could crash before it says that the page is closed. Then the
/// server stops when nothing was asked for this long.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// After the page was closed. It could only be loading again.
const CLOSED: Duration = if cfg!(test) {
    Duration::from_millis(150)
} else {
    Duration::from_secs(10)
};

/// The page can't load anything from the internet, or send something there.
const RULES: &str = "Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; media-src blob:; connect-src 'self'; font-src 'self'; \
    base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n";

/// What the page tells about itself, and what the statistics call it.
const EVENTS: [(&str, &str); 6] = [
    ("start", "wrapped.start"),
    ("finished", "wrapped.finished"),
    ("save", "wrapped.save"),
    ("save-square", "wrapped.save-square"),
    ("save-gif", "wrapped.save-gif"),
    ("replay", "wrapped.replay"),
];

macro_rules! web {
    ($file:literal) => {
        include_bytes!(concat!("../../web/wrapped/", $file))
    };
}

/// The pages are different every year. A year without its own has the newest
/// ones before it, and these are for 2026 and later.
fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    const SCRIPT: &str = "text/javascript; charset=utf-8";
    Some(match path {
        "/" => ("text/html; charset=utf-8", web!("2026/index.html")),
        "/assets/2026/pages.js" => (SCRIPT, web!("2026/pages.js")),
        "/assets/2026/wrapped.css" => ("text/css; charset=utf-8", web!("2026/wrapped.css")),
        "/assets/core/player.js" => (SCRIPT, web!("core/player.js")),
        "/assets/core/gif.js" => (SCRIPT, web!("core/gif.js")),
        _ => return None,
    })
}

pub struct Page {
    pub url: String,
    /// How long the server should still wait.
    wait: Sender<Duration>,
}

impl Page {
    /// Starts a server for it, and calls `closed` when it stops.
    pub fn open(finished: Finished, closed: impl FnOnce() + Send + 'static) -> io::Result<Page> {
        let token = secret();
        let (wait, waits) = mpsc::channel();
        let site = Site {
            doc: finished.doc.to_string().into_bytes(),
            pictures: finished.images.into_iter().collect(),
            song: finished.song,
            token: token.clone(),
            newest: Mutex::default(),
            wait: wait.clone(),
        };
        let server = Server::start("127.0.0.1:0", move |r| site.answer(r).with(RULES))?;
        let url = format!("http://{}/#t={token}", server.address);
        thread::spawn(move || {
            let mut left = IDLE;
            while let Ok(time) = waits.recv_timeout(left) {
                left = time;
            }
            closed();
            drop(server);
        });
        Ok(Page { url, wait })
    }

    /// It's needed again.
    pub fn keep(&self) {
        let _ = self.wait.send(IDLE);
    }
}

struct Site {
    doc: Vec<u8>,
    pictures: HashMap<String, File>,
    song: Option<File>,
    token: String,
    /// Which time the page was loaded the last time. When it loads again, the
    /// old one could still say that it's closed.
    newest: Mutex<String>,
    wait: Sender<Duration>,
}

impl Site {
    fn answer(&self, r: &Request) -> Response {
        let _ = self.wait.send(IDLE);
        if let Some((kind, file)) = asset(&r.path) {
            return Response::file(kind, file.to_vec());
        }
        if r.path == "/api/event" {
            return self.event(r);
        }
        let Some(what) = r.path.strip_prefix("/api/") else {
            return Response::error(NOT_FOUND, "not found");
        };
        if r.header("x-koushin-token") != self.token {
            return Response::error(FORBIDDEN, "forbidden");
        }
        if what == "data" {
            *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = r.header("x-koushin-page").into();
            return Response::file("application/json", self.doc.clone());
        }
        let file = match what.strip_prefix("img/") {
            Some(key) => self.pictures.get(&decode(key)),
            None => self.song.as_ref().filter(|_| what == "opening"),
        };
        match file {
            Some(file) => Response::file(file.kind.clone(), file.data.clone()),
            None => Response::error(NOT_FOUND, "not found"),
        }
    }

    fn event(&self, r: &Request) -> Response {
        /// A page that closes can't send headers anymore, so then the token
        /// is in here.
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Event {
            name: String,
            #[serde(rename = "t")]
            token: String,
            page: String,
        }
        let event = Some(&r.body).filter(|b| r.method == "POST" && b.len() <= 1024);
        let event: Option<Event> = event.and_then(|b| serde_json::from_slice(b).ok());
        let Some(event) = event else {
            return Response::error(FORBIDDEN, "forbidden");
        };
        let (token, page) = if event.token.is_empty() {
            (r.header("x-koushin-token"), r.header("x-koushin-page"))
        } else {
            (&*event.token, &*event.page)
        };
        if token != self.token {
            return Response::error(FORBIDDEN, "forbidden");
        }
        if event.name == "closed" {
            if *self.newest.lock().unwrap_or_else(PoisonError::into_inner) == page {
                let _ = self.wait.send(CLOSED);
            }
        } else if let Some((_, name)) = EVENTS.iter().find(|(name, _)| *name == event.name) {
            stats::feature(name);
        }
        Response::nothing()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use serde_json::json;

    use super::*;

    /// Sends a request and gives back the whole answer, or nothing if there's
    /// no server.
    fn ask(address: &str, what: &str, headers: &str, body: &str) -> String {
        let Ok(mut server) = TcpStream::connect(address) else {
            return String::new();
        };
        let length = body.len();
        let text = format!("{what} HTTP/1.1\r\nHost: {address}\r\n{headers}Content-Length: {length}\r\n\r\n{body}");
        let mut answer = Vec::new();
        let _ = server.write_all(text.as_bytes());
        let _ = server.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[test]
    fn until_it_is_closed() {
        let file = |kind: &str, data: &[u8]| File {
            kind: kind.into(),
            data: data.into(),
        };
        let finished = Finished {
            doc: json!({"year": 2026}),
            images: BTreeMap::from([("a1".into(), file("image/png", b"picture"))]),
            song: Some(file("audio/ogg", b"OggS song")),
        };
        let (done, closed) = mpsc::channel();
        let page = Page::open(finished, move || done.send(()).unwrap()).unwrap();
        let (address, token) = page.url.strip_prefix("http://").unwrap().split_once("/#t=").unwrap();
        let headers = |page: &str| format!("X-Koushin-Token: {token}\r\nX-Koushin-Page: {page}\r\n");
        let get = |path: &str| ask(address, &format!("GET {path}"), &headers("new"), "");

        for (path, kind, end) in [
            ("/", "text/html; charset=utf-8", "</html>"),
            ("/assets/core/player.js", "text/javascript; charset=utf-8", ""),
            ("/assets/2026/wrapped.css", "text/css; charset=utf-8", ""),
            ("/api/data", "application/json", r#"{"year":2026}"#),
            ("/api/img/a1", "image/png", "picture"),
            ("/api/img/%61%31", "image/png", "picture"),
            ("/api/opening", "audio/ogg", "OggS song"),
        ] {
            let answer = get(path);
            assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{path}: {answer}");
            assert!(answer.contains(&format!("Content-Type: {kind}\r\n")), "{path}");
            assert!(answer.contains("\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; style-src"));
            assert!(answer.trim_end().ends_with(end), "{path}");
        }
        for path in ["/api/img/a2", "/api/nothing", "/assets/core/../2026/pages.js", "/else"] {
            assert!(get(path).starts_with("HTTP/1.1 404"), "{path}");
        }
        for path in ["/api/data", "/api/img/a1", "/api/opening"] {
            assert!(
                ask(address, &format!("GET {path}"), "", "").starts_with("HTTP/1.1 403"),
                "{path}"
            );
        }

        let event = |headers: &str, body: &str| ask(address, "POST /api/event", headers, body);
        assert!(event("", r#"{"name":"closed","t":"wrong","page":"new"}"#).starts_with("HTTP/1.1 403"));
        assert!(event(&headers("new"), r#"{"name":"start"}"#).starts_with("HTTP/1.1 204"));
        // It was loaded again, and the old one closes only now.
        assert!(event(&headers("old"), r#"{"name":"closed"}"#).starts_with("HTTP/1.1 204"));
        assert!(closed.recv_timeout(CLOSED * 3).is_err());

        let body = json!({"name": "closed", "t": token, "page": "new"}).to_string();
        assert!(event("", &body).starts_with("HTTP/1.1 204"));
        closed.recv_timeout(Duration::from_secs(3)).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(get("/api/data"), "");
    }
}
