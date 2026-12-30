//! Makes shortcuts, the way Windows itself does (`IShellLinkW`).

use std::ffi::c_void;
use std::path::Path;
use std::{io, mem, ptr};

use windows_sys::core::GUID;
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_sys::Win32::UI::Shell::ShellLink;

use super::{com::with_com, wide};

const SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// An object from Windows: a pointer to a list of its functions.
struct Object(*mut c_void);

// The functions used here, by their place in that list.
const QUERY_INTERFACE: usize = 0;
const RELEASE: usize = 2;
const SAVE: usize = 6;
const SET_DESCRIPTION: usize = 7;
const SET_FOLDER: usize = 9;
const SET_ICON: usize = 17;
const SET_PATH: usize = 20;

type QueryInterface = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
type Release = unsafe extern "system" fn(*mut c_void) -> u32;
type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
/// `SetIconLocation` and `Save`: a text and a number.
type SetTextAndNumber = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;

impl Object {
    /// SAFETY: `F` must be the type of the function at that place.
    unsafe fn function<F: Copy>(&self, place: usize) -> F {
        let list = *self.0.cast::<*const *const c_void>();
        mem::transmute_copy(&*list.add(place))
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: every object has it, and nothing uses this one afterwards.
        unsafe { self.function::<Release>(RELEASE)(self.0) };
    }
}

fn check(result: i32) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

// all this for ONE shortcut fuck offffffffff
/// Makes a shortcut `file` to the program `exe`.
pub fn make(file: &Path, exe: &Path) -> io::Result<()> {
    let text = |p: &Path| wide(&p.to_string_lossy());
    let folder = exe.parent().map(text).unwrap_or_default();
    let (file, exe, name) = (text(file), text(exe), wide("Koushin"));
    // SAFETY: the types and places are the ones from Windows' own headers,
    // and all texts end with a zero and live until the end.
    with_com(|| unsafe {
        let (mut link, mut saver) = (ptr::null_mut(), ptr::null_mut());
        let none = ptr::null_mut();
        check(CoCreateInstance(
            &ShellLink,
            none,
            CLSCTX_INPROC_SERVER,
            &SHELL_LINK,
            &mut link,
        ))?;
        let link = Object(link);
        check(link.function::<SetText>(SET_PATH)(link.0, exe.as_ptr()))?;
        check(link.function::<SetText>(SET_FOLDER)(link.0, folder.as_ptr()))?;
        check(link.function::<SetText>(SET_DESCRIPTION)(link.0, name.as_ptr()))?;
        check(link.function::<SetTextAndNumber>(SET_ICON)(link.0, exe.as_ptr(), 0))?;
        check(link.function::<QueryInterface>(QUERY_INTERFACE)(
            link.0,
            &PERSIST_FILE,
            &mut saver,
        ))?;
        let saver = Object(saver);
        check(saver.function::<SetTextAndNumber>(SAVE)(saver.0, file.as_ptr(), 1))
    })
}
