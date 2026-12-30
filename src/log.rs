//! The log, `koushin.log`: one line for everything worth knowing later.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::panic;

use crate::{files, windows};

const NAME: &str = "koushin.log";
const MAX_SIZE: u64 = 1 << 20;

// dear diary, today i wasted 4 hours on this shit
/// Adds a line. Errors don't matter here.
pub fn write(text: &str) {
    if cfg!(test) {
        return; // it would be the real log
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(files::path(NAME)) {
        let _ = file.write_all(format!("{} {text}\n", windows::local_time()).as_bytes());
    }
}

/// Starts a new log when the old one is big, and logs crashes from now on.
pub fn start() {
    let path = files::path(NAME);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_SIZE) {
        let _ = fs::rename(&path, files::path("koushin.log.1"));
    }
    panic::set_hook(Box::new(|info| write(&info.to_string())));
}
