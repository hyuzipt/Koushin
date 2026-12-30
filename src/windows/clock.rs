//! What the clock of this computer knows.

use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

/// How long the computer has been on, without the time it was asleep.
pub fn awake() -> Duration {
    let mut time = 0;
    // SAFETY: Windows only fills in the number, in steps of 100 ns.
    unsafe { QueryUnbiasedInterruptTime(&mut time) };
    Duration::from_nanos(time.saturating_mul(100))
}

/// How many minutes the time here was ahead of UTC at that moment, in
/// milliseconds since 1970.
pub fn zone(time: i64) -> i32 {
    /// Windows starts to count in 1601.
    const FROM_1601: i64 = 11_644_473_600_000;
    const MINUTE: i64 = 60 * 10_000_000;
    let utc = ((time + FROM_1601).max(0) as u64).saturating_mul(10_000);
    let mut there = FILETIME {
        dwLowDateTime: utc as u32,
        dwHighDateTime: (utc >> 32) as u32,
    };
    let mut date = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: Windows only reads and fills in what's above. Without a time
    // zone it takes the one of this computer.
    let known = unsafe {
        FileTimeToSystemTime(&there, &mut date) != 0
            && SystemTimeToTzSpecificLocalTime(ptr::null(), &date, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut there) != 0
    };
    if !known {
        return 0;
    }
    let local = i64::from(there.dwHighDateTime) << 32 | i64::from(there.dwLowDateTime);
    // Milliseconds stay the same, so this is always a whole number of minutes.
    ((local - utc as i64) / MINUTE) as i32
}
