//! Opens a page in the user's own browser.

use std::{fs, ptr, thread};

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{com::with_com, wide};
use crate::{config, log};

/// Only web addresses, because Windows would open anything.
pub fn open(address: &str) {
    if !address.starts_with("https://") && !address.starts_with("http://") {
        log::write("browser: that's not a web address");
        return;
    }
    let file = config::instead_of_browser();
    if !file.is_empty() {
        let _ = fs::write(file, address);
        return;
    }
    let address = wide(address);
    // A browser that takes long to start shouldn't hold up the menu.
    thread::spawn(move || {
        let (window, none) = (ptr::null_mut(), ptr::null());
        // SAFETY: the texts end with a zero and live until the end.
        let result = with_com(|| unsafe {
            ShellExecuteW(window, wide("open").as_ptr(), address.as_ptr(), none, none, SW_SHOWNORMAL) as usize
        });
        if result <= 32 {
            log::write(&format!("browser: couldn't be opened ({result})"));
        }
    });
}
