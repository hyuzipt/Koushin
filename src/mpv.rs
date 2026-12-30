//! Listens to mpv through its JSON IPC: one JSON object per line.
//!
//! mpv is asked to report when one of the properties below changes. The
//! position changes all the time, so it's only asked for when playback jumps,
//! stops or goes on, and counted from there.
//!
//! For statistics it's also asked once about the chapters and languages of
//! every file.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::episodes::is_video;
use crate::stats::{self, Chapter, Moment, Tracks};
use crate::text::decode;
use crate::torbox;

/// mpv reports them in this order. The name comes last, so everything else
/// about a new file is known by then.
const PROPERTIES: [&str; 8] = [
    "media-title",
    "duration",
    "working-directory",
    "path",
    "pause",
    "core-idle",
    "speed",
    "filename",
];

#[derive(Debug, Clone)]
pub struct State {
    filename: String,
    media_title: String,
    /// Where the file is, from `started_in` if it doesn't say all of it.
    path: String,
    started_in: String,
    /// Everything was reported once. Before that, half of it is missing.
    complete: bool,
    /// Not while mpv is still opening the file.
    pub loaded: bool,
    /// In seconds. 0 until the file has loaded.
    pub duration: f64,
    pub paused: bool,
    /// Not playing right now: paused, loading or waiting for the network.
    idle: bool,
    pub speed: f64,
    /// Where it was at `at`. `None` until mpv has said it for this file.
    position: Option<f64>,
    at: Moment,
    /// It's on its way to another position.
    pub seeking: bool,
    /// It arrived there, but hasn't said where that is.
    landed: bool,
    /// The last jump, and where it was before.
    pub jump: Option<(Moment, f64)>,
    asked_for_tracks: bool,
    chapters: Vec<Chapter>,
}

impl Default for State {
    fn default() -> Self {
        State {
            filename: String::new(),
            media_title: String::new(),
            path: String::new(),
            started_in: String::new(),
            complete: false,
            loaded: true,
            duration: 0.0,
            paused: false,
            idle: true,
            speed: 1.0,
            position: None,
            at: Moment::now(),
            seeking: false,
            landed: false,
            jump: None,
            asked_for_tracks: false,
            chapters: Vec::new(),
        }
    }
}

impl State {
    /// The name to read the show from, or `None` when nothing is open.
    pub fn name(&self) -> Option<String> {
        match torbox::name(&self.path) {
            torbox::Name::Known(name) => return Some(name),
            torbox::Name::Unknown => return None,
            torbox::Name::None => {}
        }
        let mut name = real_name(&self.filename);
        if self.is_stream() && !name.is_empty() {
            let address = is_address(&name);
            let file = echidna::parse(&name);
            let empty = file.episode.is_none() && file.year.is_none() && file.group.is_empty() && file.resolution.is_empty();
            let title = echidna::parse(self.title());
            if (address || empty) && title.episode.is_some() && !title.title.is_empty() {
                return Some(self.title().into());
            }
            if address && empty {
                return None;
            }
        }
        if name.is_empty() {
            name = self.title().into();
        }
        let low = name.to_lowercase();
        // mpv's own screen when no file is open
        let own = low.is_empty() || low == "mpv" || low.starts_with("mpv v");
        (!own).then_some(name)
    }

    /// The link, if TorBox has to say what's behind it.
    pub fn unknown_link(&self) -> Option<&str> {
        matches!(torbox::name(&self.path), torbox::Name::Unknown).then_some(&self.path)
    }

    /// What mpv shows as the title. Without a real one it repeats the link,
    /// and that can have a secret token in it.
    pub fn title(&self) -> &str {
        let title = self.media_title.trim();
        let link = title.contains("://") || self.is_stream() && title == self.filename.trim();
        if link {
            ""
        } else {
            title
        }
    }

    /// The folder of the file. `None` for streams.
    pub fn folder(&self) -> Option<PathBuf> {
        if self.path.is_empty() || self.is_stream() {
            return None;
        }
        // A whole path replaces the folder that it's added to.
        Path::new(&self.started_in).join(&self.path).parent().map(Path::to_path_buf)
    }

    pub fn is_stream(&self) -> bool {
        self.path.contains("://")
    }

    pub fn is_playing(&self) -> bool {
        !self.idle && !self.paused
    }

    pub fn position(&self) -> Option<f64> {
        let mut now = self.position?;
        if self.is_playing() {
            now += Moment::now().awake_since(&self.at) * self.speed;
        }
        Some(if self.duration > 0.0 { now.min(self.duration) } else { now })
    }
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    event: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    data: Value,
    #[serde(default)]
    request_id: i64,
}

// The numbers of what's asked.
const POSITION: i64 = 100;
const CHAPTERS: i64 = 101;
const TRACKS: i64 = 102;

fn question(property: &str, id: i64) -> Value {
    json!({"command": ["get_property", property], "request_id": id})
}

// mpv is goated
/// Follows mpv until it closes, and calls `changed` after every change.
pub fn listen(pipe: impl Read + Write, mut changed: impl FnMut(&State)) -> io::Result<()> {
    let mut pipe = BufReader::new(pipe);
    for (i, name) in PROPERTIES.iter().enumerate() {
        send(pipe.get_mut(), json!({"command": ["observe_property", i + 1, name]}))?;
    }
    let mut state = State::default();
    let mut news = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        if pipe.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if let Ok(message) = serde_json::from_slice::<Message>(&line) {
            match state.update(message) {
                Update::Nothing => {}
                Update::Changed => news = true,
                Update::Moved => send(pipe.get_mut(), question("time-pos", POSITION))?,
                Update::Tracks(tracks) => {
                    let state = state.clone();
                    torbox::after(&state.path.clone(), move || {
                        if let Some(name) = state.name() {
                            stats::tracks(name, tracks);
                        }
                    });
                }
            }
            if stats::on() && state.wants_tracks() {
                state.asked_for_tracks = true;
                send(pipe.get_mut(), question("chapter-list", CHAPTERS))?;
                send(pipe.get_mut(), question("track-list", TRACKS))?;
            }
        }
        // Several changes often come at once.
        if news && state.complete && pipe.buffer().is_empty() {
            news = false;
            changed(&state);
        }
    }
}

fn send(pipe: &mut impl Write, command: Value) -> io::Result<()> {
    let mut line = command.to_string();
    line.push('\n');
    pipe.write_all(line.as_bytes())
}

enum Update {
    Nothing,
    Changed,
    /// The position has to be asked for.
    Moved,
    Tracks(Tracks),
}

impl State {
    fn update(&mut self, m: Message) -> Update {
        match m.request_id {
            POSITION => {
                // Not known while a file is loading.
                self.position = m.data.as_f64().map(|p| p.max(0.0)).or(self.position);
                self.at = Moment::now();
                if self.landed {
                    (self.seeking, self.landed) = (false, false);
                }
                return Update::Changed;
            }
            CHAPTERS => {
                self.chapters = read_chapters(&m.data);
                return Update::Nothing;
            }
            TRACKS => {
                let mut tracks = read_tracks(&m.data);
                tracks.chapters = std::mem::take(&mut self.chapters);
                return Update::Tracks(tracks);
            }
            _ => {}
        }
        let text = || m.data.as_str().unwrap_or_default().to_string();
        match (m.event.as_str(), m.name.as_str()) {
            // After a seek, or when a file starts.
            ("playback-restart", _) => {
                self.landed = self.seeking;
                return Update::Moved;
            }
            ("seek", _) => {
                if let Some(position) = self.position().filter(|_| !self.seeking) {
                    self.seeking = true;
                    self.jump = Some((Moment::now(), position));
                }
                return Update::Nothing;
            }
            ("start-file", _) => {
                self.loaded = false;
                self.position = None;
                (self.seeking, self.landed, self.jump) = (false, false, None);
                self.asked_for_tracks = false;
            }
            ("file-loaded", _) => self.loaded = true,
            ("property-change", "filename") => {
                self.filename = text();
                self.complete = true; // the last of PROPERTIES
            }
            ("property-change", "media-title") => self.media_title = text(),
            ("property-change", "path") => self.path = text(),
            ("property-change", "working-directory") => self.started_in = text(),
            ("property-change", "duration") => self.duration = m.data.as_f64().unwrap_or(0.0).max(0.0),
            ("property-change", "pause") => {
                self.stop_the_clock();
                self.paused = m.data.as_bool().unwrap_or(false);
                return Update::Moved;
            }
            ("property-change", "core-idle") => {
                self.stop_the_clock();
                self.idle = m.data.as_bool().unwrap_or(true);
                return Update::Moved;
            }
            ("property-change", "speed") => {
                self.stop_the_clock();
                self.speed = m.data.as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
                return Update::Moved;
            }
            _ => return Update::Nothing,
        }
        Update::Changed
    }

    /// Keeps the position right when the way it's counted changes.
    fn stop_the_clock(&mut self) {
        self.position = self.position();
        self.at = Moment::now();
    }

    /// They're only known once it plays.
    fn wants_tracks(&self) -> bool {
        !self.asked_for_tracks
            && self.complete
            && self.loaded
            && self.position.is_some()
            && (self.unknown_link().is_some() || self.name().is_some())
    }
}

fn read_chapters(list: &Value) -> Vec<Chapter> {
    let chapter = |c: &Value| {
        Some(Chapter {
            start: c["time"].as_f64()?,
            title: c["title"].as_str().unwrap_or_default().into(),
        })
    };
    list.as_array().into_iter().flatten().filter_map(chapter).collect()
}

fn read_tracks(list: &Value) -> Tracks {
    let on = |kind: &str| {
        let all = list.as_array().into_iter().flatten();
        // There can be two subtitles at once. The main one has a 0.
        all.filter(|t| t["type"] == kind && t["selected"] == true)
            .min_by_key(|t| t["main-selection"].as_i64())
    };
    let language = |track: &Value| track["lang"].as_str().unwrap_or_default().trim().to_lowercase();
    Tracks {
        chapters: Vec::new(),
        audio: on("audio").map(language).unwrap_or_default(),
        subtitles: on("sub").map(language).unwrap_or_default(),
        has_subtitles: on("sub").is_some(),
    }
}

/// The end of a link that isn't a file, like "requestdl" or "82b584e3-2fc3".
fn is_address(name: &str) -> bool {
    let name = [".m3u8", ".mpd"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    !is_video(name) && !name.contains([' ', '.', '_'])
}

/// The file name behind a link. TorBox, Real-Debrid and others play from an
/// address like `82b584e3-...?token=...&filename=Show.S01E01.mkv`.
fn real_name(name: &str) -> String {
    let name = name.trim();
    let Some((before, query)) = name.split_once('?') else {
        return name.to_string();
    };
    // Without the token, which isn't part of any name.
    named(query).unwrap_or_else(|| before.to_string())
}

/// The file name in the part of a link after the "?".
pub fn named(query: &str) -> Option<String> {
    ["filename", "file_name", "name"].iter().find_map(|key| {
        let mut parts = query.split('&').filter_map(|part| part.split_once('='));
        let (_, v) = parts.find(|(k, _)| k == key)?;
        // Some of them encode it twice.
        let v = decode(&decode(v)).trim().to_string();
        (!v.is_empty()).then_some(v)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(name: &str, data: Value) -> Message {
        Message {
            event: "property-change".into(),
            name: name.into(),
            data,
            request_id: 0,
        }
    }

    #[test]
    fn names_behind_links() {
        for (name, want) in [
            ("[Kumo] Show - 05.mkv", "[Kumo] Show - 05.mkv"),
            (
                "82b584e3?token=abc&filename=Neon.Genesis.Evangelion.S01E01.mkv",
                "Neon.Genesis.Evangelion.S01E01.mkv",
            ),
            ("x?filename=%5BKumo%5D%20Show%20-%2005.mkv", "[Kumo] Show - 05.mkv"),
            ("x?filename=%255BKumo%255D+Show+-+05.mkv&token=1", "[Kumo] Show - 05.mkv"),
            ("video.mkv?token=secret", "video.mkv"),
            ("x?name=&file_name=Show.mkv", "Show.mkv"),
            ("x?filename=100%", "100%"),
        ] {
            assert_eq!(real_name(name), want, "{name}");
        }
    }

    #[test]
    fn nothing_open() {
        let mut s = State::default();
        assert_eq!(s.name(), None);
        s.update(change("media-title", json!("mpv v0.41.0")));
        assert_eq!(s.name(), None);
        s.update(change("filename", json!("a.mkv")));
        assert_eq!(s.name().as_deref(), Some("a.mkv"));
        s.update(change("filename", Value::Null));
        assert_eq!(s.name(), None);
    }

    #[test]
    fn links() {
        let name = |filename: &str, title: &str| {
            let mut s = State::default();
            s.update(change("path", json!(format!("https://api.example.com/{filename}"))));
            s.update(change("media-title", json!(title)));
            s.update(change("filename", json!(filename)));
            assert!(!s.title().contains("secret"));
            s.name()
        };
        let api = "requestdl?token=secret&file_id=5";
        for (filename, title, want) in [
            (api, "Show S01E05 - Hello?", Some("Show S01E05 - Hello?")),
            ("82b584e3-2fc3", "[Kumo] Show - 05.mkv", Some("[Kumo] Show - 05.mkv")),
            ("master.m3u8", "Show - 05", Some("Show - 05")),
            ("stream.mkv", "Show - 05", Some("Show - 05")),
            // It doesn't say which show or episode.
            (api, api, None),
            (api, "", None),
            (api, "The Beginning", None),
            (api, "Episode 5", None),
            // The file name is better.
            ("Show.S01E05.mkv", "Other - 07", Some("Show.S01E05.mkv")),
            ("Some.Movie.2019.1080p.mkv", "Part - 01", Some("Some.Movie.2019.1080p.mkv")),
            ("x?token=secret&filename=Show+-+05.mkv", "Other - 07", Some("Show - 05.mkv")),
            ("Some.Movie.mkv", "Encoded by Kumo", Some("Some.Movie.mkv")),
        ] {
            assert_eq!(name(filename, title).as_deref(), want, "{filename}, {title}");
        }
    }

    #[test]
    fn folders() {
        let folder = |path: &str| {
            let mut s = State::default();
            s.update(change("working-directory", json!("C:\\Anime")));
            s.update(change("path", json!(path)));
            s.folder()
        };
        for (path, want) in [
            ("D:\\Show\\01.mkv", "D:\\Show"),
            ("01.mkv", "C:\\Anime"),
            ("Show\\01.mkv", "C:\\Anime\\Show"),
        ] {
            assert_eq!(folder(path), Some(want.into()), "{path}");
        }
        assert_eq!(folder("https://example.com/01.mkv"), None);
        assert_eq!(folder(""), None);
    }

    #[test]
    fn a_new_file_starts_over() {
        let event = |name: &str| Message {
            event: name.into(),
            name: String::new(),
            data: Value::Null,
            request_id: 0,
        };
        let mut s = State::default();
        s.update(change("filename", json!("a.mkv")));
        s.update(change("duration", json!(1400.0)));
        s.update(Message {
            event: String::new(),
            name: String::new(),
            data: json!(700.0),
            request_id: POSITION,
        });
        assert_eq!((s.position(), s.loaded), (Some(700.0), true));
        s.update(event("start-file"));
        assert_eq!((s.position(), s.loaded), (None, false));
        s.update(change("filename", json!("b.mkv")));
        s.update(event("file-loaded"));
        // mpv doesn't say it again when the next file is just as long.
        assert_eq!((s.position(), s.loaded, s.duration), (None, true, 1400.0));
    }

    #[test]
    fn the_position_goes_on_only_while_playing() {
        let mut s = State {
            position: Some(10.0),
            duration: 100.0,
            idle: false,
            speed: 2.0,
            ..State::default()
        };
        // Asleep for an hour, which doesn't count.
        s.at = s.at.earlier(5.0, 3600.0);
        assert!((s.position().unwrap() - 20.0).abs() < 0.1);
        s.update(change("pause", json!(true)));
        s.at = s.at.earlier(5.0, 0.0);
        assert!((s.position().unwrap() - 20.0).abs() < 0.1);
        s.update(change("pause", json!(false)));
        s.at = s.at.earlier(50.0, 0.0);
        assert_eq!(s.position(), Some(100.0));
    }

    #[test]
    fn jumps() {
        let event = |name: &str| Message {
            event: name.into(),
            name: String::new(),
            data: Value::Null,
            request_id: 0,
        };
        let answer = |position: f64| Message {
            event: String::new(),
            name: String::new(),
            data: json!(position),
            request_id: POSITION,
        };
        let mut s = State::default();
        // Files can begin with one, and that isn't a jump.
        s.update(event("start-file"));
        s.update(event("seek"));
        assert!(!s.seeking && s.jump.is_none());
        s.update(answer(100.0));
        s.update(event("seek"));
        s.update(event("seek")); // two at once are one
        s.update(answer(190.0)); // on its way
        assert!(s.seeking);
        s.update(event("playback-restart"));
        s.update(answer(200.0));
        assert!(!s.seeking);
        assert_eq!((s.jump.map(|j| j.1), s.position()), (Some(100.0), Some(200.0)));
    }

    #[test]
    fn languages_and_chapters() {
        let tracks = json!([
            {"type": "video", "id": 1, "selected": true},
            {"type": "audio", "id": 1, "lang": "eng", "selected": false},
            {"type": "audio", "id": 2, "lang": "JPN", "selected": true, "main-selection": 0},
            {"type": "sub", "id": 1, "lang": "spa", "selected": true, "main-selection": 1},
            {"type": "sub", "id": 2, "lang": "eng", "selected": true, "main-selection": 0},
        ]);
        let t = read_tracks(&tracks);
        assert_eq!((&*t.audio, &*t.subtitles, t.has_subtitles), ("jpn", "eng", true));
        // Without a language, and without anything
        let t = read_tracks(&json!([{"type": "sub", "id": 1, "selected": true}]));
        assert_eq!((&*t.subtitles, t.has_subtitles), ("", true));
        assert_eq!(read_tracks(&Value::Null), Tracks::default());

        let chapters = read_chapters(&json!([{"time": 0.0, "title": "Intro"}, {"title": "?"}, {"time": 90.5}]));
        let chapters: Vec<_> = chapters.iter().map(|c| (c.start, &*c.title)).collect();
        assert_eq!(chapters, [(0.0, "Intro"), (90.5, "")]);
    }
}
