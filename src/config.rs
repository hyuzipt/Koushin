//! Fixed values, and the environment variables that change them.

use std::env;
use std::ops::RangeInclusive;
use std::time::Duration;

pub const DISCORD_APP_ID: &str = "1434412611411120198";
/// Has its own name and image on Discord.
const DISCORD_MANGA_APP_ID: &str = "1485726894795133021";
pub const ANILIST_APP_ID: &str = "31833";

/// The value of an environment variable, or `normal` if it's not set.
fn var(name: &str, normal: &str) -> String {
    env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| normal.into())
}

/// One that only tests set. The exe that people download ignores it.
fn test_var(name: &str, normal: &str) -> String {
    if cfg!(feature = "release") {
        return normal.into();
    }
    var(name, normal)
}

/// For people with another pipe name in mpv.conf.
pub fn mpv_pipe() -> String {
    var("MPV_PIPE", r"\\.\pipe\mpv-pipe")
}

/// Discord puts a number from 0 to 9 behind it.
pub fn discord_pipe() -> String {
    test_var("DISCORD_PIPE", r"\\.\pipe\discord-ipc-")
}

/// The address that only one Koushin can have.
pub fn address() -> String {
    test_var("KOUSHIN_ADDRESS", "127.0.0.1:45222")
}

/// Where AniList sends the browser back to after signing in.
pub fn sign_in_address() -> String {
    test_var("KOUSHIN_SIGN_IN", "127.0.0.1:45124")
}

/// A file to write addresses to instead of opening the browser.
pub fn instead_of_browser() -> String {
    test_var("KOUSHIN_BROWSER", "")
}

pub fn discord_manga_app_id() -> String {
    var("SUWAYOMI_DISCORD_APP_ID", DISCORD_MANGA_APP_ID)
}

/// Where Suwayomi is, without a / at the end.
pub fn suwayomi_url() -> String {
    let url = var("SUWAYOMI_URL", "http://localhost:4567");
    url.trim().trim_end_matches('/').into()
}

/// The server that watch parties go through (see relay/), without a / at the
/// end.
pub fn relay_url() -> String {
    let url = var("KOUSHIN_RELAY_URL", "https://koushin-relay.hyuzi.workers.dev");
    url.trim().trim_end_matches('/').into()
}

/// How often Suwayomi is asked while someone's reading.
pub fn suwayomi_poll() -> Duration {
    seconds("SUWAYOMI_POLL_SEC", 5, 1..=60)
}

/// How long after the last page someone still counts as reading.
pub fn suwayomi_timeout() -> Duration {
    seconds("SUWAYOMI_READING_TIMEOUT_SEC", 120, 10..=600)
}

fn seconds(name: &str, normal: u64, allowed: RangeInclusive<u64>) -> Duration {
    let set = var(name, "").trim().parse().ok().filter(|n| allowed.contains(n));
    Duration::from_secs(set.unwrap_or(normal))
}

/// 64 letters and numbers. Without it, a test keeps no statistics.
#[cfg(not(feature = "release"))]
pub fn statistics_key() -> String {
    test_var("KOUSHIN_STATS_KEY", "")
}

pub fn user_agent() -> String {
    let normal = concat!(
        "koushin/",
        env!("CARGO_PKG_VERSION"),
        " (+https://github.com/hyuzipt/Koushin)"
    );
    var("HTTP_USER_AGENT", normal)
}

pub fn anilist_url() -> String {
    test_var("KOUSHIN_ANILIST", "https://graphql.anilist.co")
}

pub fn updates_url() -> String {
    test_var(
        "KOUSHIN_UPDATES",
        "https://api.github.com/repos/hyuzipt/Koushin/releases/latest",
    )
}

/// A file to write messages to instead of showing them.
pub fn instead_of_messages() -> String {
    test_var("KOUSHIN_MESSAGES", "")
}

/// A file to write to instead of the clipboard.
pub fn instead_of_clipboard() -> String {
    test_var("KOUSHIN_CLIPBOARD", "")
}

pub fn filler_url() -> String {
    test_var("KOUSHIN_FILLER", "https://www.animefillerlist.com")
}

pub fn themes_url() -> String {
    test_var("KOUSHIN_THEMES", "https://graphql.animethemes.moe/")
}

pub fn torbox_url() -> String {
    test_var("KOUSHIN_TORBOX", "https://api.torbox.app")
}

/// Another place that pictures and songs may come from.
pub fn files_url() -> String {
    test_var("KOUSHIN_FILES", "")
}

/// Other dates for Wrapped (see wrapped/dates.rs).
pub fn wrapped_dates() -> String {
    test_var("KOUSHIN_WRAPPED", "")
}

/// Wrapped waits this long after the start, because then there are more
/// important things to do.
pub fn wrapped_wait() -> Duration {
    Duration::from_secs(test_var("KOUSHIN_WRAPPED_WAIT", "").parse().unwrap_or(60))
}

const REGISTRY: &str = "Software";

/// Where settings of Windows are kept, inside the user's part of the registry.
pub fn registry() -> String {
    test_var("KOUSHIN_REGISTRY", REGISTRY)
}

/// false for dev builds
pub fn is_release() -> bool {
    cfg!(feature = "release") || registry() != REGISTRY
}
