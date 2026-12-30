//! What's in the tray menu, and what a click does. How it looks is up to the
//! system (`windows::tray`).

use std::thread;

use crate::discord::Discord;
use crate::party::{self, Status};
use crate::player::Player;
use crate::settings::{self, Settings};
use crate::themes::{self, Shown};
use crate::web::{join, pick, sign_in};
use crate::windows::{message, startup};
use crate::{log, manga, stats, updates, wrapped};

pub enum Item {
    Line,
    Entry(Entry),
    More(&'static str, Vec<Item>),
}

pub struct Entry {
    pub text: String,
    /// Has a check mark, or could have one.
    pub checked: bool,
    /// What a click does. Without it the entry is gray.
    pub action: Option<Action>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    ToggleDiscord,
    Quit,
    ToggleProfile,
    SignIn,
    PickAnime,
    ToggleTracking,
    ToggleStartup,
    CheckForUpdates,
    ToggleFiller,
    OpenTheme(usize),
    ToggleManga,
    HostParty,
    JoinParty,
    CopyInvite,
    /// Whether the host's episodes go on the user's list.
    ToggleSaving,
    LeaveParty,
    OpenWrapped,
}

impl Action {
    const ALL: [Action; 20] = [
        Action::ToggleDiscord,
        Action::Quit,
        Action::ToggleProfile,
        Action::SignIn,
        Action::PickAnime,
        Action::ToggleTracking,
        Action::ToggleStartup,
        Action::CheckForUpdates,
        Action::ToggleFiller,
        Action::OpenTheme(0),
        Action::OpenTheme(1),
        Action::OpenTheme(2),
        Action::OpenTheme(3),
        Action::ToggleManga,
        Action::HostParty,
        Action::JoinParty,
        Action::CopyInvite,
        Action::ToggleSaving,
        Action::LeaveParty,
        Action::OpenWrapped,
    ];

    /// The number Windows knows it by. 0 is no action.
    pub fn id(self) -> usize {
        Action::ALL.iter().position(|a| *a == self).map_or(0, |n| n + 1)
    }

    pub fn from_id(id: usize) -> Option<Action> {
        Action::ALL.get(id.checked_sub(1)?).copied()
    }
}

// arima kana is my reason
pub fn items(player: &Player) -> Vec<Item> {
    let playing = player.playing().is_some();
    let (themes, party) = (player.themes(), party::status());
    let mut items = build(&settings::get(), sign_in::waiting(), playing, &themes, &party);
    if let Some(text) = wrapped::menu_text() {
        items.splice(0..0, [entry(text, Some(Action::OpenWrapped)), Item::Line]);
    }
    items
}

/// Only the watch party, as it is now.
pub fn party() -> Item {
    watch_party(&party::status())
}

fn build(s: &Settings, signing_in: bool, playing: bool, themes: &[Shown], party: &Status) -> Vec<Item> {
    let signed_in = !s.access_token.is_empty();
    let account = match (signed_in, s.username.as_str()) {
        _ if signing_in => "Cancel login…".into(),
        (false, _) => "Sign in to AniList…".into(),
        (true, "") => "Sign out of AniList".into(),
        (true, name) => format!("Sign out of @{name}"),
    };
    let mut items = vec![
        check("Enable Discord Rich Presence", s.discord_rpc, Some(Action::ToggleDiscord)),
        check(
            "Show AniList profile in Discord RPC",
            signed_in && s.show_ani_profile,
            (signed_in && s.discord_rpc).then_some(Action::ToggleProfile),
        ),
        Item::Line,
        entry(account, Some(Action::SignIn)),
        entry("Select correct anime…", playing.then_some(Action::PickAnime)),
        check(
            "Enable AniList tracking",
            s.anilist_tracking,
            signed_in.then_some(Action::ToggleTracking),
        ),
        check("Warn for filler episodes", s.warn_filler, Some(Action::ToggleFiller)),
        check("Show manga from Suwayomi", s.suwayomi_enabled, Some(Action::ToggleManga)),
        Item::Line,
    ];
    for (n, theme) in themes.iter().enumerate() {
        items.push(entry(&theme.text, Some(Action::OpenTheme(n))));
    }
    if !themes.is_empty() {
        items.push(Item::Line);
    }
    items.extend([
        watch_party(party),
        Item::Line,
        check("Run on Windows startup", s.run_on_startup, Some(Action::ToggleStartup)),
        Item::Line,
        entry(updates::menu_text(), Some(Action::CheckForUpdates)),
        Item::Line,
        entry("Quit", Some(Action::Quit)),
    ]);
    items
}

fn watch_party(party: &Status) -> Item {
    let invite = || entry("Copy invite link", Some(Action::CopyInvite));
    let leave = |text| entry(text, Some(Action::LeaveParty));
    match party {
        Status::Off | Status::Starting => {
            let host = (*party == Status::Off).then_some(Action::HostParty);
            let all = vec![
                entry("Host a watch party", host),
                entry("Join a watch party…", Some(Action::JoinParty)),
            ];
            Item::More("Watch party", all)
        }
        Status::Hosting {
            code,
            connected,
            viewers,
        } => {
            let s = if *viewers == 1 { "" } else { "s" };
            let how = if *connected {
                format!("{viewers} viewer{s}")
            } else {
                "reconnecting…".into()
            };
            let all = vec![
                entry(format!("Hosting {code} · {how}"), None),
                invite(),
                leave("End watch party"),
            ];
            Item::More("Watch party (hosting)", all)
        }
        Status::Watching {
            code,
            connected,
            host_here,
            saving,
        } => {
            let how = match (connected, host_here) {
                (false, _) => " · reconnecting…",
                (true, false) => " · host is away",
                (true, true) => "",
            };
            let all = vec![
                entry(format!("In party {code}{how}"), None),
                invite(),
                check("Update my AniList", *saving, Some(Action::ToggleSaving)),
                leave("Leave watch party"),
            ];
            Item::More("Watch party (joined)", all)
        }
    }
}

fn entry(text: impl Into<String>, action: Option<Action>) -> Item {
    check(text, false, action)
}

fn check(text: impl Into<String>, checked: bool, action: Option<Action>) -> Item {
    Item::Entry(Entry {
        text: text.into(),
        checked,
        action,
    })
}

/// Does what was clicked. Quit is up to the tray.
pub fn click(action: Action, player: &Player, discord: &Discord) {
    match action {
        Action::ToggleDiscord => {
            settings::toggle("discord_rpc", |s| &mut s.discord_rpc);
            discord.refresh();
            manga::refresh();
        }
        Action::ToggleProfile => {
            settings::toggle("show_profile", |s| &mut s.show_ani_profile);
            discord.refresh();
        }
        Action::SignIn => sign_in::click(discord),
        Action::PickAnime => pick::open(player),
        Action::ToggleTracking => {
            settings::toggle("anilist_tracking", |s| &mut s.anilist_tracking);
        }
        Action::ToggleFiller => {
            settings::toggle("warn_filler", |s| &mut s.warn_filler);
        }
        Action::ToggleManga => {
            settings::toggle("suwayomi", |s| &mut s.suwayomi_enabled);
            manga::refresh();
        }
        Action::ToggleStartup => {
            let on = settings::toggle("run_on_startup", |s| &mut s.run_on_startup);
            if let Err(e) = startup::run_with_windows(on) {
                log::write(&format!("startup: failed to update HKCU Run entry: {e}"));
                let text = format!("Could not update Windows startup setting:\n\n{e}");
                thread::spawn(move || message::error("Koushin: Startup setting failed", &text));
            }
        }
        Action::CheckForUpdates => updates::click(),
        Action::OpenTheme(n) => {
            if let Some(theme) = player.themes().into_iter().nth(n) {
                themes::open(theme);
            }
        }
        Action::HostParty => party::host(player),
        Action::JoinParty => {
            stats::feature("join-page");
            join::open(player, "");
        }
        Action::CopyInvite => {
            stats::feature("copy-invite");
            party::copy_invite();
        }
        Action::ToggleSaving => party::toggle_saving(),
        Action::LeaveParty => party::leave(player),
        Action::OpenWrapped => wrapped::click(),
        Action::Quit => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line of text per entry: "x" has a check mark, "-" is a line.
    fn text(items: &[Item]) -> Vec<String> {
        let mut out = Vec::new();
        for item in items {
            match item {
                Item::Line => out.push("-".into()),
                Item::Entry(e) => out.push(if e.checked { format!("x {}", e.text) } else { e.text.clone() }),
                Item::More(name, more) => {
                    out.push(name.to_string());
                    out.extend(text(more).iter().map(|t| format!("> {t}")));
                }
            }
        }
        out
    }

    #[test]
    fn same_as_always() {
        let want = "x Enable Discord Rich Presence
            Show AniList profile in Discord RPC
            -
            Sign in to AniList…
            Select correct anime…
            x Enable AniList tracking
            x Warn for filler episodes
            x Show manga from Suwayomi
            -
            Watch party
            > Host a watch party
            > Join a watch party…
            -
            Run on Windows startup
            -
            Check for updates…
            -
            Quit";
        assert_eq!(
            text(&build(&Settings::default(), false, false, &[], &Status::Off)),
            want.lines().map(str::trim).collect::<Vec<_>>()
        );
    }

    #[test]
    fn openings_and_endings() {
        let themes = [Shown::new("OP: a"), Shown::new("ED: b")];
        let menu = text(&build(&Settings::default(), false, true, &themes, &Status::Off));
        assert_eq!(
            menu[7..13],
            ["x Show manga from Suwayomi", "-", "OP: a", "ED: b", "-", "Watch party"]
        );
    }

    #[test]
    fn signed_in() {
        let mut s = Settings {
            access_token: "a".into(),
            show_ani_profile: true,
            ..Settings::default()
        };
        let build = |s: &Settings| build(s, false, false, &[], &Status::Off);
        assert!(text(&build(&s)).contains(&"Sign out of AniList".into()));
        s.username = "someone".into();
        let menu = text(&build(&s));
        assert_eq!(
            (menu[1].as_str(), menu[3].as_str()),
            ("x Show AniList profile in Discord RPC", "Sign out of @someone")
        );
    }

    /// The entries that do something, out of the ones that can be gray.
    fn active(s: &Settings, signing_in: bool, playing: bool) -> Vec<Action> {
        let entries = build(s, signing_in, playing, &[], &Status::Off)
            .into_iter()
            .filter_map(|i| match i {
                Item::Entry(e) => e.action,
                _ => None,
            });
        let always = [
            Action::ToggleDiscord,
            Action::ToggleFiller,
            Action::ToggleManga,
            Action::ToggleStartup,
            Action::CheckForUpdates,
            Action::Quit,
        ];
        entries.filter(|a| !always.contains(a)).collect()
    }

    #[test]
    fn gray_entries() {
        use Action::*;
        let mut s = Settings::default();
        assert_eq!(active(&s, false, false), [SignIn]);
        assert_eq!(active(&s, false, true), [SignIn, PickAnime]);
        assert!(text(&build(&s, true, false, &[], &Status::Off)).contains(&"Cancel login…".into()));
        s.access_token = "a".into();
        assert_eq!(active(&s, false, false), [ToggleProfile, SignIn, ToggleTracking]);
        s.discord_rpc = false;
        assert_eq!(active(&s, false, false), [SignIn, ToggleTracking]);
    }

    #[test]
    fn watch_parties() {
        let menu = |party: Status| text(&[watch_party(&party)]);
        let hosting = |connected, viewers| Status::Hosting {
            code: "TKDE-4829".into(),
            connected,
            viewers,
        };
        assert_eq!(
            menu(hosting(true, 1)),
            [
                "Watch party (hosting)",
                "> Hosting TKDE-4829 · 1 viewer",
                "> Copy invite link",
                "> End watch party"
            ]
        );
        assert_eq!(menu(hosting(true, 0))[1], "> Hosting TKDE-4829 · 0 viewers");
        assert_eq!(menu(hosting(false, 2))[1], "> Hosting TKDE-4829 · reconnecting…");
        let watching = |connected, host_here| Status::Watching {
            code: "TKDE-4829".into(),
            connected,
            host_here,
            saving: true,
        };
        assert_eq!(
            menu(watching(true, true)),
            [
                "Watch party (joined)",
                "> In party TKDE-4829",
                "> Copy invite link",
                "> x Update my AniList",
                "> Leave watch party"
            ]
        );
        assert_eq!(menu(watching(true, false))[1], "> In party TKDE-4829 · host is away");
        assert_eq!(menu(watching(false, false))[1], "> In party TKDE-4829 · reconnecting…");
    }

    #[test]
    fn ids() {
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(a));
        }
        assert_eq!(Action::from_id(0), None);
    }
}
