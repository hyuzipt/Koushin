//! Follows one player, and says what was watched when it's over.
//!
//! mpv only says when something changes, and in between it just goes on. Time
//! counts as far as the position confirms it, so a computer that slept or a
//! player that hung doesn't add anything.

use std::collections::BTreeMap;

use super::event::{About, Chapter, Theme, Tracks, Watch};
use super::moment::{spread, Moment};
use crate::windows::{hex, random};

/// An episode is completed when this much of it is over. It has to play
/// there, a jump isn't enough.
const COMPLETED: f64 = 0.80;
const END: f64 = 0.95;
/// After a pause this long (in seconds), it's something new.
const LONG_PAUSE: f64 = 2.0 * 60.0 * 60.0;
/// Fewer seconds than this aren't worth anything.
pub const SHORTEST: f64 = 5.0;
/// Smaller jumps (in seconds) aren't seeks.
const JUMP: f64 = 1.5;
const MOST_PARTS: usize = 128;
const MOST_SEEKS: usize = 64;
const MOST_CHAPTERS: usize = 32;
const LONGEST_TITLE: usize = 40;

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub now: Moment,
    pub position: f64,
    /// 0 if it's not known.
    pub duration: f64,
    pub speed: f64,
    pub paused: bool,
    /// Not while it's paused, or waiting for something.
    pub playing: bool,
}

impl Sample {
    /// Where it is later, if nothing happens until then.
    fn at(&self, now: Moment) -> Sample {
        let mut position = self.position;
        if self.playing {
            position += now.awake_since(&self.now) * self.speed;
            if self.duration > 0.0 {
                position = position.min(self.duration.max(self.position));
            }
        }
        Sample { now, position, ..*self }
    }
}

pub struct Seen {
    /// What's open: the name of the file, for example.
    pub key: String,
    pub sample: Sample,
    /// The last jump, and where it was before.
    pub jump: Option<(Moment, f64)>,
}

#[derive(Default)]
pub struct Tracker {
    current: Option<Session>,
    // These can come before the session starts, or later.
    about: Option<(String, About)>,
    tracks: Option<(String, Tracks)>,
    themes: Option<(String, Vec<Theme>)>,
    /// What had a long pause. It starts again when it goes on.
    left: Option<String>,
}

#[derive(Clone)]
struct Session {
    key: String,
    watch: Watch,
    first: Moment,
    last: Sample,
    paused_at: Option<Moment>,
    parts: Vec<(f64, f64)>,
    hours: BTreeMap<i64, f64>,
}

impl Tracker {
    pub fn is_playing(&self) -> bool {
        self.current.as_ref().is_some_and(|s| s.last.playing)
    }

    /// Gives back what was watched before, if that's over now.
    pub fn see(&mut self, seen: Seen) -> Option<Watch> {
        let Seen { key, sample, jump } = seen;
        let ended = match &self.current {
            Some(s) if s.key != key => self.finish(s.last.now, "file-change"),
            Some(s) if s.long_pause(sample.now).is_some() => {
                self.left = Some(key.clone());
                self.finish(sample.now, "")
            }
            _ => None,
        };
        let Some(s) = &mut self.current else {
            if !sample.paused || self.left.as_ref() != Some(&key) {
                self.left = None;
                self.start(key, sample);
            }
            return ended;
        };
        if let Some((at, from)) = jump.filter(|(at, _)| at.is_after(&s.last.now)) {
            s.step(Sample {
                now: at,
                position: from,
                playing: false,
                ..s.last
            });
        }
        s.step(sample);
        ended
    }

    /// Something else is loading, so this doesn't go on.
    pub fn hold(&mut self, now: Moment) {
        if let Some(s) = &mut self.current {
            s.step(Sample {
                playing: false,
                ..s.last.at(now)
            });
        }
    }

    /// `None` if there was nothing, or almost nothing.
    pub fn end(&mut self, now: Moment, reason: &'static str) -> Option<Watch> {
        self.left = None;
        let s = self.current.as_mut()?;
        if s.long_pause(now).is_none() {
            s.step(s.last.at(now));
        }
        self.finish(now, reason)
    }

    /// What it would be if it ended now.
    pub fn so_far(&self, now: Moment) -> Option<Watch> {
        let mut s = self.current.clone()?;
        if s.long_pause(now).is_none() {
            s.step(s.last.at(now));
        }
        Some(s.done(now, "recovered"))
    }

    fn start(&mut self, key: String, sample: Sample) {
        fn of<T: Clone + Default>(known: &Option<(String, T)>, key: &str) -> T {
            known
                .as_ref()
                .filter(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }
        let position = round(sample.position);
        self.current = Some(Session {
            watch: Watch {
                id: new_id(),
                start: sample.now.time,
                about: of(&self.about, &key),
                tracks: of(&self.tracks, &key),
                themes: of(&self.themes, &key),
                duration: sample.duration,
                first_position: position,
                furthest: position,
                ..Watch::default()
            },
            key,
            first: sample.now,
            last: sample,
            paused_at: sample.paused.then_some(sample.now),
            parts: Vec::new(),
            hours: BTreeMap::new(),
        });
    }

    fn finish(&mut self, now: Moment, reason: &'static str) -> Option<Watch> {
        let watch = self.current.take()?.done(now, reason);
        (watch.play >= SHORTEST).then_some(watch)
    }

    fn now_for(&mut self, key: &str) -> Option<&mut Watch> {
        self.current.as_mut().filter(|s| s.key == key).map(|s| &mut s.watch)
    }

    pub fn set_about(&mut self, key: String, about: About) {
        if let Some(watch) = self.now_for(&key) {
            // It could be on the list as something else by now.
            let rewatching = watch.about.rewatching || about.rewatching;
            watch.about = About {
                rewatching,
                ..about.clone()
            };
        }
        self.about = Some((key, about));
    }

    pub fn set_tracks(&mut self, key: String, mut tracks: Tracks) {
        tracks.chapters = short(tracks.chapters);
        if let Some(watch) = self.now_for(&key) {
            watch.tracks = tracks.clone();
        }
        self.tracks = Some((key, tracks));
    }

    pub fn set_themes(&mut self, key: String, themes: Vec<Theme>) {
        if let Some(watch) = self.now_for(&key) {
            watch.themes.clone_from(&themes);
        }
        self.themes = Some((key, themes));
    }

    /// The episode went on the user's list.
    pub fn set_saved(&mut self, id: u32, episode: u32) {
        let watch = self.current.as_mut().map(|s| &mut s.watch);
        if let Some(watch) = watch.filter(|w| w.about.id == id && w.about.episode.parse() == Ok(episode)) {
            watch.saved = true;
        }
    }

    /// These count if they were true at any time.
    pub fn set_around(&mut self, party: Option<&'static str>, on_discord: bool) {
        if let Some(s) = &mut self.current {
            if let Some(role) = party {
                s.watch.party = role.into();
            }
            s.watch.on_discord |= on_discord;
        }
    }
}

impl Session {
    // zero two best girl btw
    /// Counts what happened since the last sample.
    fn step(&mut self, new: Sample) {
        let old = std::mem::replace(&mut self.last, new);
        let time = new.now.awake_since(&old.now);
        let moved = new.position - old.position;
        if new.duration > 0.0 {
            self.watch.duration = new.duration;
        }
        if !old.playing {
            if moved.abs() > JUMP {
                self.seek(&old, &new, 0.0);
            }
        } else {
            let speed = old.speed.clamp(0.05, 16.0);
            let expected = time * speed;
            if moved >= -0.75 && moved <= expected * 1.1 + JUMP {
                let moved = moved.max(0.0);
                self.watch.content += moved;
                if moved > 0.0 {
                    self.add_part(old.position, new.position);
                    self.watch.furthest = self.watch.furthest.max(round(new.position));
                }
                self.play(&old, &new, time.min(moved / speed + 0.6));
            } else {
                self.play(&old, &new, time.min(2.0));
                self.seek(&old, &new, expected);
            }
            if time > 0.0 {
                let w = &mut self.watch;
                w.fastest = w.fastest.max(old.speed);
                w.slowest = if w.slowest == 0.0 {
                    old.speed
                } else {
                    w.slowest.min(old.speed)
                };
            }
        }
        if new.paused && !old.paused {
            self.watch.pauses += 1;
            self.paused_at = Some(new.now);
        } else if !new.paused {
            if let Some(at) = self.paused_at.take() {
                self.watch.paused += new.now.awake_since(&at);
            }
        }
    }

    /// `seconds` of the time between these two played.
    fn play(&mut self, old: &Sample, new: &Sample, seconds: f64) {
        const HOUR: i64 = 60 * 60 * 1000;
        self.watch.play += seconds;
        // From the end, in case the user changed the clock.
        let from = new.now.time - (new.now.since(&old.now) * 1000.0) as i64;
        for (hour, part) in spread(from, new.now.time, HOUR) {
            *self.hours.entry(hour * 60 * 60).or_default() += seconds * part;
        }
    }

    /// `expected` is how far it would be without the jump.
    fn seek(&mut self, old: &Sample, new: &Sample, expected: f64) {
        let w = &mut self.watch;
        let moved = new.position - old.position;
        let forward = moved > 0.0;
        let from = if forward {
            (old.position + expected).min(new.position)
        } else {
            old.position
        };
        if w.seeks.len() < MOST_SEEKS {
            let after = new.now.awake_since(&self.first);
            w.seeks.push((round(from), round(new.position), round(after)));
        }
        let to_start = new.position <= (w.duration * 0.03).max(5.0);
        if forward {
            w.seeks_forward += 1;
            w.skipped += moved - expected;
        } else if to_start && old.position >= (w.duration * 0.2).max(60.0) {
            w.restarts += 1;
        } else {
            w.seeks_back += 1;
            w.again -= moved;
        }
    }

    /// Adds a part that played, together with the ones it touches.
    fn add_part(&mut self, from: f64, to: f64) {
        self.parts.push((from, to));
        self.parts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        self.parts.dedup_by(|next, part| {
            let touches = next.0 <= part.1 + 1.0;
            if touches {
                part.1 = part.1.max(next.1);
            }
            touches
        });
        while self.parts.len() > MOST_PARTS {
            // The two with the least between them become one.
            let gap = |i: &usize| self.parts[i + 1].0 - self.parts[*i].1;
            let near = (0..self.parts.len() - 1).min_by(|a, b| gap(a).total_cmp(&gap(b)));
            let Some(i) = near else { return };
            self.parts[i].1 = self.parts.remove(i + 1).1;
        }
    }

    /// When a long pause was long enough to end this, and the seconds of it
    /// that count.
    fn long_pause(&self, now: Moment) -> Option<(i64, f64)> {
        let at = self.paused_at.filter(|at| now.since(at) >= LONG_PAUSE)?;
        let seconds = now.awake_since(&at).min(LONG_PAUSE);
        Some((at.time + (seconds * 1000.0) as i64, seconds))
    }

    fn done(self, now: Moment, reason: &'static str) -> Watch {
        let long_pause = self.long_pause(now);
        let mut w = self.watch;
        (w.end, w.reason) = (now.time, reason.into());
        if let Some((end, seconds)) = long_pause {
            (w.end, w.reason) = (end, "long-pause".into());
            w.paused += seconds;
        } else if let Some(at) = self.paused_at {
            w.paused += now.awake_since(&at);
        }
        w.end = w.end.max(w.start);
        w.last_position = round(self.last.position);
        if w.duration > 0.0 {
            let played: f64 = self.parts.iter().map(|(from, to)| to - from).sum();
            w.coverage = ((played / w.duration).min(1.0) * 1000.0).round() / 1000.0;
            w.completed = w.furthest >= w.duration * COMPLETED;
            w.reached_end = w.furthest >= w.duration * END;
        }
        for seconds in [
            &mut w.play,
            &mut w.content,
            &mut w.paused,
            &mut w.skipped,
            &mut w.again,
            &mut w.duration,
        ] {
            *seconds = round(*seconds);
        }
        w.played = self.parts.iter().map(|(from, to)| (round(*from), round(*to))).collect();
        let hours = self.hours.iter().map(|(hour, seconds)| (*hour, seconds.round() as i64));
        w.hours = hours.filter(|(_, seconds)| *seconds > 0).collect();
        w
    }
}

/// One digit behind the point is enough.
pub fn round(seconds: f64) -> f64 {
    (seconds * 10.0).round() / 10.0
}

pub fn new_id() -> String {
    hex(&random::<8>())
}

/// Files can have any number of chapters, with any names.
fn short(chapters: Vec<Chapter>) -> Vec<Chapter> {
    let mut chapters: Vec<_> = chapters
        .into_iter()
        .filter(|c| c.start >= 0.0)
        .take(MOST_CHAPTERS)
        .map(|c| Chapter {
            start: round(c.start),
            title: c.title.trim().chars().take(LONGEST_TITLE).collect(),
        })
        .collect();
    chapters.sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
    chapters
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player that says something whenever something changes, like mpv.
    struct Player {
        tracker: Tracker,
        key: &'static str,
        now: Sample,
        ended: Vec<Watch>,
    }

    fn player() -> Player {
        let now = Sample {
            now: Moment::now(),
            position: 0.0,
            duration: 1440.0,
            speed: 1.0,
            paused: false,
            playing: true,
        };
        let mut p = Player {
            tracker: Tracker::default(),
            key: "ep1.mkv",
            now,
            ended: Vec::new(),
        };
        p.see();
        p
    }

    impl Player {
        fn see(&mut self) {
            let seen = Seen {
                key: self.key.into(),
                sample: self.now,
                jump: None,
            };
            self.ended.extend(self.tracker.see(seen));
        }

        /// Goes on for this long, without saying anything.
        fn play(&mut self, seconds: f64) {
            self.now = self.now.at(self.now.now.later(seconds, 0.0));
        }

        fn jump(&mut self, to: f64) {
            let from = self.now.position;
            let at = self.now.now;
            // It takes a moment to arrive.
            self.now.now = at.later(0.2, 0.0);
            self.now.position = to;
            let seen = Seen {
                key: self.key.into(),
                sample: self.now,
                jump: Some((at, from)),
            };
            self.ended.extend(self.tracker.see(seen));
        }

        fn pause(&mut self, seconds: f64) {
            (self.now.paused, self.now.playing) = (true, false);
            self.see();
            self.play(seconds);
            (self.now.paused, self.now.playing) = (false, true);
            self.see();
        }

        fn end(mut self, reason: &'static str) -> Watch {
            self.tracker.end(self.now.now, reason).unwrap()
        }
    }

    #[track_caller]
    fn near(got: f64, wanted: f64) {
        assert!((got - wanted).abs() < 0.3, "{got} instead of {wanted}");
    }

    #[test]
    fn whole_episode() {
        let mut p = player();
        let about = About {
            id: 1,
            title: "Show".into(),
            episode: "1".into(),
            ..About::default()
        };
        p.tracker.set_about("ep0.mkv".into(), About::default());
        p.tracker.set_about("ep1.mkv".into(), about);
        p.tracker.set_saved(1, 2);
        assert!(!p.tracker.current.as_ref().unwrap().watch.saved);
        p.tracker.set_saved(1, 1);
        p.play(1440.0);
        let w = p.end("idle");
        near(w.play, 1440.0);
        near(w.content, 1440.0);
        assert_eq!((w.coverage, w.completed, w.reached_end), (1.0, true, true));
        assert_eq!((w.about.id, &*w.about.title, &*w.reason, w.saved), (1, "Show", "idle", true));
        assert_eq!((w.first_position, w.last_position, w.furthest), (0.0, 1440.0, 1440.0));
        assert_eq!(w.played, [(0.0, 1440.0)]);
        let hours: i64 = w.hours.iter().map(|(_, seconds)| seconds).sum();
        assert!((hours - 1440).abs() <= 1 && w.hours.iter().all(|(hour, _)| hour % 3600 == 0));
        assert_eq!(w.end - w.start, 1_440_000);
    }

    #[test]
    fn pause_sleep_and_freeze() {
        let mut p = player();
        p.play(300.0);
        p.pause(600.0);
        p.play(60.0);
        // Two hours asleep while it played.
        p.now.now = p.now.now.later(0.2, 7200.0);
        p.now.position += 0.2;
        p.see();
        p.play(60.0);
        p.see();
        // It hung for a minute.
        p.now.now = p.now.now.later(60.0, 0.0);
        p.see();
        let w = p.end("idle");
        near(w.play, 300.0 + 60.0 + 0.2 + 60.0 + 0.6);
        near(w.paused, 600.0);
        assert_eq!((w.pauses, w.completed, w.seeks.len()), (1, false, 0));
    }

    #[test]
    fn speed() {
        let mut p = player();
        p.now.speed = 2.0;
        p.see();
        p.play(720.0);
        let w = p.end("idle");
        near(w.play, 720.0);
        near(w.content, 1440.0);
        assert_eq!((w.fastest, w.completed), (2.0, true));
    }

    #[test]
    fn seeks() {
        let mut p = player();
        p.play(10.0);
        p.jump(100.0);
        p.play(1340.0);
        let w = p.end("idle");
        assert_eq!((w.seeks_forward, w.seeks_back, w.restarts), (1, 0, 0));
        assert_eq!(w.seeks, [(10.0, 100.0, 10.2)]);
        assert_eq!(w.played, [(0.0, 10.0), (100.0, 1440.0)]);
        near(w.skipped, 90.0);
        near(w.play, 1350.0);
        assert!((w.coverage - 1350.0 / 1440.0).abs() < 0.001);

        let mut p = player();
        p.play(700.0);
        p.jump(0.0);
        p.play(30.0);
        p.jump(10.0);
        p.play(10.0);
        let w = p.end("idle");
        assert_eq!((w.seeks_forward, w.seeks_back, w.restarts), (0, 1, 1));
        near(w.again, 20.0);
        near(w.furthest, 700.0);
        assert_eq!(w.played, [(0.0, 700.0)]);

        // During a pause, and more than anyone wants to know.
        let mut p = player();
        p.play(10.0);
        (p.now.paused, p.now.playing) = (true, false);
        p.see();
        for n in 0..100 {
            p.jump(20.0 + f64::from(n) * 2.0);
        }
        let w = p.end("idle");
        assert_eq!((w.seeks_forward, w.seeks.len()), (100, MOST_SEEKS));
        assert_eq!(w.played, [(0.0, 10.0)]);
    }

    /// The same rule as for the user's list.
    #[test]
    fn only_a_jump_completes_nothing() {
        let mut p = player();
        p.play(60.0);
        p.jump(1300.0);
        let w = p.end("mpv-closed");
        assert!(!w.completed && w.last_position == 1300.0);

        let mut p = player();
        p.play(60.0);
        p.jump(1100.0);
        p.play(60.0);
        assert!(p.end("idle").completed);
    }

    #[test]
    fn next_file() {
        let mut p = player();
        p.play(100.0);
        p.tracker.hold(p.now.now); // loading
        p.now.now = p.now.now.later(3.0, 0.0);
        (p.key, p.now.position) = ("ep2.mkv", 0.0);
        p.see();
        assert_eq!((p.ended.len(), &*p.ended[0].reason), (1, "file-change"));
        near(p.ended[0].play, 100.0);
        assert_eq!(p.ended[0].end - p.ended[0].start, 100_000);

        // Too short to be worth anything
        p.play(2.0);
        assert!(p.tracker.end(p.now.now, "idle").is_none());
    }

    #[test]
    fn long_pause() {
        let mut p = player();
        p.play(50.0);
        // Closing it the next day changes nothing, and neither does sleep.
        (p.now.paused, p.now.playing) = (true, false);
        p.see();
        let w = p.tracker.so_far(p.now.now.later(20_000.0, 0.0)).unwrap();
        assert_eq!((&*w.reason, w.end - w.start), ("long-pause", 7_250_000));
        near(w.paused, LONG_PAUSE);
        let w = p.tracker.so_far(p.now.now.later(60.0, 20_000.0)).unwrap();
        assert_eq!((&*w.reason, w.end - w.start), ("long-pause", 110_000));

        // Something else changes, and it's still paused.
        p.now.now = p.now.now.later(LONG_PAUSE + 10.0, 0.0);
        p.see();
        assert_eq!((p.ended.len(), &*p.ended[0].reason), (1, "long-pause"));
        near(p.ended[0].play, 50.0);
        p.see();
        assert!(p.tracker.current.is_none());
        (p.now.paused, p.now.playing) = (false, true);
        p.see();
        p.play(20.0);
        let w = p.end("idle");
        near(w.play, 20.0);
        assert_eq!((w.first_position, w.pauses), (50.0, 0));

        // The first thing that's heard is that it goes on.
        let mut p = player();
        p.play(50.0);
        p.pause(LONG_PAUSE + 10.0);
        p.play(20.0);
        assert_eq!((p.ended.len(), &*p.ended[0].reason), (1, "long-pause"));
        near(p.end("idle").play, 20.0);
    }

    /// What's saved for a crash doesn't change anything.
    #[test]
    fn so_far() {
        let mut p = player();
        for _ in 0..10 {
            p.play(60.0);
            let w = p.tracker.so_far(p.now.now).unwrap();
            assert_eq!(&*w.reason, "recovered");
            near(w.play, w.last_position);
        }
        near(p.end("idle").play, 600.0);
    }

    #[test]
    fn long_lists() {
        let mut p = player();
        let chapter = |n: usize| Chapter {
            start: (100 - n) as f64,
            title: " A very long title that goes on and on and on and on".into(),
        };
        let tracks = Tracks {
            chapters: (0..100).map(chapter).collect(),
            ..Tracks::default()
        };
        p.tracker.set_tracks("ep1.mkv".into(), tracks);
        p.now.duration = 100_000.0;
        for n in 0..300 {
            p.play(1.0);
            p.jump(f64::from(n) * 10.0 + 20.0);
        }
        p.play(5.0);
        let w = p.end("idle");
        assert_eq!((w.tracks.chapters.len(), w.played.len()), (MOST_CHAPTERS, MOST_PARTS));
        assert!(w.tracks.chapters.is_sorted_by_key(|c| c.start as i64));
        assert_eq!(&*w.tracks.chapters[0].title, "A very long title that goes on and on an");
    }
}
