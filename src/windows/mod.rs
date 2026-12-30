pub mod browser;
pub mod cipher;
pub mod clipboard;
pub mod clock;
mod com;
pub mod http;
pub mod message;
pub mod pipe;
pub mod registry;
mod shortcut;
pub mod socket;
pub mod startup;
pub mod tray;

use std::path::Path;
use std::ptr;

use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCryptHash, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// Text the way Windows wants it: UTF-16 with a zero at the end.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The date and time on this computer: "2026-12-27 21:05:09".
pub fn local_time() -> String {
    // SAFETY: Windows only fills in the numbers.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    let (date, time) = ((t.wYear, t.wMonth, t.wDay), (t.wHour, t.wMinute, t.wSecond));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        date.0, date.1, date.2, time.0, time.1, time.2
    )
}

/// Bytes that nobody can guess.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    // SAFETY: Windows fills in exactly this many bytes.
    let status = unsafe { BCryptGenRandom(ptr::null_mut(), bytes.as_mut_ptr(), N as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert_eq!(status, 0, "no random numbers");
    bytes
}

/// Letters and numbers that nobody can guess.
pub fn secret() -> String {
    hex(&random::<18>())
}

pub fn hide(folder: &Path) {
    let name = wide(&folder.to_string_lossy());
    // SAFETY: the name ends with a zero.
    unsafe {
        let now = GetFileAttributesW(name.as_ptr());
        if now != INVALID_FILE_ATTRIBUTES && now & FILE_ATTRIBUTE_HIDDEN == 0 {
            SetFileAttributesW(name.as_ptr(), now | FILE_ATTRIBUTE_HIDDEN);
        }
    }
}

pub fn sha256(data: &[u8]) -> String {
    let mut sum = [0u8; 32];
    let (none, size) = (ptr::null_mut(), data.len() as u32);
    // SAFETY: Windows only reads `data` and fills in the 32 bytes.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, none, 0, data.as_ptr(), size, sum.as_mut_ptr(), 32) };
    assert_eq!(status, 0, "no checksums");
    hex(&sum)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256() {
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(super::sha256(b"abc"), want);
    }
}
