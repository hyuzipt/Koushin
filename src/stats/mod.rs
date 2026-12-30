//! What the user watched and read, for Koushin Wrapped. Encrypted, and only on
//! this computer.
//!
//! `%AppData%\Koushin\.state`:
//!
//! - `2026-12.dat`: everything that happened in a month (`journal`).
//! - `session.dat`: what would be lost in a crash (`checkpoint`).
//! - `*.damaged-*`: files that were repaired, the way they were before.
//!
//! Old versions also made an `index.dat`, which isn't used anymore.
//!
//! Can be called from any thread. Does nothing when statistics are off (`key`).

mod checkpoint;
pub mod event;
mod journal;
mod key;
mod moment;
mod people;
mod recorder;
pub mod vault;
mod watch;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::{files, log, updates};
pub use event::{About, AniList, Chapter, Companion, Manga, Party, Theme, Tracks, Update};
use event::{App, Event, Setting};
pub use moment::Moment;
use recorder::{News, Recorder};
use vault::Vault;
pub use watch::{Sample, Seen};

/// Whose player it is.
#[derive(Clone, Copy)]
pub enum Who {
    Me,
    /// The host of the watch party that the user is in.
    Host,
}

static NEWS: OnceLock<Sender<News>> = OnceLock::new();

pub fn start(first_run: bool, autostart: bool) {
    let Some(key) = key::get() else {
        return log::write("stats: off (this build has no statistics key)");
    };
    let (send, news) = mpsc::channel();
    let _ = NEWS.set(send);
    // Opening the files takes a moment, and mpv could be there before that.
    let now = Moment::now();
    thread::spawn(move || recorder::run(folder(), &key, now, &news));
    let app = App {
        version: updates::CURRENT.into(),
        autostart,
        first_run,
        ..App::default()
    };
    record(Event {
        app: Some(app),
        ..Event::new(event::APP_START)
    });
}

pub fn folder() -> PathBuf {
    files::path(".state")
}

/// What opens and closes the files, if this Koushin has the key.
pub fn vault() -> Option<Vault> {
    key::get().map(|key| Vault::new(&key))
}

/// Everything that was ever recorded, the oldest first.
pub fn read<T: DeserializeOwned>(vault: &Vault) -> io::Result<Vec<T>> {
    journal::read(&folder(), vault)
}

/// Whether it's worth finding out more.
pub fn on() -> bool {
    NEWS.get().is_some()
}

fn tell(record: impl FnOnce(&mut Recorder) + Send + 'static) {
    if let Some(send) = NEWS.get() {
        let _ = send.send((Moment::now(), Box::new(record)));
    }
}

/// Koushin or the whole computer closes. Waits until everything is saved.
pub fn close() {
    let (done, wait) = mpsc::channel();
    tell(move |r| {
        r.close();
        let _ = done.send(());
    });
    // Ends right away if it's off, or already closed.
    let _ = wait.recv_timeout(Duration::from_secs(4));
}

impl Event {
    fn new(kind: &'static str) -> Event {
        Event {
            kind: kind.into(),
            ..Event::default()
        }
    }
}

fn record(event: Event) {
    tell(move |r| r.record(event));
}

pub fn setting(key: &'static str, on: bool) {
    let setting = Some(Setting { key: key.into(), on });
    record(Event {
        setting,
        ..Event::new(event::SETTING)
    });
}

pub fn feature(name: &'static str) {
    record(Event {
        feature: name.into(),
        ..Event::new(event::FEATURE)
    });
}

pub fn anilist(kind: &'static str, anilist: AniList) {
    record(Event {
        anilist: Some(anilist),
        ..Event::new(kind)
    });
}

pub fn update(kind: &'static str, update: Update) {
    record(Event {
        update: Some(update),
        ..Event::new(kind)
    });
}

pub fn power_changed() {
    tell(Recorder::power_changed);
}

pub fn mpv_opened() {
    tell(Recorder::mpv_opened);
}

pub fn mpv_closed() {
    tell(|r| r.mpv_closed("mpv-closed"));
}

pub fn seen(who: Who, seen: Seen) {
    tell(move |r| r.seen(who, seen));
}

pub fn loading() {
    tell(Recorder::loading);
}

pub fn stopped(who: Who, reason: &'static str) {
    tell(move |r| r.stopped(who, reason));
}

/// What's known about `key`, the same one as in `Seen`.
pub fn about(who: Who, key: String, about: About) {
    tell(move |r| r.tracker(who).set_about(key, about));
}

pub fn themes(who: Who, key: String, themes: Vec<Theme>) {
    tell(move |r| r.tracker(who).set_themes(key, themes));
}

pub fn tracks(key: String, tracks: Tracks) {
    tell(move |r| r.tracker(Who::Me).set_tracks(key, tracks));
}

/// The user's own episode went on their list.
pub fn saved(id: u32, episode: u32) {
    tell(move |r| r.tracker(Who::Me).set_saved(id, episode));
}

pub fn filler(id: u32, episode: u32, yes: bool) {
    tell(move |r| r.filler(id, episode, yes));
}

pub fn party_started(role: &'static str, code: String) {
    tell(move |r| r.party_started(role, code));
}

pub fn party_failed(role: &'static str, problem: &str) {
    let party = Party {
        role: role.into(),
        reason: short(problem),
        ..Party::default()
    };
    record(Event {
        party: Some(party),
        ..Event::new(event::PARTY_FAILED)
    });
}

pub fn party_ended(party: Party) {
    tell(move |r| r.party_ended(party));
}

/// The others in the party who share their AniList account.
pub fn people(here: Vec<Companion>) {
    tell(move |r| r.people(&here));
}

pub fn reading(manga: Manga) {
    tell(move |r| r.reading(manga));
}

pub fn not_reading() {
    tell(Recorder::not_reading);
}

/// What went wrong, without the details.
pub fn short(problem: &str) -> String {
    problem.chars().take(60).collect()
}
