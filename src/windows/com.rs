//! Some parts of Windows only work after "COM" is started on the thread.

use std::ptr;

use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};

// what the fuck is a COM
/// Runs `f` with COM. For threads of their own, not the tray's.
pub fn with_com<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: it's stopped on the same thread, and only if it started.
    unsafe {
        let started = CoInitializeEx(ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) >= 0;
        let result = f();
        if started {
            CoUninitialize();
        }
        result
    }
}
