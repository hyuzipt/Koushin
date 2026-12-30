//! Filler warnings, with a fake animefillerlist.com.

use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::programs::*;
use crate::site::Site;
use crate::statistics::{events, KEY};

/// Two seasons on one page, like the real one: 24 episodes in 2020 and 23 in
/// 2023. Episodes 5 and 26 are filler, and 6 only in part.
fn page() -> String {
    let row = |n: u32| {
        let kind = match n {
            5 | 26 => "filler",
            6 => "mixed_canon/filler",
            _ => "manga_canon",
        };
        let (year, week) = if n <= 24 { (2020, n - 1) } else { (2023, n - 25) };
        let date = format!("{year}-{:02}-{:02}", 4 + week / 4, 1 + week % 4 * 7);
        format!(
            "<tr class=\"{kind} odd\" id=\"eps-{n}\"><td class=\"Number\">{n}</td><td class=\"Title\"><a href=\"/shows/long-show/a\">A</a>\
             </td><td class=\"Type\"><span>Some</span></td><td class=\"Date\">{date}</td> </tr>\n"
        )
    };
    (1..=47).map(row).collect()
}

fn site() -> Site {
    Site::open(|what, _| {
        let page = match what {
            "GET /shows" => "<li><a href=\"/shows/long-show\">Long Show</a></li> <a href=\"/shows/other\">Other</a>".into(),
            "GET /shows/long-show" => page(),
            _ => String::new(),
        };
        (200, page)
    })
}

fn start(test: &str, site: &str) -> Koushin {
    let _ = fs::remove_dir_all(folder(test));
    Koushin(command(test, site).spawn().unwrap())
}

fn command(test: &str, site: &str) -> Command {
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    command.env("KOUSHIN_FILLER", site);
    command
}

fn until_setting(test: &str, on: bool) {
    let settings = folder(test).join("auth.json");
    let want = format!("\"warn_filler\": {on}");
    let end = Instant::now() + Duration::from_secs(5);
    while !fs::read_to_string(&settings).unwrap_or_default().contains(&want) {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(20));
    }
}

fn shown(test: &str) -> String {
    fs::read_to_string(messages(test)).unwrap_or_default()
}

fn until_shown(test: &str, text: &str) {
    let end = Instant::now() + Duration::from_secs(8);
    while !shown(test).contains(text) {
        assert!(Instant::now() < end, "{:?} without {text:?}", shown(test));
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn warns_once() {
    let test = "filler";
    let site = site();
    let discord = Discord::open(test);
    let koushin = start(test, &site.address);
    let mut mpv = Mpv::open(test, "Long Show - 05.mkv", 100.0);
    until_shown(
        test,
        "[Koushin: Filler episode] You are watching a filler episode:\n\nLong Show - episode 5\n\n(From animefillerlist.com)\n",
    );
    for (file, state) in [
        ("Long Show - 06.mkv", "Episode 6/24"),
        ("Long Show S2 - 05.mkv", "Episode 5/23"),
        ("Long Show - 05.mkv", "Episode 5/24"),
    ] {
        mpv.next_file(file);
        discord.until(state, true);
    }
    // The page counts on: this one is number 26.
    mpv.next_file("Long Show S2 - 02.mkv");
    until_shown(test, "\n\nLong Show 2nd Season - episode 2\n\n");
    assert_eq!(shown(test).matches("Filler episode").count(), 2);
    // Once for every season, and the list of shows only once.
    assert_eq!(site.asked(), ["GET /shows", "GET /shows/long-show", "GET /shows/long-show"]);
    koushin.quit();
}

/// Without statistics there's nothing to look it up for.
#[test]
fn turned_off() {
    let test = "filler-off";
    let site = site();
    let discord = Discord::open(test);
    let koushin = start(test, &site.address);
    koushin.click(TOGGLE_FILLER);
    until_setting(test, false);
    let mpv = Mpv::open(test, "Long Show - 05.mkv", 100.0);
    discord.until("Episode 5/24", true);
    discord.nothing_new();
    assert_eq!((shown(test), site.asked().len()), (String::new(), 0));
    koushin.quit();
    drop(mpv);
}

#[test]
fn only_for_wrapped() {
    let test = "filler-wrapped";
    let site = site();
    let discord = Discord::open(test);
    let _ = fs::remove_dir_all(folder(test));
    let koushin = Koushin(command(test, &site.address).env("KOUSHIN_STATS_KEY", KEY).spawn().unwrap());
    koushin.click(TOGGLE_FILLER);
    until_setting(test, false);
    let mut mpv = Mpv::open(test, "Long Show - 05.mkv", 100.0);
    mpv.answer_tracks();
    discord.until("Episode 5/24", true);
    thread::sleep(Duration::from_millis(5500)); // shorter ones don't count
    assert_eq!(shown(test), "");
    mpv.next_file("Long Show - 06.mkv");
    mpv.answer_tracks();
    discord.until("Episode 6/24", true);
    // It still warns when it's turned on again.
    koushin.click(TOGGLE_FILLER);
    until_setting(test, true);
    mpv.next_file("Long Show - 05.mkv");
    until_shown(test, "Long Show - episode 5");
    assert_eq!(site.asked(), ["GET /shows", "GET /shows/long-show"]);
    koushin.quit();
    let events = events(test);
    let watch = events.iter().find(|e| e["k"] == "watch").unwrap();
    assert_eq!((&watch["w"]["ep"], &watch["w"]["filler"]), (&json!("5"), &json!(true)));
}
