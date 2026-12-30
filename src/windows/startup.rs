//! Starting together with Windows, the shortcut in the Start Menu, and what
//! else Windows should know about this exe.

use std::path::PathBuf;
use std::{env, fs, io, thread};

use super::{registry, shortcut};
use crate::{config, links, log};

/// Koushin gets this when Windows starts it.
pub const AUTOSTART: &str = "--autostart";

/// Lets Windows start this exe, or not anymore.
pub fn run_with_windows(on: bool) -> io::Result<()> {
    let key = format!(r"{}\Microsoft\Windows\CurrentVersion\Run", config::registry());
    if !on {
        return registry::remove(&key, "Koushin");
    }
    let command = format!("\"{}\" {AUTOSTART}", env::current_exe()?.display());
    registry::set(&key, "Koushin", &command)
}

/// Every start, because the exe could be somewhere else now.
pub fn refresh(on: bool) {
    if !config::is_release() {
        return;
    }
    if let Err(e) = run_with_windows(on) {
        log::write(&format!("startup: failed to apply auto-start setting: {e}"));
    }
    if let Err(e) = links::register() {
        log::write(&format!("protocol: failed to register koushin:// links: {e}"));
    }
    let Some(file) = shortcut_file().filter(|f| !f.exists()) else {
        return;
    };
    thread::spawn(move || {
        let made = env::current_exe().and_then(|exe| {
            fs::create_dir_all(file.parent().unwrap_or(&file))?;
            shortcut::make(&file, &exe)
        });
        if let Err(e) = made {
            log::write(&format!("startmenu: failed to make the shortcut: {e}"));
        }
    });
}

fn shortcut_file() -> Option<PathBuf> {
    let base = env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Koushin\Koushin.lnk"))
}
