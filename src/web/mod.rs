//! The small pages Koushin opens in the browser. A server only runs while its
//! page is needed, and only this computer can reach it.

pub mod join;
pub mod pick;
pub mod sign_in;

use std::borrow::Cow;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::base64;
use crate::text::decode;

pub struct Request {
    pub method: String,
    pub path: String,
    query: String,
    /// The names are in small letters.
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
    }

    /// A value from behind the "?".
    pub fn value(&self, name: &str) -> String {
        let mut pairs = self.query.split('&').filter_map(|p| p.split_once('='));
        pairs.find(|(n, _)| *n == name).map(|(_, v)| decode(v)).unwrap_or_default()
    }
}

pub struct Response {
    status: &'static str,
    kind: Cow<'static, str>,
    /// More lines for the head, each with its end.
    more: &'static str,
    body: Vec<u8>,
}

impl Response {
    pub fn page(page: String) -> Response {
        Response::file("text/html; charset=utf-8", page.into_bytes())
    }

    pub fn file(kind: impl Into<Cow<'static, str>>, body: Vec<u8>) -> Response {
        Response {
            status: OK,
            kind: kind.into(),
            more: "",
            body,
        }
    }

    /// The same with more lines in its head.
    pub fn with(self, more: &'static str) -> Response {
        Response { more, ..self }
    }

    pub fn nothing() -> Response {
        Response {
            status: "204 No Content",
            ..Response::file("text/plain", Vec::new())
        }
    }

    pub fn json(status: &'static str, value: &Value) -> Response {
        Response {
            status,
            ..Response::file("application/json", value.to_string().into_bytes())
        }
    }

    pub fn error(status: &'static str, what: &str) -> Response {
        Response::json(status, &serde_json::json!({"error": what}))
    }
}

pub const OK: &str = "200 OK";
pub const BAD: &str = "400 Bad Request";
pub const FORBIDDEN: &str = "403 Forbidden";
pub const NOT_FOUND: &str = "404 Not Found";

/// Stops when it's dropped. Answers that are on their way still arrive.
pub struct Server {
    pub address: SocketAddr,
    stopped: Arc<AtomicBool>,
}

impl Server {
    pub fn start(address: &str, answer: impl Fn(&Request) -> Response + Send + Sync + 'static) -> io::Result<Server> {
        // The one of a cancelled sign-in could still be closing.
        let mut tries = 0;
        let listener = loop {
            match TcpListener::bind(address) {
                Err(_) if tries < 10 => {
                    tries += 1;
                    thread::sleep(Duration::from_millis(100));
                }
                other => break other?,
            }
        };
        let address = listener.local_addr()?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for client in listener.incoming() {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let Ok(client) = client else { continue };
                // Browsers open connections that they don't use right away,
                // and those shouldn't hold up the others.
                let answer = answer.clone();
                thread::spawn(move || talk(client, address, &*answer));
            }
        });
        Ok(Server { address, stopped })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Wakes it up, so it sees that it should stop.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
    }
}

fn talk(client: TcpStream, address: SocketAddr, answer: &dyn Fn(&Request) -> Response) -> Option<()> {
    let patience = Some(Duration::from_secs(5));
    client.set_read_timeout(patience).ok()?;
    client.set_write_timeout(patience).ok()?;
    let mut client = BufReader::new(client);
    let request = read(&mut client)?;
    let own = |host: &str| host == address.to_string() || host == format!("localhost:{}", address.port());
    // Other websites can't use it: their own name is in one of these.
    let origin = request.header("origin");
    let from_here = origin.is_empty() || origin.strip_prefix("http://").is_some_and(own);
    let r = if own(request.header("host")) && from_here {
        answer(&request)
    } else {
        Response::error(FORBIDDEN, "forbidden")
    };
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n{}Connection: close\r\n\r\n",
        r.status,
        r.kind,
        r.body.len(),
        r.more
    );
    client.get_mut().write_all(&[head.as_bytes(), &r.body].concat()).ok()
}

fn read(client: &mut impl BufRead) -> Option<Request> {
    const MOST: u64 = 64 << 10;
    let mut head = client.by_ref().take(MOST);
    let mut line = || {
        let mut line = String::new();
        head.read_line(&mut line).ok()?;
        line.ends_with('\n').then(|| line.trim_end().to_string())
    };
    let first = line()?;
    let mut first = first.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (path, query) = (path.to_string(), query.to_string());
    let mut headers = Vec::new();
    loop {
        let line = line()?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.to_lowercase(), value.trim().to_string()));
    }
    let mut request = Request {
        method,
        path,
        query,
        headers,
        body: Vec::new(),
    };
    let length: u64 = request.header("content-length").parse().unwrap_or(0);
    if length > MOST {
        return None;
    }
    request.body = vec![0; length as usize];
    client.read_exact(&mut request.body).ok()?;
    Some(request)
}

/// A page with the look they all share. The server stops soon after, so the
/// picture has to be inside it too.
fn page(html: &str) -> String {
    let picture = base64::encode(include_bytes!("../../web/blob.webp"));
    let look = include_str!("../../web/pages.css").replacen("__BLOB__", &format!("data:image/webp;base64,{picture}"), 1);
    html.replacen("/*pages.css*/", &look, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        for html in [sign_in::PAGE, pick::PAGE, join::PAGE] {
            let page = page(html);
            assert!(page.contains("data:image/webp;base64,UklGR") && page.contains("--chrome:"));
            assert!(!page.contains("__BLOB__") && !page.contains("/*pages.css*/"));
        }
    }
}
