//! Named pipes: how programs on the same computer talk to each other. mpv and
//! Discord both have one.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::sync::mpsc;
use std::thread;

use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, FALSE, TRUE};
use windows_sys::Win32::Storage::FileSystem::{
    ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_INFORMATION, SECURITY_ANONYMOUS,
};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::CreateEventW;
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};

use super::wide;

const FOLDER: &str = r"\\.\pipe\";

/// Connects to a pipe. It fails right away if nobody has it open.
pub fn open(name: &str) -> io::Result<File> {
    let mut tries = 0;
    loop {
        // SECURITY_ANONYMOUS: whoever made the pipe can't act as this user.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_ANONYMOUS)
            .open(name);
        match file {
            // Someone else is connecting right now.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 5 => {
                tries += 1;
                // SAFETY: the name ends with a zero.
                unsafe { WaitNamedPipeW(wide(name).as_ptr(), 500) };
            }
            other => return other,
        }
    }
}

// if this breaks i'm uninstalling windows
/// Calls `opened` with the full name of every pipe that is made from now on,
/// from its own thread. Windows reports them like new files in a folder.
pub fn watch(opened: impl Fn(&str) + Send + 'static) -> io::Result<()> {
    let folder = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
        .open(FOLDER)?;
    let (ready, started) = mpsc::channel();
    thread::spawn(move || {
        let _ = watch_folder(&folder, &opened, &ready);
    });
    // Once this answers, nothing is missed.
    started
        .recv()
        .unwrap_or_else(|_| Err(io::Error::other("the pipe watcher stopped")))
}

fn watch_folder(folder: &File, opened: &impl Fn(&str), ready: &mpsc::Sender<io::Result<()>>) -> io::Result<()> {
    // SAFETY: a new event that only this function uses. It's closed at the end.
    let event = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
    if event.is_null() {
        let _ = ready.send(Err(io::Error::last_os_error()));
        return Err(io::Error::last_os_error());
    }
    // SAFETY: see above.
    let _close = unsafe { OwnedHandle::from_raw_handle(event as _) };
    // u32 because Windows wants the buffer aligned.
    let mut buffer = vec![0u32; 1024];
    let mut first = true;
    loop {
        // SAFETY: `buffer` and `job` stay where they are until Windows is done
        // with them: GetOverlappedResult waits for that.
        let size = unsafe {
            let mut job: OVERLAPPED = std::mem::zeroed();
            job.hEvent = event;
            let bytes = (buffer.len() * 4) as u32;
            let handle = folder.as_raw_handle() as _;
            let to = buffer.as_mut_ptr().cast();
            if ReadDirectoryChangesW(
                handle,
                to,
                bytes,
                FALSE,
                FILE_NOTIFY_CHANGE_FILE_NAME,
                ptr::null_mut(),
                &mut job,
                None,
            ) == 0
            {
                let e = io::Error::last_os_error();
                if first {
                    let _ = ready.send(Err(io::Error::last_os_error()));
                }
                return Err(e);
            }
            if first {
                first = false;
                let _ = ready.send(Ok(()));
            }
            let mut size = 0;
            if GetOverlappedResult(handle, &job, &mut size, TRUE) == 0 {
                return Err(io::Error::last_os_error());
            }
            size as usize
        };
        // SAFETY: Windows wrote `size` bytes, and u32s can be read as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size.min(buffer.len() * 4)) };
        for name in added(bytes) {
            opened(&format!("{FOLDER}{name}"));
        }
    }
}

/// The new names in what ReadDirectoryChangesW wrote.
fn added(mut bytes: &[u8]) -> Vec<String> {
    const NAME: usize = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
    let mut names = Vec::new();
    while bytes.len() >= NAME {
        let number = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let (next, action, len) = (number(0) as usize, number(4), number(8) as usize);
        if let Some(name) = bytes.get(NAME..NAME + len).filter(|_| action == FILE_ACTION_ADDED) {
            let name: Vec<u16> = name.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
            // New pipes have a backslash in front.
            names.push(String::from_utf16_lossy(&name).trim_start_matches('\\').to_string());
        }
        if next == 0 || next > bytes.len() {
            break;
        }
        bytes = &bytes[next..];
    }
    names
}
