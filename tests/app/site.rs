//! Fake websites.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub struct Site {
    pub address: String,
    asked: Arc<Mutex<Vec<String>>>,
    /// What was sent along together with the user's login.
    pub with_login: Arc<Mutex<Vec<String>>>,
    closed: Arc<AtomicBool>,
}

impl Site {
    /// `answer` gets "GET /path" and what was sent along, and gives back the
    /// status and the page.
    pub fn open(answer: impl Fn(&str, &str) -> (u32, String) + Send + 'static) -> Site {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let all = asked.clone();
        let with_login = Arc::new(Mutex::new(Vec::new()));
        let logins = with_login.clone();
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        thread::spawn(move || {
            for mut client in server.incoming().flatten() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let Some((what, body, login)) = read(&client) else { continue };
                let (status, page) = answer(&what, &body);
                let page = if what.starts_with("HEAD") { "" } else { &page };
                all.lock().unwrap().push(what);
                if login {
                    logins.lock().unwrap().push(body);
                }
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nX-RateLimit-Limit: 6000\r\nConnection: close\r\n\r\n",
                    page.len()
                );
                let _ = client.write_all((head + page).as_bytes());
            }
        });
        Site {
            address,
            asked,
            with_login,
            closed,
        }
    }

    /// Nobody answers at the address anymore.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.address.trim_start_matches("http://"));
    }

    /// Everything that was asked for, sorted.
    pub fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().unwrap().clone();
        asked.sort();
        asked
    }
}

fn read(client: &TcpStream) -> Option<(String, String, bool)> {
    let mut client = BufReader::new(client);
    let mut lines = client.by_ref().lines().map_while(Result::ok);
    let what = lines.next()?.rsplit_once(' ')?.0.to_string();
    let head: Vec<_> = lines.take_while(|l| !l.is_empty()).collect();
    let length = head.iter().find_map(|l| l.strip_prefix("Content-Length: "));
    let mut body = vec![0; length.map_or(0, |n| n.parse().unwrap())];
    client.read_exact(&mut body).ok()?;
    let login = head.iter().any(|l| l.starts_with("Authorization: "));
    Some((what, String::from_utf8(body).ok()?, login))
}
