//! Starting Koushin: settings, the log, and only one at a time.

use std::fs;
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::programs::{folder, Discord, Koushin, Mpv};

const FILE: &str = "[Kumo] Sousou no Frieren - 05.mkv";

/// A settings file like old versions write it.
fn settings(on: &str) -> String {
    let names = "anilist_tracking discord_rpc warn_filler run_on_startup suwayomi_enabled party_sync_anilist party_share_anilist";
    let list: Vec<String> = names.split(' ').map(|n| format!("  \"{n}\": {}", on.contains(n))).collect();
    let account = "  \"access_token\": \"test\",\n  \"username\": \"someone\",\n  \"user_id\": 7,\n  \"show_ani_profile\": true";
    format!("{{\n{account},\n{}\n}}", list.join(",\n"))
}

fn wait_for_file(path: &std::path::Path) -> String {
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(path) {
            return text;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("{} was never made", path.display());
}

#[test]
fn a_new_user() {
    let koushin = Koushin::start("new-user");
    let text = wait_for_file(&folder("new-user").join("auth.json"));
    let s: Value = serde_json::from_str(&text).unwrap();
    for on in [
        "discord_rpc",
        "anilist_tracking",
        "warn_filler",
        "run_on_startup",
        "suwayomi_enabled",
    ] {
        assert_eq!(s[on], true, "{on}");
    }
    assert_eq!((&s["access_token"], &s["show_ani_profile"]), (&"".into(), &false.into()));
    koushin.quit();
    assert_eq!(
        fs::read_dir(folder("new-user")).unwrap().count(),
        2,
        "only auth.json and the log"
    );
    let log = fs::read_to_string(folder("new-user").join("koushin.log")).unwrap();
    assert!(
        log.ends_with(" stats: off (this build has no statistics key)\n") && log.lines().count() == 1,
        "{log}"
    );
}

#[test]
fn discord_turned_off() {
    let test = "discord-off";
    let _ = fs::remove_dir_all(folder(test));
    fs::create_dir_all(folder(test)).unwrap();
    let before = settings("anilist_tracking suwayomi_enabled");
    fs::write(folder(test).join("auth.json"), &before).unwrap();

    let discord = Discord::open(test);
    let koushin = Koushin::start_again(test, "127.0.0.1:0");
    let mpv = Mpv::open(test, FILE, 100.0);
    discord.nothing_new();
    drop(mpv);
    koushin.quit();
    assert_eq!(fs::read_to_string(folder(test).join("auth.json")).unwrap(), before);
}

#[test]
fn only_one() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let _ = fs::remove_dir_all(folder("only-one"));
    let first = Koushin::start_again("only-one", &free);
    wait_for_file(&folder("only-one").join("auth.json"));
    let mut second = Koushin::start_again("only-one", &free);
    for _ in 0..100 {
        if let Some(status) = second.0.try_wait().unwrap() {
            assert!(status.success());
            first.quit();
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("the second one stayed open");
}

#[test]
fn the_log() {
    let test = "log";
    let _ = fs::remove_dir_all(folder(test));
    fs::create_dir_all(folder(test)).unwrap();
    let log = folder(test).join("koushin.log");
    fs::write(&log, "old\n".repeat(300_000)).unwrap();
    let koushin = Koushin::start_again(test, "127.0.0.1:0");
    drop(Mpv::open(test, FILE, 100.0));

    let line = wait_for_file(&log.with_extension("log.1")).lines().next().map(str::to_string);
    assert_eq!(line.as_deref(), Some("old"));
    for _ in 0..100 {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.contains(" mpv: ") {
            assert!(
                text.starts_with("20") && text.as_bytes()[19] == b' ' && !text.contains("old"),
                "{text}"
            );
            koushin.quit();
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("nothing in the log");
}
