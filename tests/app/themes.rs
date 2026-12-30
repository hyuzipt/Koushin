//! Openings and endings in the menu, with a fake AnimeThemes.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows_sys::Win32::System::SystemInformation::GetSystemTime;

use crate::programs::*;
use crate::site::Site;

/// AnimeThemes, which only has "Long Show" (7) and "New Show" (11). The
/// address of an anime ends with the theme, because nothing has a video here.
fn animethemes() -> Site {
    Site::open(|_, body| {
        let id = serde_json::from_str::<Value>(body).unwrap()["variables"]["id"].clone();
        if id == 5 {
            return (429, String::new());
        }
        let theme = |id: u32, kind: &str, song: &str, episodes: &str| {
            json!({"id": id, "type": kind, "sequence": null, "slug": format!("{kind}1"), "group": null,
                "song": {"title": {"romaji": song, "native": null}, "performances": []},
                "animethemeentries": [{"version": 1, "episodes": episodes, "videos": {"nodes": []}}]})
        };
        let found = if id == 7 || id == 11 {
            json!([{"siteUrl": format!("https://animethemes.moe/anime/show{id}"), "resources": {"nodes": [{"externalId": id}]},
                "animethemes": [theme(1, "OP", "Song", "1-12"), theme(2, "ED", "Other", "2-12")]}])
        } else {
            json!([])
        };
        (200, json!({"data": {"findAnimeByExternalSite": found}}).to_string())
    })
}

fn start(test: &str, site: &str) -> Koushin {
    fs::create_dir_all(folder(test)).unwrap();
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    Koushin(command.env("KOUSHIN_THEMES", site).spawn().unwrap())
}

fn saved(test: &str) -> Value {
    let text = fs::read(folder(test).join("animethemes.json")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

/// Clicks until the entry is there, because it comes a moment after the show.
fn click_when_there(koushin: &Koushin, test: &str, entry: usize) -> String {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        koushin.click(entry);
        let next = Instant::now() + Duration::from_secs(1);
        while Instant::now() < next {
            if folder(test).join("browser.txt").exists() {
                return opened(test);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    panic!("nothing was opened");
}

fn nothing_there(koushin: &Koushin, test: &str) {
    thread::sleep(Duration::from_millis(300));
    koushin.click(OPEN_THEME);
    thread::sleep(Duration::from_millis(300));
    assert!(!folder(test).join("browser.txt").exists());
}

#[test]
fn asks_once_and_keeps_it() {
    let test = "themes";
    let _ = fs::remove_dir_all(folder(test));
    let site = animethemes();
    let discord = Discord::open(test);
    let koushin = start(test, &site.address);
    let mut mpv = Mpv::open(test, "Long Show - 01.mkv", 100.0);
    let page = "https://animethemes.moe/anime/show7";
    assert_eq!(click_when_there(&koushin, test, OPEN_THEME), page);
    // Episode 1 has no ending, and 13 has nothing.
    koushin.click(OPEN_THEME + 1);
    mpv.next_file("Long Show - 13.mkv");
    discord.until("Episode 13/24", true);
    nothing_there(&koushin, test);
    mpv.next_file("Long Show - 02.mkv");
    discord.until("Episode 2/24", true);
    assert_eq!(click_when_there(&koushin, test, OPEN_THEME + 1), page);
    assert_eq!(site.asked(), ["POST /"]);
    // Shows that aren't there are remembered too.
    for _ in 0..2 {
        mpv.next_file("Zero Show - 03.mkv");
        discord.until("Episode 3/13", true);
        nothing_there(&koushin, test);
        mpv.next_file("Zero Show - 04.mkv");
        discord.until("Episode 4/13", true);
    }
    assert_eq!(site.asked().len(), 2);
    let all = saved(test);
    assert_eq!((&all["v"], all["anime"].as_array().unwrap().len()), (&json!(3), 2));
    assert_eq!(
        (&all["anime"][0]["ani"], &all["anime"][0]["missing"]),
        (&json!(10), &json!(true))
    );
    assert_eq!(
        all["anime"][1]["themes"][0],
        json!({"id": 1, "type": "OP", "slug": "OP1", "song": "Song", "entries": [{"v": 1, "eps": "1-12"}]})
    );
    // Without mpv there's nothing in the menu.
    drop(mpv);
    while !discord.next().is_null() {}
    nothing_there(&koushin, test);
    koushin.quit();
}

/// The start of today, with the time zone like old versions write it.
fn today() -> String {
    // SAFETY: only fills in the time.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetSystemTime(&mut t);
        t
    };
    format!("{}-{:02}-{:02}T00:00:00.1234567+00:00", t.wYear, t.wMonth, t.wDay)
}

/// A file from 0.4, with an address where one page is gone.
#[test]
fn saved_by_an_older_version() {
    let test = "themes-go";
    let _ = fs::remove_dir_all(folder(test));
    fs::create_dir_all(folder(test)).unwrap();
    let pages = Site::open(|what, _| (if what.ends_with("OP2") { 404 } else { 200 }, String::new()));
    let anime = format!("{}/anime/show", pages.address);
    let theme = |n: u32| {
        json!({"id": n, "type": "OP", "slug": format!("OP{n}"), "song": "Song", "artist": "A & B",
            "entries": [{"v": 1, "eps": n.to_string(), "page": format!("OP{n}")}]})
    };
    let entry = |id: u32, fetched: &str| json!({"ani": id, "url": anime, "themes": [theme(1), theme(2)], "fetched": fetched});
    let file = json!({"v": 3, "anime": [entry(7, &today()), entry(5, "2026-01-01T00:00:00+01:00")]});
    fs::write(folder(test).join("animethemes.json"), file.to_string()).unwrap();

    let site = animethemes();
    let discord = Discord::open(test);
    let koushin = start(test, &site.address);
    let mut mpv = Mpv::open(test, "Long Show - 01.mkv", 100.0);
    assert_eq!(click_when_there(&koushin, test, OPEN_THEME), format!("{anime}/OP1"));
    mpv.next_file("Long Show - 02.mkv");
    discord.until("Episode 2/24", true);
    assert_eq!(click_when_there(&koushin, test, OPEN_THEME), anime);
    assert_eq!(
        (site.asked().len(), pages.asked()),
        (0, vec!["HEAD /anime/show/OP1".into(), "HEAD /anime/show/OP2".to_string()])
    );
    // too old, but we're rate limited so it's better than nothing
    mpv.next_file("Endless Show - 01.mkv");
    discord.until("Episode 1/??", true);
    assert_eq!(click_when_there(&koushin, test, OPEN_THEME), format!("{anime}/OP1"));
    // And nothing else is asked for a while.
    mpv.next_file("New Show - 01.mkv");
    discord.until("Episode 1/12", true);
    nothing_there(&koushin, test);
    assert_eq!(site.asked().len(), 1);
    let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap();
    assert!(log.contains("animethemes: too many requests, waiting 60 s"), "{log}");
    koushin.quit();
}
