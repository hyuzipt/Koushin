//! Koushin shows the anime you're watching in mpv on Discord.
//!
//! Only `manga` has to poll, and `party` sends a ping while there's a watch
//! party. The other threads sleep until something happens:
//!
//! - `windows::pipe` hears from Windows when mpv or Discord opens.
//! - `mpv` hears from mpv when the file, pause, speed or position changes.
//! - `player` hears from `mpv`, asks AniList about new files, and knows when
//!   an episode is far enough to go on the user's list.
//! - `discord` hears from `player` when there's something new to show.
//! - `windows::tray` hears from Windows when someone uses the icon.
//! - `stats` keeps what the others tell it. While something plays, it saves
//!   once a minute what would be lost in a crash.
//! - `wrapped` sleeps until the next day that matters. In its days, it makes
//!   the user's year in anime once.
//! - `links` hears from another Koushin that was started with a link.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anilist;
mod base64;
mod config;
mod date;
mod discord;
mod episodes;
mod files;
mod filler;
mod links;
mod log;
mod manga;
mod menu;
mod mpv;
mod party;
mod picks;
mod player;
mod settings;
mod stats;
mod text;
mod themes;
mod torbox;
mod updates;
mod web;
mod windows;
mod wrapped;

use std::net::TcpListener;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, thread};

use windows::{pipe, startup, tray};

// if ur reading this, frieren is mid af
fn main() {
    if wrapped::trial::run() {
        return;
    }
    let link = links::from_start();
    let Some(only_one) = only_one() else {
        if let Some(link) = link {
            let _ = links::pass_on(&link);
        }
        return;
    };
    log::start();
    updates::clean_up();
    let first_run = settings::load();
    stats::start(first_run, env::args().any(|a| a == startup::AUTOSTART));
    startup::refresh(settings::get().run_on_startup);

    let discord = discord::Discord::new();
    let (mpv_opened, wait_for_mpv) = mpsc::channel();
    let watching = {
        let discord = discord.clone();
        let mpv_pipe = config::mpv_pipe().to_lowercase();
        let discord_pipe = config::discord_pipe().to_lowercase();
        pipe::watch(move |name| {
            let name = name.to_lowercase();
            if name == mpv_pipe {
                let _ = mpv_opened.send(());
            } else if name.starts_with(&discord_pipe) {
                discord.opened();
            }
        })
    };
    if let Err(e) = &watching {
        log::write(&format!("pipes: can't be watched: {e}"));
    }

    let player = player::Player::start(discord.clone());
    player.clone().follow(config::mpv_pipe(), wait_for_mpv, watching.is_ok());
    web::sign_in::refresh(&discord);
    manga::start(discord.clone());
    updates::check_later();
    wrapped::start();
    links::wait(only_one, player.clone());
    if let Some(link) = link {
        web::join::open(&player, &link);
    }
    tray::run(player, discord);
    close();
}

/// Everything that has to happen before the end. The second time it does
/// nothing.
fn close() {
    party::quit();
    stats::close();
}

/// Only one Koushin can have the address, and it's free again when that one
/// closes, however that happens.
fn only_one() -> Option<TcpListener> {
    let updated = env::args().any(|a| a == updates::UPDATED);
    let give_up = Instant::now() + Duration::from_secs(30);
    loop {
        match TcpListener::bind(config::address()) {
            Ok(address) => return Some(address),
            // The version from before the update is still closing.
            Err(_) if updated && Instant::now() < give_up => thread::sleep(Duration::from_millis(100)),
            Err(_) => return None,
        }
    }
}
