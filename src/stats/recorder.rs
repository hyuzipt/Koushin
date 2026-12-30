//! Keeps everything together, on a thread of its own. It sleeps until there's
//! something to record. Only while something plays, it saves once a minute
//! what would be lost in a crash.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;
use std::{fs, mem};

use serde::Serialize;
use serde_json::Value;

use super::checkpoint::{self, Checkpoint};
use super::event::{self, App, Companion, Event, Manga, Party, Watch};
use super::journal::Journal;
use super::moment::{spread, Moment};
use super::people::People;
use super::vault::Vault;
use super::watch::{new_id, round, Seen, Tracker};
use super::Who;
use crate::windows::{self, clock};
use crate::{date, log, settings, updates};

pub type News = (Moment, Box<dyn FnOnce(&mut Recorder) + Send>);

const SAVE_EVERY: f64 = 60.0;

pub struct Recorder {
    folder: PathBuf,
    vault: Vault,
    journal: Journal,
    /// The number of the last event.
    last: u64,
    /// Events that aren't in the journal yet.
    waiting: Vec<Event>,
    /// When what's being recorded right now happened.
    now: Moment,

    run: Run,
    mpv_since: Option<Moment>,
    own: Tracker,
    host: Tracker,
    /// "host" or "viewer" in a watch party.
    role: Option<&'static str>,
    people: People,
    reading: Option<Reading>,
    filler: HashMap<(u32, u32), bool>,

    saved: Moment,
    /// The checkpoint isn't right anymore: soon, or right now.
    changed: bool,
    urgent: bool,
    closed: bool,
}

fn value(of: &impl Serialize) -> Value {
    serde_json::to_value(of).unwrap_or_default()
}

struct Run {
    id: String,
    start: i64,
    /// Until this moment everything is counted.
    counted: Moment,
    seconds: f64,
    with_mpv: f64,
    days: BTreeMap<String, f64>,
}

struct Reading {
    manga: Manga,
    chapter: f64,
    first: Moment,
    last: Moment,
}

impl Reading {
    fn so_far(&self) -> Manga {
        Manga {
            start: self.first.time,
            seconds: self.last.since(&self.first),
            ..self.manga.clone()
        }
    }
}

// programming sucks
pub fn run(folder: PathBuf, key: &[u8; 32], started: Moment, news: &Receiver<News>) {
    let Some(mut recorder) = Recorder::open(folder, key, started) else {
        return log::write("stats: off: what's there was made with another key, so it's left alone");
    };
    log::write(&format!("stats: on ({})", updates::CURRENT));
    while !recorder.closed {
        let first = match recorder.wait() {
            Some(time) => news.recv_timeout(time),
            None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match first {
            Ok(first) => {
                recorder.take(first);
                // Several things often happen at once.
                while let Ok(next) = news.try_recv() {
                    recorder.take(next);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                recorder.look(Moment::now());
                recorder.changed = true;
                recorder.urgent = true;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        recorder.save();
    }
}

impl Recorder {
    pub fn open(folder: PathBuf, key: &[u8; 32], now: Moment) -> Option<Recorder> {
        if let Err(e) = fs::create_dir_all(&folder) {
            log::write(&format!("stats: {e}"));
        }
        windows::hide(&folder);
        let vault = Vault::new(key);
        let (journal, last) = Journal::open(&folder, &vault)?;
        let mut recorder = Recorder {
            journal,
            last,
            waiting: Vec::new(),
            now,
            run: Run {
                id: new_id(),
                start: now.time,
                counted: now,
                seconds: 0.0,
                with_mpv: 0.0,
                days: BTreeMap::new(),
            },
            mpv_since: None,
            own: Tracker::default(),
            host: Tracker::default(),
            role: None,
            people: People::default(),
            reading: None,
            filler: HashMap::new(),
            saved: now,
            changed: true,
            urgent: true,
            closed: false,
            folder,
            vault,
        };
        if let Some(old) = Checkpoint::read(&recorder.folder, &recorder.vault) {
            for event in old.into_events() {
                recorder.add(event);
            }
        }
        recorder.save();
        Some(recorder)
    }

    /// How long until the next checkpoint, if there has to be one.
    fn wait(&self) -> Option<Duration> {
        let needed = self.changed || self.own.is_playing() || self.host.is_playing();
        let left = SAVE_EVERY - Moment::now().since(&self.saved);
        needed.then(|| Duration::from_secs_f64(left.max(0.0)))
    }

    fn take(&mut self, (now, record): News) {
        if self.closed {
            return;
        }
        self.look(now);
        let playing = (self.own.is_playing(), self.host.is_playing());
        record(self);
        let on_discord = settings::discord_on();
        for tracker in [&mut self.own, &mut self.host] {
            tracker.set_around(self.role, on_discord);
        }
        // Nothing wakes this up during a pause.
        if playing != (self.own.is_playing(), self.host.is_playing()) {
            self.changed = true;
            self.urgent = true;
        }
    }

    /// Counts how long Koushin has been open.
    fn look(&mut self, now: Moment) {
        const SLEPT: f64 = 2.0 * 60.0;
        const DAY: i64 = 24 * 60 * 60 * 1000;
        self.now = now;
        if !now.is_after(&self.run.counted) {
            return; // two threads at the same time
        }
        let old = mem::replace(&mut self.run.counted, now);
        let (all, awake) = (now.since(&old), now.awake_since(&old));
        self.run.seconds += awake;
        // From the end, in case the user changed the clock.
        let end = now.time + i64::from(clock::zone(now.time)) * 60_000;
        for (day, part) in spread(end - (all * 1000.0) as i64, end, DAY) {
            let date = date::write(day * DAY / 1000)[..10].to_string();
            *self.run.days.entry(date).or_default() += awake * part;
        }
        if all - awake > SLEPT {
            self.record(Event {
                app: Some(App {
                    seconds: round(all - awake),
                    ..App::default()
                }),
                ..Event::new(event::SLEEP)
            });
        }
    }

    /// The computer goes to sleep, or wakes up.
    pub fn power_changed(&mut self) {
        self.changed = true;
        self.urgent = true;
    }

    /// Adds something that happened now.
    pub fn record(&mut self, event: Event) {
        self.add(Event {
            time: self.now.time,
            ..event
        });
    }

    fn add(&mut self, mut event: Event) {
        self.last += 1;
        (event.version, event.number) = (event::VERSION, self.last);
        if event.zone == 0 {
            event.zone = clock::zone(event.time);
        }
        self.waiting.push(event);
    }

    /// Writes the events, and what's going on now.
    fn save(&mut self) {
        if !self.waiting.is_empty() {
            match self.journal.add(&self.vault, &self.waiting) {
                Ok(()) => self.waiting.clear(),
                // It stays for the next time.
                Err(e) => log::write(&format!("stats: couldn't be saved: {e}")),
            }
            self.changed = true;
            // What's over can't be in there too.
            self.urgent = true;
        }
        if self.closed && self.waiting.is_empty() {
            let _ = fs::remove_file(self.folder.join(checkpoint::NAME));
        } else if self.urgent {
            if let Err(e) = self.checkpoint().write(&self.folder, &self.vault) {
                log::write(&format!("stats: the checkpoint couldn't be saved: {e}"));
            }
            self.saved = Moment::now();
            (self.changed, self.urgent) = (false, false);
        }
    }

    fn checkpoint(&self) -> Checkpoint {
        let mut watch = Value::Null;
        for (name, tracker) in [("mpv", &self.own), ("party", &self.host)] {
            if let Some(so_far) = tracker.so_far(self.now) {
                watch[name] = value(&self.with_others(so_far));
            }
        }
        Checkpoint {
            run: self.run.id.clone(),
            start: self.run.start,
            time: self.now.time,
            zone: clock::zone(self.now.time),
            seconds: self.run.seconds,
            with_mpv: self.with_mpv(),
            days: Some(self.run.days.clone()),
            watch,
            manga: value(&self.reading.as_ref().map(Reading::so_far)),
        }
    }

    fn with_mpv(&self) -> f64 {
        self.run.with_mpv + self.mpv_since.map_or(0.0, |at| self.now.awake_since(&at))
    }

    pub fn close(&mut self) {
        self.stopped(Who::Me, "app-exit");
        self.stopped(Who::Host, "app-exit");
        self.not_reading();
        self.mpv_closed("app-exit");
        let days = self.run.days.iter().map(|(day, seconds)| (day.clone(), round(*seconds)));
        let app = App {
            run: self.run.id.clone(),
            start: self.run.start,
            seconds: round(self.run.seconds),
            with_mpv: round(self.run.with_mpv),
            reason: "exit".into(),
            days: days.collect(),
            ..App::default()
        };
        self.record(Event {
            app: Some(app),
            ..Event::new(event::APP_STOP)
        });
        self.closed = true;
        self.save();
    }

    pub fn mpv_opened(&mut self) {
        self.mpv_since = Some(self.now);
        self.record(Event::new(event::MPV_OPENED));
    }

    pub fn mpv_closed(&mut self, reason: &'static str) {
        self.stopped(Who::Me, reason);
        let seconds = self.mpv_since.take().map(|at| self.now.awake_since(&at));
        let Some(seconds) = seconds else { return };
        self.run.with_mpv += seconds;
        self.record(Event {
            app: Some(App {
                seconds: round(seconds),
                reason: reason.into(),
                ..App::default()
            }),
            ..Event::new(event::MPV_CLOSED)
        });
    }

    pub fn tracker(&mut self, who: Who) -> &mut Tracker {
        match who {
            Who::Me => &mut self.own,
            Who::Host => &mut self.host,
        }
    }

    pub fn seen(&mut self, who: Who, seen: Seen) {
        if matches!(who, Who::Host) {
            // The host only says something when it isn't what was expected.
            self.host.hold(self.now);
        }
        let ended = self.tracker(who).see(seen);
        self.watched(ended);
    }

    /// The next file is on its way.
    pub fn loading(&mut self) {
        self.own.hold(self.now);
    }

    pub fn stopped(&mut self, who: Who, reason: &'static str) {
        let now = self.now;
        let ended = self.tracker(who).end(now, reason);
        self.watched(ended);
    }

    fn watched(&mut self, watch: Option<Watch>) {
        let Some(watch) = watch else { return };
        let watch = self.with_others(watch);
        self.add(Event {
            time: watch.end,
            watch: value(&watch),
            ..Event::new(event::WATCHED)
        });
    }

    /// Adds what the tracker doesn't know.
    fn with_others(&self, mut watch: Watch) -> Watch {
        if !watch.party.is_empty() {
            watch.with = self.people.with(&watch);
        }
        let episode = watch.about.episode.parse().ok();
        watch.filler = episode.and_then(|n| self.filler.get(&(watch.about.id, n)).copied());
        watch
    }

    pub fn filler(&mut self, id: u32, episode: u32, yes: bool) {
        self.filler.insert((id, episode), yes);
    }

    pub fn party_started(&mut self, role: &'static str, code: String) {
        self.role = Some(role);
        let party = Party {
            role: role.into(),
            code,
            ..Party::default()
        };
        self.record(Event {
            party: Some(party),
            ..Event::new(event::PARTY_START)
        });
    }

    pub fn party_ended(&mut self, party: Party) {
        self.stopped(Who::Host, "party-left");
        self.role = None;
        let people = self.people.between(party.start, self.now.time);
        self.people.set(&[], self.now.time);
        self.record(Event {
            party: Some(Party { people, ..party }),
            ..Event::new(event::PARTY_END)
        });
    }

    pub fn people(&mut self, here: &[Companion]) {
        self.people.set(here, self.now.time);
    }

    /// A page of `manga.chapter` was turned.
    pub fn reading(&mut self, manga: Manga) {
        if self.reading.as_ref().is_some_and(|r| r.manga.id != manga.id) {
            self.not_reading();
        }
        let now = self.now;
        let r = self.reading.get_or_insert_with(|| Reading {
            manga: Manga::default(),
            chapter: f64::NAN, // isn't the same as any other
            first: now,
            last: now,
        });
        r.last = now;
        let another = r.chapter != manga.chapter;
        r.chapter = manga.chapter;
        r.manga = Manga {
            chapter: 0.0,
            chapters: r.manga.chapters + u32::from(another),
            ..manga.clone()
        };
        self.changed = true;
        if another {
            self.record(Event {
                manga: value(&manga),
                ..Event::new(event::CHAPTER)
            });
        }
    }

    pub fn not_reading(&mut self) {
        if let Some(r) = self.reading.take() {
            self.add(Event {
                time: r.last.time,
                manga: value(&r.so_far()),
                ..Event::new(event::READ)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::event::About;
    use super::super::journal;
    use super::super::watch::Sample;
    use super::*;

    fn read(folder: &std::path::Path, r: &Recorder) -> Vec<Value> {
        journal::read(folder, &r.vault).unwrap()
    }

    const KEY: [u8; 32] = [7; 32];

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("koushin-stats-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn open(folder: &std::path::Path) -> Recorder {
        Recorder::open(folder.into(), &KEY, Moment::now()).unwrap()
    }

    /// Something happens this long after the last thing.
    fn after(r: &mut Recorder, awake: f64, asleep: f64, what: impl FnOnce(&mut Recorder) + Send + 'static) {
        r.take((r.now.later(awake, asleep), Box::new(what)));
        r.save();
    }

    fn feature(r: &mut Recorder) {
        r.record(Event::new(event::FEATURE));
    }

    fn play(r: &mut Recorder) {
        let sample = Sample {
            now: r.now,
            position: 100.0,
            duration: 1400.0,
            speed: 1.0,
            paused: false,
            playing: true,
        };
        r.seen(
            Who::Me,
            Seen {
                key: "file".into(),
                sample,
                jump: None,
            },
        );
    }

    fn kinds(events: &[Value]) -> Vec<&str> {
        events.iter().map(|e| e["k"].as_str().unwrap()).collect()
    }

    fn names(folder: &std::path::Path) -> Vec<String> {
        let all = fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> = all.map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn normal_day() {
        let folder = folder("day");
        let mut r = open(&folder);
        after(&mut r, 60.0, 0.0, Recorder::mpv_opened);
        after(&mut r, 1.0, 0.0, |r| {
            r.filler(21, 5, true);
            let about = About {
                id: 21,
                episode: "5".into(),
                ..About::default()
            };
            r.own.set_about("file".into(), about);
            play(r);
        });
        after(&mut r, 99.0, 0.0, |r| r.mpv_closed("mpv-closed"));
        after(&mut r, 60.0, 8.0 * 3600.0, feature);
        after(&mut r, 60.0, 0.0, Recorder::close);
        assert!(r.closed && !folder.join(checkpoint::NAME).exists());

        let events = read(&folder, &r);
        let wanted = ["mpv.connect", "watch", "mpv.disconnect", "app.sleep", "feature", "app.stop"];
        assert_eq!(kinds(&events), wanted);
        let numbers: Vec<_> = events.iter().map(|e| e["s"].as_u64().unwrap()).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
        let w = &events[1]["w"];
        assert_eq!(
            (&w["play"], &w["filler"], &w["why"]),
            (&99.0.into(), &true.into(), &"mpv-closed".into())
        );
        assert_eq!(events[3]["app"]["sec"], 28800.0);
        let app = &events[5]["app"];
        assert_eq!(
            (&app["sec"], &app["mpv"], &app["why"]),
            (&280.0.into(), &100.0.into(), &"exit".into())
        );
        let days: f64 = app["days"].as_object().unwrap().values().filter_map(Value::as_f64).sum();
        assert!((days - 280.0).abs() < 0.2);

        // Nothing readable is on the disk, and the numbers go on.
        for name in names(&folder) {
            let data = fs::read(folder.join(name)).unwrap();
            assert!(!data.windows(4).any(|w| w == b"play" || w == b"file"));
        }
        let mut r = open(&folder);
        assert_eq!(r.last, 6);
        after(&mut r, 1.0, 0.0, Recorder::close);
        assert_eq!(read(&folder, &r)[6]["s"], 7);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn only_wakes_up_while_something_plays() {
        let folder = folder("wakes");
        let mut r = open(&folder);
        assert!(r.wait().is_none());
        after(&mut r, 1.0, 0.0, play);
        assert!(r.wait().is_some());
        after(&mut r, 9.0, 0.0, |r| r.stopped(Who::Me, "idle"));
        assert!(r.wait().is_none());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn crash() {
        let folder = folder("crash");
        let mut r = open(&folder);
        after(&mut r, 1.0, 0.0, Recorder::mpv_opened);
        after(&mut r, 1.0, 0.0, play);
        after(&mut r, 2.0, 0.0, |r| {
            r.reading(Manga {
                id: 5,
                chapter: 1.0,
                title: "Berserk".into(),
                ..Manga::default()
            });
        });
        after(&mut r, 58.0, 0.0, |r| r.power_changed());
        let run = r.run.id.clone();
        drop(r);

        let r = open(&folder);
        let events = read(&folder, &r);
        let wanted = ["mpv.connect", "manga.chapter", "watch", "manga.session", "app.unclean"];
        assert_eq!(kinds(&events), wanted);
        let w = &events[2]["w"];
        assert_eq!((&w["play"], &w["why"]), (&60.0.into(), &"recovered".into()));
        assert_eq!(events[3]["m"]["title"], "Berserk");
        let app = &events[4]["app"];
        assert_eq!((app["id"].as_str().unwrap(), &app["mpv"]), (&*run, &61.0.into()));
        drop(r);

        // Nothing is counted twice.
        let mut r = open(&folder);
        assert_eq!(kinds(&read(&folder, &r))[5..], ["app.unclean"]);
        after(&mut r, 1.0, 0.0, Recorder::close);

        // A checkpoint that can't be read is kept.
        fs::write(folder.join(checkpoint::NAME), "?").unwrap();
        let mut r = open(&folder);
        after(&mut r, 1.0, 0.0, Recorder::close);
        assert!(names(&folder).iter().any(|n| n.starts_with("session.dat.damaged-")));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn damaged_files() {
        let folder = folder("damaged");
        let mut r = open(&folder);
        for _ in 0..6 {
            after(&mut r, 1.0, 0.0, feature);
        }
        after(&mut r, 1.0, 0.0, Recorder::close);
        let name = names(&folder).pop().unwrap();
        let mut bad = fs::read(folder.join(&name)).unwrap();
        bad[60] ^= 1;
        bad.extend([16, 0, 0, 0, 1, 2, 3]);
        fs::write(folder.join(&name), &bad).unwrap();

        let mut r = open(&folder);
        assert_eq!(r.last, 7);
        after(&mut r, 1.0, 0.0, Recorder::close);
        let events = read(&folder, &r);
        assert_eq!((events.len(), &events[6]["s"]), (7, &8.into()));
        let kept = names(&folder).pop().unwrap();
        assert!(kept.starts_with(&format!("{name}.damaged-")));
        assert_eq!(fs::read(folder.join(kept)).unwrap(), bad);

        // Another key can't read anything, so it changes nothing.
        let before = names(&folder);
        assert!(Recorder::open(folder.clone(), &[8; 32], Moment::now()).is_none());
        assert_eq!(names(&folder), before);
        let _ = fs::remove_dir_all(folder);
    }

    /// The disk is full, or something has the file open.
    #[test]
    fn tries_again() {
        let folder = folder("again");
        let mut r = open(&folder);
        after(&mut r, 1.0, 0.0, feature);
        let file = folder.join(names(&folder).into_iter().find(|n| n.starts_with('2')).unwrap());
        let mut only_read = fs::metadata(&file).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&file, only_read.clone()).unwrap();
        after(&mut r, 1.0, 0.0, feature);
        assert_eq!(r.waiting.len(), 1);
        #[allow(clippy::permissions_set_readonly_false)]
        only_read.set_readonly(false);
        fs::set_permissions(&file, only_read).unwrap();
        after(&mut r, 1.0, 0.0, Recorder::close);
        let numbers: Vec<_> = read(&folder, &r).iter().map(|e| e["s"].as_u64()).collect();
        assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn manga() {
        let folder = folder("manga");
        let mut r = open(&folder);
        let page = |id, chapter| {
            move |r: &mut Recorder| {
                r.reading(Manga {
                    id,
                    chapter,
                    ..Manga::default()
                })
            }
        };
        after(&mut r, 1.0, 0.0, page(1, 1.0));
        after(&mut r, 100.0, 0.0, page(1, 1.0));
        after(&mut r, 100.0, 0.0, page(1, 2.0));
        after(&mut r, 5.0, 0.0, page(2, 7.5));
        after(&mut r, 600.0, 0.0, Recorder::not_reading);
        let events = read(&folder, &r);
        let wanted = [
            "manga.chapter",
            "manga.chapter",
            "manga.session",
            "manga.chapter",
            "manga.session",
        ];
        assert_eq!(kinds(&events), wanted);
        let m = &events[2]["m"];
        assert_eq!((&m["chs"], &m["sec"], &m["ch"]), (&2.into(), &200.0.into(), &Value::Null));
        assert_eq!((&events[3]["m"]["ch"], &events[4]["m"]["chs"]), (&7.5.into(), &1.into()));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn party() {
        let folder = folder("party");
        let mut r = open(&folder);
        let start = r.now.time;
        after(&mut r, 1.0, 0.0, |r| {
            r.party_started("host", "TKDE-4829".into());
            r.people(&[Companion {
                id: 5,
                name: "Ivan".into(),
                ..Companion::default()
            }]);
            play(r);
        });
        after(&mut r, 100.0, 0.0, |r| r.people(&[]));
        after(&mut r, 100.0, 0.0, |r| r.stopped(Who::Me, "idle"));
        after(&mut r, 1.0, 0.0, move |r| {
            r.party_ended(Party {
                role: "host".into(),
                start,
                ..Party::default()
            });
        });
        let events = read(&folder, &r);
        assert_eq!(kinds(&events), ["party.start", "watch", "party.end"]);
        let w = &events[1]["w"];
        assert_eq!((&w["party"], w["with"].as_array().unwrap().len()), (&"host".into(), 1));
        assert!((w["with"][0]["sec"].as_f64().unwrap() - 100.0).abs() < 0.1);
        assert_eq!(events[2]["p"]["people"][0]["name"], "Ivan");
        let _ = fs::remove_dir_all(folder);
    }
}
