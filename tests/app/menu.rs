//! Clicks in the tray menu.

use std::fs;
use std::time::Duration;

use serde_json::Value;

use crate::programs::{folder, Discord, Koushin, Mpv, TOGGLE_DISCORD};

const FILE: &str = "[Kumo] Sousou no Frieren - 05.mkv";

#[test]
fn turning_discord_off_and_on() {
    let test = "toggle";
    let on = || -> Value {
        let text = fs::read(folder(test).join("auth.json")).unwrap();
        serde_json::from_slice::<Value>(&text).unwrap()["discord_rpc"].clone()
    };
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let mut mpv = Mpv::open(test, FILE, 100.0);
    discord.until("Episode 5/??", true);

    koushin.click(TOGGLE_DISCORD);
    while !discord.next().is_null() {}
    assert_eq!(on(), false);
    mpv.change_and_answer("pause", true.into());
    discord.nothing_new();

    // What it shows is what's happening now, not what was there before.
    koushin.click(TOGGLE_DISCORD);
    let a = discord.activities.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(a["state"], "Paused - Episode 5/??");
    assert_eq!(on(), true);
    discord.nothing_new();
    koushin.quit();
}
