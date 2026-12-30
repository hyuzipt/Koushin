//! What Discord shows while mpv plays.

use std::fs::{self, File};
use std::io::Write;
use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::programs::{folder, mpv_name, Discord, Koushin, Mpv};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn near(a: &Value, b: i64) -> bool {
    (a.as_i64().unwrap() - b).abs() <= 2
}

const FILE: &str = "[Kumo] Sousou no Frieren - 05v2 (1080p) [A1B2C3D4].mkv";

#[test]
fn playing() {
    let discord = Discord::open("playing");
    let koushin = Koushin::start("playing");
    let mut mpv = Mpv::open("playing", FILE, 100.0);

    let a = discord.until("Episode 5/??", true);
    assert_eq!(
        (&a["name"], &a["details"], &a["type"]),
        (&json!("Sousou no Frieren"), &json!("Sousou no Frieren"), &json!(3))
    );
    assert!(
        near(&a["timestamps"]["start"], now() - 100) && near(&a["timestamps"]["end"], now() + 1300),
        "{a}"
    );
    discord.nothing_new();

    mpv.change_and_answer("pause", json!(true));
    discord.until("Paused - Episode 5/??", false);
    mpv.change_and_answer("pause", json!(false));
    discord.until("Episode 5/??", true);

    mpv.seek(700.0);
    let a = discord.next();
    assert!(near(&a["timestamps"]["start"], now() - 700), "{a}");
    mpv.seek(700.5); // too small to matter
    discord.nothing_new();

    mpv.position = 700.0;
    mpv.change_and_answer("speed", json!(2.0));
    let a = discord.next();
    assert!(near(&a["timestamps"]["end"], now() + 350), "{a}");

    // The next file
    mpv.next_file("x?token=secret&filename=Mob.Psycho.100.S02E03.1080p.WEB.mkv");
    let a = discord.until("Episode 3/??", true);
    assert!(near(&a["timestamps"]["end"], now() + 700), "{a}"); // still at double speed
    assert_eq!(a["name"], "Mob Psycho 100");

    // mpv closes, and opens again
    drop(mpv);
    while !discord.next().is_null() {}
    let mpv = Mpv::open("playing", FILE, 0.0);
    discord.until("Episode 5/??", true);

    koushin.quit();
    drop(mpv);
}

/// Like from the TorBox API. The title comes a bit later than the link.
#[test]
fn a_link_without_a_name() {
    let test = "link";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let mut mpv = Mpv::open(test, "Long Show - 04.mkv", 100.0);
    discord.until("Episode 4/24", true);
    mpv.next_file("https://api.example.com/requestdl?token=secret&file_id=5");
    while !discord.next().is_null() {}
    mpv.change("media-title", json!("Long Show S01E05 - Hello"));
    discord.until("Episode 5/24", true);
    koushin.quit();
    let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap();
    assert!(!log.contains("secret"), "{log}");
}

#[test]
fn discord_opens_later() {
    let koushin = Koushin::start("later");
    let mpv = Mpv::open("later", FILE, 100.0);
    thread::sleep(Duration::from_millis(300));

    let discord = Discord::open("later");
    discord.until("Episode 5/??", true);
    discord.nothing_new();

    // Discord restarts while something is playing
    discord.close.send(()).unwrap();
    thread::sleep(Duration::from_millis(300));
    let discord = Discord::open("later");
    discord.until("Episode 5/??", true);

    koushin.quit();
    drop(mpv);
}

/// With a real mpv: set KOUSHIN_MPV to mpv.exe and KOUSHIN_FILE to a video
/// called "[Kumo] Sousou no Frieren - 05.mkv" of a minute or more.
#[test]
#[ignore = "needs mpv and a video"]
fn real_mpv() {
    let discord = Discord::open("real");
    let koushin = Koushin::start("real");
    let mut mpv = Koushin(
        Command::new(std::env::var("KOUSHIN_MPV").unwrap())
            .args(["--no-config", "--vo=null", "--ao=null", "--no-terminal", "--idle"])
            .arg(format!("--input-ipc-server={}", mpv_name("real")))
            .arg(std::env::var("KOUSHIN_FILE").unwrap())
            .spawn()
            .unwrap(),
    );
    let a = discord.until("Episode 5/??", true);
    assert!(near(&a["timestamps"]["start"], now()), "{a}");
    discord.nothing_new();

    let mut remote = File::options().read(true).write(true).open(mpv_name("real")).unwrap();
    let mut command = |c: Value| remote.write_all(format!("{}\n", json!({"command": c})).as_bytes()).unwrap();
    command(json!(["set_property", "pause", true]));
    discord.until("Paused - Episode 5/??", false);
    command(json!(["set_property", "pause", false]));
    discord.until("Episode 5/??", true);
    command(json!(["seek", 30, "absolute"]));
    let a = discord.next();
    assert!(near(&a["timestamps"]["start"], now() - 30), "{a}");
    discord.nothing_new();
    // The next episode, which is exactly as long
    command(json!([
        "loadfile",
        std::env::var("KOUSHIN_FILE").unwrap().replace(" 05 ", " 06 ")
    ]));
    let a = discord.until("Episode 6/??", true);
    assert!(near(&a["timestamps"]["start"], now()), "{a}");
    command(json!(["stop"]));
    while !discord.next().is_null() {}
    command(json!(["quit"]));
    let _ = mpv.0.wait();
    koushin.quit();
}

/// Whether a real mpv says where its file is, also when it was opened by name
/// from its own folder. Needs `KOUSHIN_MPV` and `KOUSHIN_FILE`.
#[test]
#[ignore = "needs mpv and a video"]
fn real_folder() {
    let test = "real-folder";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let video = std::env::var("KOUSHIN_FILE").unwrap();
    let name = |season: &str| format!("Boring.Girlfriend.{season}E02.1080p.mkv");
    for season in ["S00", "S02"] {
        std::fs::copy(&video, folder(test).join(name(season))).unwrap();
    }
    let mut mpv = Koushin(
        Command::new(std::env::var("KOUSHIN_MPV").unwrap())
            .args(["--no-config", "--vo=null", "--ao=null", "--no-terminal"])
            .arg(format!("--input-ipc-server={}", mpv_name(test)))
            .arg(name("S00"))
            .current_dir(folder(test))
            .spawn()
            .unwrap(),
    );
    discord.until("Episode 1/12", true);
    mpv.0.kill().unwrap();
    koushin.quit();
}
