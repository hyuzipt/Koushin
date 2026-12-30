//! Text in the user's own part of the registry (`HKEY_CURRENT_USER`).

use std::{io, ptr};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use super::wide;

fn check(error: u32) -> io::Result<()> {
    if error == ERROR_SUCCESS {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(error as i32))
}

// i hope whoever came up with the registry went to hell
/// Writes a text, unless it's already there.
pub fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    let bytes = value.len() * 2;
    // One more, so a longer text doesn't look the same.
    let mut now = vec![0u16; value.len() + 1];
    let mut size = now.len() as u32 * 2;
    let none = ptr::null_mut();
    // SAFETY: the names end with a zero, and the sizes are the real ones.
    unsafe {
        let (key, name) = (key.as_ptr(), name.as_ptr());
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            none,
            now.as_mut_ptr().cast(),
            &mut size,
        );
        if found == ERROR_SUCCESS && size as usize == bytes && now.starts_with(&value) {
            return Ok(());
        }
        check(RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            REG_SZ,
            value.as_ptr().cast(),
            bytes as u32,
        ))
    }
}

pub fn remove(key: &str, name: &str) -> io::Result<()> {
    // SAFETY: the names end with a zero.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        error => check(error),
    }
}
