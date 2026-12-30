//! Checking for a new version, and changing to it if the user wants to.

mod release;
mod swap;

pub use swap::{clean_up, UPDATED};

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use release::Release;

use crate::log;
use crate::stats::{self, Update};
use crate::windows::{message, tray};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// One check at a time, so there's never more than one question.
static CHECKING: AtomicBool = AtomicBool::new(false);
/// Clicked by hand, so also say it when there's nothing new.
static CLICKED: AtomicBool = AtomicBool::new(false);
/// The new version, once it's found.
static NEW: Mutex<Option<String>> = Mutex::new(None);

pub fn menu_text() -> String {
    match &*NEW.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(version) => format!("Update available ({version})…"),
        None => "Check for updates…".into(),
    }
}

/// Once, shortly after the start.
pub fn check_later() {
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(5));
        check();
    });
}

/// "Check for updates…"
pub fn click() {
    CLICKED.store(true, SeqCst);
    thread::spawn(check);
}

fn check() {
    if CHECKING.swap(true, SeqCst) {
        return;
    }
    let found = release::latest();
    let clicked = CLICKED.swap(false, SeqCst);
    match found {
        Ok(new) if release::is_newer(CURRENT, &new.version) => offer(&new, clicked),
        Ok(same) => {
            checked(clicked, "current", &same.version);
            if clicked {
                let text = format!(
                    "You are up to date.\nCurrent version: {CURRENT}\nLatest version: {}",
                    same.version
                );
                message::info("Koushin", &text);
            }
        }
        Err(e) => {
            checked(clicked, "failed", "");
            if clicked {
                message::error("Koushin: Update check failed", &format!("Could not check for updates:\n{e}"));
            }
        }
    }
    CLICKED.store(false, SeqCst);
    CHECKING.store(false, SeqCst);
}

fn checked(manual: bool, result: &'static str, latest: &str) {
    let update = Update {
        manual,
        result: result.into(),
        from: CURRENT.into(),
        to: latest.into(),
    };
    let kind = if result == "installed" {
        stats::event::UPDATED
    } else {
        stats::event::UPDATE_CHECK
    };
    stats::update(kind, update);
}

fn offer(new: &Release, clicked: bool) {
    let version = &new.version;
    *NEW.lock().unwrap_or_else(PoisonError::into_inner) = Some(version.clone());
    let question = format!("A new version of Koushin is available.\n\nCurrent: {CURRENT}\nLatest: {version}\n\nUpdate now?");
    let yes = message::ask("Koushin: Update available", &question);
    checked(clicked, if yes { "available" } else { "declined" }, version);
    if !yes {
        return;
    }
    let updated = new.download().and_then(|exe| swap::put_in_place(&exe)).and_then(|new| {
        message::info(
            "Koushin: Updating",
            "Koushin will now close and restart with the updated version.",
        );
        new.start()
    });
    match updated {
        // The new version waits until this one is closed.
        Ok(()) => {
            checked(false, "installed", version);
            tray::quit();
        }
        Err(e) => {
            log::write(&format!("update: {e}"));
            message::error("Koushin: Update failed", &format!("Failed to update:\n{e}"));
        }
    }
}
