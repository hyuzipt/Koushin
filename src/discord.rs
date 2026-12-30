//! Shows an activity on Discord, through the pipe of the Discord app.

use std::fs::File;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::windows::pipe;
use crate::{config, settings};

const ANILIST_IMAGE: &str = "anilist";

/// Discord shows both of these at the same time.
#[derive(Clone, Copy, PartialEq)]
enum App {
    Anime,
    Manga,
}

impl App {
    fn id(self) -> String {
        match self {
            App::Anime => config::DISCORD_APP_ID.into(),
            App::Manga => config::discord_manga_app_id(),
        }
    }

    /// Discord's name for its own image.
    fn image(self) -> &'static str {
        match self {
            App::Anime => "koushin",
            App::Manga => "suwayomi",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub title: String,
    pub state: String,
    /// The address of a picture. The app's own is shown without one.
    pub cover: String,
    pub link: Option<String>,
    /// The user on AniList: a small icon on the picture.
    pub profile: Option<String>,
    /// When it began and maybe ends, in seconds since 1970. Discord counts
    /// from there.
    pub time: Option<(i64, Option<i64>)>,
}

impl Activity {
    /// Whether Discord already shows this. A second or two of difference in
    /// the time isn't worth an update.
    fn same(&self, other: &Activity) -> bool {
        let time = match (self.time, other.time) {
            (Some((a, Some(a_end))), Some((b, Some(b_end)))) => (a - b).abs() <= 2 && (a_end - b_end).abs() <= 2,
            (a, b) => a == b,
        };
        time && Activity {
            time: None,
            ..self.clone()
        } == Activity {
            time: None,
            ..other.clone()
        }
    }

    fn json(&self, app: App) -> Value {
        let image = if self.cover.is_empty() { app.image() } else { &self.cover };
        let mut a = json!({
            "name": if app == App::Manga { "Suwayomi" } else { &self.title },
            "details": self.title,
            "state": self.state,
            "type": 3, // "Watching"
            "assets": {"large_image": image, "large_text": self.title},
        });
        if let Some(link) = &self.link {
            a["assets"]["large_url"] = json!(link);
        }
        if let Some(text) = &self.profile {
            a["assets"]["small_image"] = json!(ANILIST_IMAGE);
            a["assets"]["small_text"] = json!(text);
        } else if app == App::Manga {
            a["assets"]["small_image"] = json!(app.image());
            a["assets"]["small_text"] = json!("Suwayomi");
        }
        if let Some((start, end)) = self.time {
            a["timestamps"] = json!({"start": start});
            if let Some(end) = end {
                a["timestamps"]["end"] = json!(end);
            }
        }
        a
    }
}

#[derive(Default)]
struct Wanted {
    activity: Option<Activity>,
    changed: bool,
    /// Discord was opened, so an older connection is gone.
    opened: bool,
    /// The manga one only starts when it's needed.
    started: bool,
}

#[derive(Clone)]
pub struct Discord {
    anime: Status,
    manga: Status,
}

impl Discord {
    pub fn new() -> Discord {
        Discord {
            anime: Status::new(App::Anime),
            manga: Status::new(App::Manga),
        }
    }

    pub fn show(&self, activity: Option<Activity>) {
        self.anime.show(activity);
    }

    pub fn show_manga(&self, activity: Option<Activity>) {
        self.manga.show(activity);
    }

    pub fn refresh(&self) {
        for status in [&self.anime, &self.manga] {
            status.change(|w| w.changed = true);
        }
    }

    pub fn opened(&self) {
        for status in [&self.anime, &self.manga] {
            status.change(|w| w.opened = true);
        }
    }
}

/// What one app shows. Its thread does the talking, so a slow Discord never
/// holds up the rest.
#[derive(Clone)]
struct Status {
    app: App,
    wanted: Arc<(Mutex<Wanted>, Condvar)>,
}

impl Status {
    fn new(app: App) -> Status {
        Status {
            app,
            wanted: Arc::default(),
        }
    }

    fn show(&self, activity: Option<Activity>) {
        self.change(|w| {
            w.changed |= w.activity != activity;
            w.activity = activity;
        });
    }

    fn change(&self, f: impl FnOnce(&mut Wanted)) {
        let mut w = lock(&self.wanted.0);
        f(&mut w);
        if w.activity.is_some() && !w.started {
            w.started = true;
            let (app, wanted) = (self.app, self.wanted.clone());
            thread::spawn(move || run(app, &wanted));
        }
        if w.changed || w.opened {
            self.wanted.1.notify_one();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(app: App, (wanted, news): &(Mutex<Wanted>, Condvar)) {
    // discord pls work for once in ur life
    /// Discord opens its pipe a while before it takes activities.
    const TRIES: u32 = 10;
    let mut connection: Option<Connection> = None;
    let mut shown: Option<Activity> = None;
    let mut tries = 0;
    loop {
        let activity = {
            let mut w = lock(wanted);
            while !w.changed && !w.opened {
                if tries > 0 {
                    // Discord was just opened and wasn't ready yet.
                    let (guard, time) = news
                        .wait_timeout(w, Duration::from_secs(2))
                        .unwrap_or_else(PoisonError::into_inner);
                    w = guard;
                    if time.timed_out() {
                        break;
                    }
                } else {
                    w = news.wait(w).unwrap_or_else(PoisonError::into_inner);
                }
            }
            if w.opened {
                (connection, shown) = (None, None);
                tries = TRIES;
            }
            (w.changed, w.opened) = (false, false);
            // Nothing is shown when it's turned off.
            w.activity.clone().filter(|_| settings::discord_on()).map(|a| Activity {
                profile: settings::profile(),
                ..a
            })
        };
        let same = match (&activity, &shown) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            if !settings::discord_on() {
                connection = None;
            }
            tries = 0;
            continue;
        }
        // the pipe could be dead already, so try twice
        for _ in 0..2 {
            if connection.is_none() {
                shown = None;
                connection = Connection::open(app).ok();
            }
            let Some(c) = &mut connection else { break };
            if c.show(activity.as_ref()).is_ok() {
                shown = activity;
                tries = 0;
                break;
            }
            connection = None;
        }
        if !settings::discord_on() {
            (connection, shown, tries) = (None, None, 0);
        } else if connection.is_none() {
            tries = u32::saturating_sub(tries, 1);
        }
    }
}

struct Connection {
    app: App,
    pipe: File,
    count: u64,
}

const HELLO: u32 = 0;
const MESSAGE: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

impl Connection {
    fn open(app: App) -> io::Result<Connection> {
        let pipe = config::discord_pipe();
        // Discord takes the first free number.
        let pipe = (0..10)
            .find_map(|i| pipe::open(&format!("{pipe}{i}")).ok())
            .ok_or(io::ErrorKind::NotFound)?;
        let mut c = Connection { app, pipe, count: 0 };
        c.send(HELLO, &json!({"v": 1, "client_id": app.id()}))?;
        c.answer()?;
        Ok(c)
    }

    fn show(&mut self, activity: Option<&Activity>) -> io::Result<()> {
        self.count += 1;
        let args = json!({"pid": std::process::id(), "activity": activity.map(|a| a.json(self.app))});
        self.send(
            MESSAGE,
            &json!({"cmd": "SET_ACTIVITY", "args": args, "nonce": self.count.to_string()}),
        )?;
        self.answer()
    }

    fn send(&mut self, kind: u32, message: &Value) -> io::Result<()> {
        let text = message.to_string();
        let mut all = Vec::with_capacity(8 + text.len());
        all.extend_from_slice(&kind.to_le_bytes());
        all.extend_from_slice(&(text.len() as u32).to_le_bytes());
        all.extend_from_slice(text.as_bytes());
        self.pipe.write_all(&all)
    }

    /// Discord answers every message.
    fn answer(&mut self) -> io::Result<()> {
        loop {
            let mut head = [0; 8];
            self.pipe.read_exact(&mut head)?;
            let kind = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
            let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
            if len > 1 << 20 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut text = vec![0; len as usize];
            self.pipe.read_exact(&mut text)?;
            match kind {
                MESSAGE => return Ok(()),
                CLOSE => return Err(io::ErrorKind::ConnectionAborted.into()),
                PING => self.send(PONG, &serde_json::from_slice(&text).unwrap_or(Value::Null))?,
                _ => {}
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.send(CLOSE, &json!({}));
    }
}

pub fn unix_time() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}
