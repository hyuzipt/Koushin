//! Messages in a window of their own. They wait for an answer, so they're
//! never for the tray's thread.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::ptr;

use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
};

use super::wide;
use crate::config;

pub fn info(title: &str, text: &str) {
    show(title, text, MB_OK | MB_ICONINFORMATION);
}

pub fn error(title: &str, text: &str) {
    show(title, text, MB_OK | MB_ICONERROR);
}

pub fn ask(title: &str, text: &str) -> bool {
    show(title, text, MB_YESNO | MB_ICONQUESTION) == IDYES
}

fn show(title: &str, text: &str, style: u32) -> i32 {
    let file = config::instead_of_messages();
    if !file.is_empty() {
        // The answer is yes, unless the file starts with "no".
        let no = fs::read_to_string(&file).is_ok_and(|t| t.starts_with("no"));
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
            let _ = file.write_all(format!("[{title}] {text}\n").as_bytes());
        }
        return if no { 0 } else { IDYES };
    }
    let style = style | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: both texts end with a zero and live until the window closes.
    unsafe { MessageBoxW(ptr::null_mut(), wide(text).as_ptr(), wide(title).as_ptr(), style) }
}
