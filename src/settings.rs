//! The settings and the AniList account, kept in `auth.json`.

use std::fs;
use std::io::ErrorKind;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::{files, log, stats};

const NAME: &str = "auth.json";

/// Don't rename or move these, old settings files use the same names.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub access_token: String,
    pub username: String,
    pub user_id: i64,
    pub show_ani_profile: bool,
    pub anilist_tracking: bool,
    pub discord_rpc: bool,
    /// On for new users, but off if an old file doesn't have it.
    #[serde(default)]
    pub warn_filler: bool,
    pub run_on_startup: bool,
    pub suwayomi_enabled: bool,
    /// The last choices on the page to join a watch party.
    pub party_sync_anilist: bool,
    pub party_share_anilist: bool,
}

impl Settings {
    const NEW: Settings = Settings {
        access_token: String::new(),
        username: String::new(),
        user_id: 0,
        show_ani_profile: false,
        anilist_tracking: true,
        discord_rpc: true,
        warn_filler: true,
        run_on_startup: false,
        suwayomi_enabled: true,
        party_sync_anilist: true,
        party_share_anilist: true,
    };
}

impl Default for Settings {
    fn default() -> Self {
        Settings::NEW
    }
}

static SETTINGS: Mutex<Settings> = Mutex::new(Settings::NEW);

fn lock() -> MutexGuard<'static, Settings> {
    SETTINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads the file, or makes it when Koushin is new here (and says so).
pub fn load() -> bool {
    match fs::read(files::path(NAME)) {
        Ok(text) => match serde_json::from_slice(&text) {
            Ok(settings) => *lock() = settings,
            // Without the reason, which could have a part of the file in it.
            Err(_) => log::write("settings: auth.json can't be read, using the normal settings"),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => {
            change(|s| s.run_on_startup = true);
            return true;
        }
        Err(e) => log::write(&format!("settings: {e}")),
    }
    false
}

pub fn get() -> Settings {
    lock().clone()
}

pub fn discord_on() -> bool {
    lock().discord_rpc
}

/// What AniList knows the user by, when they're signed in.
pub fn token() -> Option<String> {
    Some(lock().access_token.trim().to_string()).filter(|t| !t.is_empty())
}

/// "name on AniList", when it's shown on Discord.
pub fn profile() -> Option<String> {
    let s = lock();
    let name = Some(s.username.trim()).filter(|n| !n.is_empty()).unwrap_or("AniList user");
    (s.show_ani_profile && !s.access_token.trim().is_empty()).then(|| format!("{name} on AniList"))
}

/// Changes one that's on or off, and says what it is now. `name` is for
/// statistics.
pub fn toggle(name: &'static str, which: fn(&mut Settings) -> &mut bool) -> bool {
    let mut on = false;
    change(|s| {
        let setting = which(s);
        *setting = !*setting;
        on = *setting;
    });
    stats::setting(name, on);
    on
}

pub fn change(f: impl FnOnce(&mut Settings)) {
    let mut settings = lock();
    f(&mut settings);
    let saved = serde_json::to_vec_pretty(&*settings).map_err(Into::into);
    if let Err(e) = saved.and_then(|text| files::write(NAME, &text)) {
        log::write(&format!("settings: couldn't be saved: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_settings() {
        let old: Settings = serde_json::from_str(r#"{"access_token": "a", "username": "b", "user_id": 5}"#).unwrap();
        let new = Settings {
            access_token: "a".into(),
            username: "b".into(),
            user_id: 5,
            warn_filler: false,
            ..Settings::NEW
        };
        assert!(old == new);
    }
}
