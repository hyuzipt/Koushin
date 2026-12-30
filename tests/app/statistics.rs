//! What's recorded, in the files the way they are on the disk.

use std::fs::{self, File};
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows_sys::Win32::UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, WM_ENDSESSION, WM_POWERBROADCAST};

use crate::anilist::until_on_list;
use crate::party;
use crate::programs::*;
use crate::relay::Relay;
use crate::site::Site;

#[path = "../../src/windows/cipher.rs"]
#[allow(dead_code)]
pub mod cipher;

pub const KEY: &str = "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20";

/// Someone who is signed in to AniList, and has statistics.
fn start(test: &str) -> Koushin {
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    let settings = json!({"access_token": test, "username": "someone", "user_id": 7, "discord_rpc": true,
        "anilist_tracking": true});
    fs::write(folder(test).join("auth.json"), settings.to_string()).unwrap();
    Koushin(command.env("KOUSHIN_STATS_KEY", KEY).spawn().unwrap())
}

fn new(test: &str) -> Koushin {
    let _ = fs::remove_dir_all(folder(test));
    start(test)
}

fn state(test: &str) -> PathBuf {
    folder(test).join(".state")
}

pub fn events(test: &str) -> Vec<Value> {
    let key: Vec<u8> = (1..=32).collect();
    let cipher = cipher::Cipher::new(&key.try_into().unwrap());
    let mut events = Vec::new();
    for file in fs::read_dir(state(test)).unwrap().flatten() {
        let name = file.file_name().into_string().unwrap();
        if !name.starts_with('2') {
            continue;
        }
        let data = fs::read(file.path()).unwrap();
        let (head, mut rest) = data.split_at(8);
        assert_eq!(head, b"KSTA\x01\x01\x01\0");
        while let Some((length, more)) = rest.split_first_chunk() {
            let (entry, next) = more.split_at(u32::from_le_bytes(*length) as usize);
            let (nonce, text) = entry.split_first_chunk().unwrap();
            events.push(serde_json::from_slice(&cipher.open(nonce, head, text).unwrap()).unwrap());
            rest = next;
        }
        assert!(rest.is_empty());
    }
    events.sort_by_key(|e: &Value| e["s"].as_u64());
    for (n, e) in events.iter().enumerate() {
        assert_eq!((&e["s"], &e["v"]), (&json!(n + 1), &json!(1)));
    }
    events
}

fn kinds(events: &[Value]) -> Vec<&str> {
    events.iter().map(|e| e["k"].as_str().unwrap()).collect()
}

fn first<'a>(events: &'a [Value], kind: &str) -> &'a Value {
    let mut all = events.iter();
    all.find(|e| e["k"] == kind)
        .unwrap_or_else(|| panic!("no {kind} in {:?}", kinds(events)))
}

/// Shorter ones don't count.
fn watch_for_a_while() {
    thread::sleep(Duration::from_millis(5500));
}

#[test]
fn an_evening() {
    let test = "stats-evening";
    let discord = Discord::open(test);
    let koushin = new(test);
    let mut mpv = Mpv::open(test, "[Group] Long Show - 05 (1080p).mkv", 100.0);
    mpv.answer_tracks();
    discord.until("Episode 5/24", true);
    watch_for_a_while();
    mpv.seek(1200.0);
    until_on_list(test, 7, "CURRENT", 5);
    koushin.click(TOGGLE_PROFILE);
    discord.next();
    mpv.next_file("Long Show - 06.mkv");
    mpv.answer_tracks();
    discord.until("Episode 6/24", true);
    drop(mpv);
    while !discord.next().is_null() {}
    koushin.quit();

    let events = events(test);
    let mut wanted = vec![
        "app.start",
        "mpv.connect",
        "anilist.match",
        "anilist.sync",
        "setting",
        "watch",
        "anilist.match",
        "mpv.disconnect",
        "app.stop",
    ];
    let mut got = kinds(&events);
    // AniList can be a bit faster or slower.
    wanted.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, wanted);
    assert_eq!(events[0]["app"]["ver"], env!("CARGO_PKG_VERSION"));
    assert_eq!(first(&events, "setting")["set"], json!({"key": "show_profile", "on": true}));
    let saved = &first(&events, "anilist.sync")["al"];
    let what = json!({"uid": 7, "ani": 7, "ep": 5, "total": 24, "how": "auto", "st1": "CURRENT", "ok": true});
    assert_eq!(saved, &what);
    let found = &first(&events, "anilist.match")["al"];
    assert_eq!((&found["ani"], &found["how"]), (&json!(7), &json!("auto")));

    let w = &first(&events, "watch")["w"];
    let about = [
        ("ani", json!(7)),
        ("title", json!("Long Show")),
        ("ptitle", json!("Long Show")),
        ("ep", json!("5")),
        ("total", json!(24)),
        ("group", json!("Group")),
        ("res", json!("1080p")),
        ("file", json!("[Group] Long Show - 05 (1080p).mkv")),
        ("src", json!("local")),
        ("how", json!("auto")),
        ("alang", json!("jpn")),
        ("slang", json!("eng")),
        ("subs", json!(true)),
        ("rpc", json!(true)),
        ("sync", json!(true)),
        ("why", json!("file-change")),
        ("skf", json!(1)),
        ("dur", json!(1400.0)),
        ("p0", json!(100.0)),
        (
            "chapters",
            json!([{"t": 0.0, "title": "Intro"}, {"t": 90.0, "title": "Part A"}]),
        ),
    ];
    for (name, value) in about {
        assert_eq!(w[name], value, "{name} in {w}");
    }
    let play = w["play"].as_f64().unwrap();
    assert!((5.0..15.0).contains(&play), "{w}");
    assert_eq!(
        (w["played"].as_array().unwrap().len(), &w["seeks"][0][1]),
        (2, &json!(1200.0))
    );

    let stop = &events.last().unwrap()["app"];
    assert_eq!(stop["why"], "exit");
    assert!(stop["mpv"].as_f64() <= stop["sec"].as_f64());
    // Only the month is left. The folder is hidden, and nothing in it can be read.
    let files: Vec<_> = fs::read_dir(state(test)).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::metadata(state(test)).unwrap().file_attributes() & 2, 2);
    let data = fs::read(files[0].path()).unwrap();
    assert!(!data.windows(4).any(|w| w == b"Long"));
    let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap_or_default();
    let on = concat!("stats: on (", env!("CARGO_PKG_VERSION"), ")");
    assert!(
        log.contains(on) && log.matches("stats").count() == 1 && !log.contains(KEY),
        "{log}"
    );
}

/// TorBox says what the file is called.
#[test]
fn torbox() {
    let test = "stats-torbox";
    let torbox = Site::open(|what, _| {
        thread::sleep(Duration::from_millis(500)); // the tracks are faster
        if what.contains("file_id=5") {
            return (500, String::new());
        }
        let link = "https://cdn.example.com/82b5?token=other&filename=Some%20Movie%20%282020%29%20%281080p%29.mkv";
        (200, json!({"success": true, "data": link}).to_string())
    });
    let discord = Discord::open(test);
    let _ = fs::remove_dir_all(folder(test));
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    command.env("KOUSHIN_STATS_KEY", KEY).env("KOUSHIN_TORBOX", &torbox.address);
    let koushin = Koushin(command.spawn().unwrap());
    let link = |file: u32| {
        let api = format!("{}/v1/api/torrents/requestdl", torbox.address);
        format!("{api}?token=secret&torrent_id=1&file_id={file}&redirect=true")
    };
    let mut mpv = Mpv::open(test, "Long Show - 04.mkv", 100.0);
    mpv.answer_tracks();
    discord.until("Episode 4/24", true);
    mpv.next_file(&link(1));
    mpv.answer_tracks();
    assert_eq!(discord.until("Episode 1/1", true)["name"], "Some Movie");
    watch_for_a_while();
    // Without an answer, the title is better than nothing.
    mpv.next_file(&link(5));
    mpv.answer_tracks();
    mpv.change("media-title", json!("Long Show S01E05 - Hello"));
    discord.until("Episode 5/24", true);
    koushin.quit();

    let ask =
        |file| format!("GET /v1/api/torrents/requestdl?token=secret&torrent_id=1&file_id={file}&redirect=false&append_name=true");
    assert_eq!(torbox.asked(), [ask(1), ask(5)]);
    let events = events(test);
    let w = &first(&events, "watch")["w"];
    assert_eq!(
        (&w["file"], &w["alang"]),
        (&json!("Some Movie (2020) (1080p).mkv"), &json!("jpn"))
    );
    assert!(!json!(events).to_string().contains("secret"));
    let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap();
    assert!(
        log.contains("TorBox: the site answered 500") && !log.contains("secret"),
        "{log}"
    );
}

#[test]
fn a_crash() {
    let test = "stats-crash";
    let koushin = new(test);
    let mut mpv = Mpv::open(test, "Long Show - 05.mkv", 100.0);
    mpv.answer_tracks();
    watch_for_a_while();
    // The computer goes to sleep, and then the power goes out.
    let id = koushin.0.id();
    let file = state(test).join("session.dat");
    let written = || fs::metadata(&file).unwrap().modified().unwrap();
    let before = written();
    tell(WM_POWERBROADCAST, PBT_APMSUSPEND as usize, |pid| pid == id);
    let end = Instant::now() + Duration::from_secs(5);
    while written() == before {
        assert!(Instant::now() < end, "nothing was saved");
        thread::sleep(Duration::from_millis(20));
    }
    tell(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, |pid| pid == id);
    drop(koushin); // killed
    drop(mpv);

    start(test).quit();
    let events = events(test);
    let new = events.iter().position(|e| e["k"] == "watch").unwrap();
    assert_eq!(kinds(&events)[new..], ["watch", "app.unclean", "app.start", "app.stop"]);
    let w = &events[new]["w"];
    assert_eq!(
        (&w["why"], &w["ani"], &w["alang"]),
        (&json!("recovered"), &json!(7), &json!("jpn"))
    );
    assert!(w["play"].as_f64().unwrap() >= 5.0);
    assert!(!file.exists());
}

/// It doesn't wait for anyone to click "Quit".
#[test]
fn windows_shuts_down() {
    let test = "stats-shutdown";
    let mut koushin = new(test);
    let mpv = Mpv::open(test, "Long Show - 05.mkv", 100.0);
    watch_for_a_while();
    let id = koushin.0.id();
    tell(WM_ENDSESSION, 1, |pid| pid == id);
    let end = Instant::now() + Duration::from_secs(5);
    while state(test).join("session.dat").exists() || kinds(&events(test)).last() != Some(&"app.stop") {
        assert!(Instant::now() < end, "nothing was saved");
        thread::sleep(Duration::from_millis(50));
    }
    let _ = koushin.0.kill();
    drop(mpv);
    let events = events(test);
    assert_eq!(first(&events, "watch")["w"]["why"], "app-exit");
}

#[test]
fn a_party() {
    let (one, two) = ("stats-host", "stats-viewer");
    let relay = Relay::open();
    let discord = Discord::open(two);
    let start = |test| {
        party::start(test, &relay, "127.0.0.1:0"); // only makes the settings
        Koushin(
            party::command(test, &relay, "127.0.0.1:0")
                .env("KOUSHIN_STATS_KEY", KEY)
                .spawn()
                .unwrap(),
        )
    };
    let (first_one, second) = (start(one), start(two));
    let mut mpv = Mpv::open(one, "Long Show - 05.mkv", 100.0);
    let code = party::host(&first_one, one, &relay);
    party::join(&second, two, &code);
    discord.until("Episode 5/24", true);
    watch_for_a_while();
    mpv.seek(1200.0);
    until_on_list(two, 7, "CURRENT", 5);
    drop(mpv);
    while !discord.next().is_null() {}
    first_one.quit();
    second.quit();

    let (host, viewer) = (events(one), events(two));
    for (events, role, other, reason) in [
        (&host, "host", 8, "ended"),
        (&viewer, "viewer", 7, "closed: The host ended the watch party."),
    ] {
        assert_eq!(first(events, "party.start")["p"], json!({"role": role, "code": code}));
        let end = &first(events, "party.end")["p"];
        println!("{events:#?}"); // only shown when it fails
        assert_eq!(end["why"], reason);
        let what = (&end["role"], &end["people"][0]["id"], end["people"].as_array().unwrap().len());
        assert_eq!(what, (&json!(role), &json!(other), 1));
        let w = &first(events, "watch")["w"];
        assert_eq!((&w["party"], &w["ani"], &w["ep"]), (&json!(role), &json!(7), &json!("5")));
        assert_eq!((&w["with"][0]["id"], &w["skf"]), (&json!(other), &json!(1)), "{w}");
        assert!(w["with"][0]["sec"].as_f64().unwrap() > 4.0, "{w}");
    }
    assert_eq!(first(&host, "party.end")["p"]["peak"], 1);
    assert_eq!(first(&viewer, "watch")["w"]["src"], "party");
    assert_eq!(first(&viewer, "anilist.sync")["al"]["how"], "party");
    assert_eq!(first(&viewer, "feature")["f"], "join-page");
}

/// With a real mpv, like the ones in playback.rs. The video needs a minute.
#[test]
#[ignore = "needs mpv and a video"]
fn real_mpv() {
    let test = "stats-real";
    let discord = Discord::open(test);
    let koushin = new(test);
    let file = std::env::var("KOUSHIN_FILE").unwrap();
    let mut mpv = Koushin(
        Command::new(std::env::var("KOUSHIN_MPV").unwrap())
            .args(["--no-config", "--vo=null", "--ao=null", "--no-terminal", "--idle"])
            .arg(format!("--input-ipc-server={}", mpv_name(test)))
            .arg(&file)
            .spawn()
            .unwrap(),
    );
    discord.next();
    let mut remote = File::options().read(true).write(true).open(mpv_name(test)).unwrap();
    let mut command = |c: Value| remote.write_all(format!("{}\n", json!({"command": c})).as_bytes()).unwrap();
    thread::sleep(Duration::from_secs(4));
    command(json!(["seek", 30, "absolute", "exact"]));
    thread::sleep(Duration::from_secs(2));
    command(json!(["set_property", "speed", 2.0]));
    thread::sleep(Duration::from_secs(2));
    command(json!(["set_property", "pause", true]));
    thread::sleep(Duration::from_secs(1));
    command(json!(["seek", 10, "absolute", "exact"]));
    thread::sleep(Duration::from_secs(1));
    command(json!(["set_property", "pause", false]));
    thread::sleep(Duration::from_secs(1));
    command(json!(["loadfile", file.replace(" 05 ", " 06 ")]));
    thread::sleep(Duration::from_secs(6));
    command(json!(["quit"]));
    let _ = mpv.0.wait();
    koushin.quit();

    let events = events(test);
    let watched: Vec<_> = events.iter().filter(|e| e["k"] == "watch").map(|e| &e["w"]).collect();
    println!("{watched:#?}");
    assert_eq!(watched.len(), 2);
    let near = |w: &Value, name: &str, wanted: f64| {
        let got = w[name].as_f64().unwrap_or(0.0);
        assert!((got - wanted).abs() < 1.2, "{name}: {got} instead of {wanted}");
    };
    let w = watched[0];
    near(w, "play", 9.0);
    near(w, "content", 12.0);
    near(w, "paused", 2.0);
    near(w, "p0", 0.0);
    near(w, "p1", 12.0);
    near(w, "skfs", 26.0);
    near(w, "skbs", 26.0);
    assert_eq!((&w["pauses"], &w["skf"], &w["skb"]), (&json!(1), &json!(1), &json!(1)));
    assert_eq!((&w["spmin"], &w["spmax"]), (&json!(1.0), &json!(2.0)));
    // mpv can be without a file for a moment.
    assert!(w["why"] == "file-change" || w["why"] == "idle");
    assert_eq!(w["played"].as_array().unwrap().len(), 3);
    let w = watched[1];
    near(w, "p0", 0.0);
    near(w, "content", 12.0);
    assert_eq!(
        (&w["skf"], &w["skb"], &w["why"]),
        (&Value::Null, &Value::Null, &json!("mpv-closed"))
    );
}
