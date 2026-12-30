//! The connection to a room. It comes back by itself when it drops.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::relay::{message, Error, News, Room};
use crate::log;
use crate::windows::socket::{Received, Socket};

/// How often the relay gets a sign of life. Without that, some networks close
/// the connection, and we wouldn't hear when it's gone.
pub const BEAT: Duration = Duration::from_secs(30);

pub enum Event {
    Connected,
    Lost,
    News(News),
    Beat,
    /// It won't come back, for this reason.
    Ended(String),
}

/// Can be used by every thread, and never waits for the internet.
#[derive(Clone)]
pub struct Connection(Arc<(Mutex<Outbox>, Condvar)>);

struct Outbox {
    messages: Vec<String>,
    beat: Duration,
    goodbye: Option<String>,
    leaving: bool,
    /// The writer of a lost connection has to stop.
    lost: bool,
    over: bool,
}

impl Connection {
    pub fn new() -> Connection {
        Connection(Arc::new((
            Mutex::new(Outbox {
                messages: Vec::new(),
                beat: BEAT,
                goodbye: None,
                leaving: false,
                lost: false,
                over: false,
            }),
            Condvar::new(),
        )))
    }

    // i hate threads i hate threads i hate threads
    /// Follows the room on a thread of its own, starting with this socket.
    pub fn run(&self, room: Room, socket: Socket, event: impl Fn(Event) + Send + Sync + 'static) {
        let me = self.clone();
        thread::spawn(move || {
            if let Err(Error::Ended(why)) = me.stay(&room, socket, &event) {
                event(Event::Ended(why));
            }
            me.lock().over = true;
            me.0 .1.notify_all();
        });
    }

    pub fn send(&self, kind: &str, data: impl serde::Serialize) {
        const MOST: usize = 32;
        let mut out = self.lock();
        if kind == "state" {
            // Only the newest one matters.
            out.messages.retain(|m| !m.contains(r#""t":"state""#));
        }
        if out.messages.len() < MOST {
            out.messages.push(message(kind, data));
            self.0 .1.notify_all();
        }
    }

    pub fn set_beat(&self, beat: Duration) {
        let mut out = self.lock();
        if out.beat != beat {
            out.beat = beat;
            self.0 .1.notify_all();
        }
    }

    /// Leaves the room, or closes it for everyone.
    pub fn leave(&self, close: bool) {
        let mut out = self.lock();
        out.leaving = true;
        out.goodbye = close.then(|| r#"{"t":"end"}"#.into());
        self.0 .1.notify_all();
    }

    /// Waits until it's really gone, but not for long.
    pub fn wait_until_over(&self) {
        let out = self.lock();
        let _ = self.0 .1.wait_timeout_while(out, Duration::from_secs(3), |out| !out.over);
    }

    fn lock(&self) -> MutexGuard<'_, Outbox> {
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `Ok` when leaving.
    fn stay(&self, room: &Room, mut socket: Socket, event: &(impl Fn(Event) + Sync)) -> Result<(), Error> {
        const WAITS: [u64; 6] = [1, 2, 5, 10, 20, 30];
        loop {
            event(Event::Connected);
            let mut problem = self.follow(room, &socket, event);
            let mut waits = WAITS.into_iter();
            loop {
                let Error::Other(what) = problem else {
                    return if self.lock().leaving { Ok(()) } else { Err(problem) };
                };
                if self.lock().leaving {
                    return Ok(());
                }
                event(Event::Lost);
                log::write(&format!("party: connection lost, retrying: {what}"));
                let wait = Duration::from_secs(waits.next().unwrap_or(30));
                let out = self.lock();
                let waited = self.0 .1.wait_timeout_while(out, wait, |out| !out.leaving);
                if waited.unwrap_or_else(PoisonError::into_inner).0.leaving {
                    return Ok(());
                }
                match room.connect() {
                    Ok(new) => break socket = new,
                    Err(e) => problem = e,
                }
            }
        }
    }

    /// Passes on everything until this socket closes, and says why it did.
    fn follow(&self, room: &Room, socket: &Socket, event: &(impl Fn(Event) + Sync)) -> Error {
        self.lock().lost = false;
        let hosted_elsewhere = "This watch party is now being hosted from another Koushin.";
        let ended = "The host ended the watch party.";
        thread::scope(|threads| {
            threads.spawn(|| self.write(room, socket, event));
            let end = loop {
                match socket.receive() {
                    Ok(Received::Text(text)) => match News::read(&text) {
                        Some(News::Ended) => break Error::Ended(ended.into()),
                        Some(news) => event(Event::News(news)),
                        None => {}
                    },
                    Ok(Received::Closed(4001)) => break Error::Ended(ended.into()),
                    Ok(Received::Closed(4000)) => break Error::Ended(hosted_elsewhere.into()),
                    Ok(Received::Closed(n)) => break Error::Other(format!("the relay closed it ({n})")),
                    Err(e) => break Error::Other(e.to_string()),
                }
            };
            self.lock().lost = true;
            self.0 .1.notify_all();
            end
        })
    }

    /// Sends what's in the outbox. When that fails, the reader finds out too.
    fn write(&self, room: &Room, socket: &Socket, event: &impl Fn(Event)) {
        if let Some(hello) = room.introduction() {
            let _ = socket.send(&hello);
        }
        let mut last = Instant::now();
        loop {
            let mut out = self.lock();
            let messages = loop {
                if out.lost {
                    return;
                }
                if out.leaving {
                    let goodbye = out.goodbye.take();
                    drop(out);
                    if let Some(goodbye) = goodbye {
                        let _ = socket.send(&goodbye);
                    }
                    return socket.shut_down();
                }
                if !out.messages.is_empty() {
                    break std::mem::take(&mut out.messages);
                }
                let left = out.beat.saturating_sub(last.elapsed());
                if left.is_zero() {
                    break Vec::new();
                }
                out = self.0 .1.wait_timeout(out, left).unwrap_or_else(PoisonError::into_inner).0;
            };
            drop(out);
            if messages.is_empty() {
                last = Instant::now();
                if socket.send("ping").is_err() {
                    return socket.shut_down();
                }
                event(Event::Beat);
            }
            for m in messages {
                if socket.send(&m).is_err() {
                    return socket.shut_down();
                }
            }
        }
    }
}
