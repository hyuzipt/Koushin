//! Puts text on the clipboard.

use std::time::Duration;
use std::{fs, io, ptr, thread};

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use super::wide;
use crate::config;

const TEXT: u32 = 13; // CF_UNICODETEXT

pub fn copy(text: &str) -> io::Result<()> {
    let file = config::instead_of_clipboard();
    if !file.is_empty() {
        return fs::write(file, text);
    }
    let text = wide(text);
    // Another program can have it for a moment.
    let mut tries = 0;
    // SAFETY: only opens it. Everything below happens on this thread.
    while unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
        tries += 1;
        if tries == 10 {
            return Err(io::Error::other("the clipboard is busy"));
        }
        thread::sleep(Duration::from_millis(25));
    }
    let result = put(&text);
    // SAFETY: it's open.
    unsafe { CloseClipboard() };
    result
}

/// Only while the clipboard is open.
fn put(text: &[u16]) -> io::Result<()> {
    // SAFETY: the memory is as big as the text. It belongs to Windows once
    // it's on the clipboard, and is freed here if it doesn't get there.
    unsafe {
        if EmptyClipboard() == 0 {
            return Err(io::Error::last_os_error());
        }
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let to = GlobalLock(memory).cast::<u16>();
        if !to.is_null() {
            ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
            GlobalUnlock(memory);
            if !SetClipboardData(TEXT, memory).is_null() {
                return Ok(());
            }
        }
        let e = io::Error::last_os_error();
        GlobalFree(memory);
        Err(e)
    }
}
