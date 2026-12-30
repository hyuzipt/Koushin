//! The icon next to the clock and its menu.

use std::cell::RefCell;
use std::mem;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::wide;
use crate::discord::Discord;
use crate::menu::{self, Action, Item};
use crate::player::Player;
use crate::{close, stats, wrapped};

const NAME: &str = "Koushin";
const ICON_USED: u32 = WM_APP + 1;
const PARTY_CHANGED: u32 = WM_APP + 2;

struct Tray {
    player: Player,
    discord: Discord,
    icon: NOTIFYICONDATAW,
    text: String,
    /// Windows sends this when the taskbar starts again.
    taskbar_made: u32,
}

/// The tray's window, for `quit`.
static WINDOW: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(ptr::null_mut());
/// The menu, while it's open.
static MENU: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

thread_local! {
    /// Only this thread has the window, and Windows calls `on_message` on it.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Shows the icon until someone clicks Quit.
pub fn run(player: Player, discord: Discord) {
    // SAFETY: plain window calls with zero-terminated names that live long
    // enough. Everything happens on this thread.
    unsafe {
        let module = GetModuleHandleW(ptr::null());
        let class_name = wide("KoushinTray");
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module,
            lpszClassName: class_name.as_ptr(),
            ..mem::zeroed()
        };
        RegisterClassW(&class);
        let title = wide(NAME);
        // Never shown. It's a normal window because others don't hear about a new taskbar.
        let none = ptr::null_mut();
        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            none,
            none,
            module,
            ptr::null(),
        );
        if window.is_null() {
            return;
        }
        let size = |n| GetSystemMetrics(n);
        let image = LoadImageW(
            module,
            wide("APP").as_ptr(),
            IMAGE_ICON,
            size(SM_CXSMICON),
            size(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        let mut icon: NOTIFYICONDATAW = mem::zeroed();
        icon.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
        icon.hWnd = window;
        icon.uID = 1;
        icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        icon.uCallbackMessage = ICON_USED;
        icon.hIcon = image as _;
        let mut tray = Tray {
            player,
            discord,
            icon,
            text: String::new(),
            taskbar_made: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        };
        tray.set_text(NAME);
        // If the taskbar isn't there yet, TaskbarCreated comes later.
        Shell_NotifyIconW(NIM_ADD, &tray.icon);
        TRAY.set(Some(tray));
        WINDOW.store(window, Ordering::Release);

        let mut message = mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

impl Tray {
    fn set_text(&mut self, text: &str) -> bool {
        if text == self.text {
            return false;
        }
        self.text = text.to_string();
        let mut tip = [0; 128];
        for (to, from) in tip[..127].iter_mut().zip(text.encode_utf16()) {
            *to = from;
        }
        self.icon.szTip = tip;
        true
    }
}

/// Closes Koushin, like clicking Quit. Any thread can ask for it.
pub fn quit() {
    // SAFETY: only sends a message, and Windows checks if the window exists.
    unsafe { PostMessageW(WINDOW.load(Ordering::Acquire), WM_COMMAND, Action::Quit.id(), 0) };
}

/// Shows how the watch party is now, if someone has the menu open.
pub fn party_changed() {
    if !MENU.load(Ordering::Acquire).is_null() {
        // SAFETY: only sends a message.
        unsafe { PostMessageW(WINDOW.load(Ordering::Acquire), PARTY_CHANGED, 0, 0) };
    }
}

/// Runs `f` with the tray, unless it's already in use.
fn with_tray<T>(f: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with(|t| t.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        ICON_USED => {
            match l as u32 {
                // The text is only made when someone looks at it.
                WM_MOUSEMOVE => {
                    with_tray(|t| {
                        let text = t.player.text().unwrap_or_else(|| NAME.to_string());
                        if t.set_text(&text) {
                            Shell_NotifyIconW(NIM_MODIFY, &t.icon);
                        }
                    });
                }
                WM_LBUTTONUP | WM_RBUTTONUP => menu(window),
                _ => {}
            }
            0
        }
        PARTY_CHANGED => {
            let menu = MENU.load(Ordering::Acquire);
            if !menu.is_null() {
                update(menu, &menu::party());
            }
            0
        }
        // An entry of the menu was clicked.
        WM_COMMAND => {
            match Action::from_id(w & 0xffff) {
                Some(Action::Quit) => {
                    DestroyWindow(window);
                }
                Some(action) => {
                    // Not inside `with_tray`, because this can take a moment.
                    let parts = with_tray(|t| (t.player.clone(), t.discord.clone()));
                    if let Some((player, discord)) = parts {
                        menu::click(action, &player, &discord);
                    }
                }
                None => {}
            }
            0
        }
        // The computer closes, and doesn't wait for long.
        WM_ENDSESSION if w != 0 => {
            close();
            0
        }
        WM_POWERBROADCAST => {
            if matches!(w as u32, PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC) {
                stats::power_changed();
                wrapped::wake();
            }
            1
        }
        WM_DESTROY => {
            with_tray(|t| Shell_NotifyIconW(NIM_DELETE, &t.icon));
            PostQuitMessage(0);
            0
        }
        _ => {
            if with_tray(|t| t.taskbar_made) == Some(message) {
                with_tray(|t| Shell_NotifyIconW(NIM_ADD, &t.icon));
                return 0;
            }
            DefWindowProcW(window, message, w, l)
        }
    }
}

// what the fuck
/// SAFETY: `window` must be the tray's window, on its own thread.
unsafe fn menu(window: HWND) {
    let Some(player) = with_tray(|t| t.player.clone()) else {
        return;
    };
    let menu = CreatePopupMenu();
    // Before it's filled, so no news gets lost in between.
    MENU.store(menu, Ordering::Release);
    fill(menu, &menu::items(&player));
    let mut mouse = POINT { x: 0, y: 0 };
    GetCursorPos(&mut mouse);
    // Without this the menu stays open when someone clicks next to it.
    SetForegroundWindow(window);
    // A click comes back as WM_COMMAND.
    TrackPopupMenu(
        menu,
        TPM_BOTTOMALIGN | TPM_LEFTALIGN,
        mouse.x,
        mouse.y,
        0,
        window,
        ptr::null(),
    );
    PostMessageW(window, WM_NULL, 0, 0);
    MENU.store(ptr::null_mut(), Ordering::Release);
    DestroyMenu(menu); // and the ones inside it
}

unsafe fn fill(menu: HMENU, items: &[Item]) {
    for item in items {
        match item {
            Item::Line => AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()),
            Item::More(text, more) => {
                let inside = CreatePopupMenu();
                fill(inside, more);
                AppendMenuW(menu, MF_POPUP, inside as usize, label(text).as_ptr())
            }
            Item::Entry(e) => {
                let gray = if e.action.is_none() { MF_GRAYED } else { 0 };
                let checked = if e.checked { MF_CHECKED } else { 0 };
                AppendMenuW(
                    menu,
                    MF_STRING | gray | checked,
                    e.action.map_or(0, Action::id),
                    label(&e.text).as_ptr(),
                )
            }
        };
    }
}

/// Changes the texts inside `item`, if the menu has it.
unsafe fn update(menu: HMENU, item: &Item) {
    let Item::More(title, more) = item else { return };
    let Some(n) = (0..GetMenuItemCount(menu)).find(|n| text_of(menu, *n as u32) == label(title)) else {
        return;
    };
    let inside = GetSubMenu(menu, n);
    for (n, item) in (0..).zip(more) {
        let Item::Entry(e) = item else { continue };
        let mut text = label(&e.text);
        if text_of(inside, n) != text {
            let mut info: MENUITEMINFOW = mem::zeroed();
            info.cbSize = mem::size_of::<MENUITEMINFOW>() as u32;
            info.fMask = MIIM_STRING;
            info.dwTypeData = text.as_mut_ptr();
            SetMenuItemInfoW(inside, n, 1, &info);
        }
    }
}

unsafe fn text_of(menu: HMENU, n: u32) -> Vec<u16> {
    let mut text = [0; 256];
    let length = GetMenuStringW(menu, n, text.as_mut_ptr(), 256, MF_BYPOSITION);
    text[..=length as usize].to_vec()
}

/// & would underline the next letter.
fn label(text: &str) -> Vec<u16> {
    wide(&text.replace('&', "&&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewers_come_and_go() {
        let party = |title, viewers: &str| {
            let entry = |text: &str| {
                Item::Entry(menu::Entry {
                    text: text.into(),
                    checked: false,
                    action: None,
                })
            };
            Item::More(title, vec![entry(viewers), entry("End")])
        };
        // SAFETY: a menu that's never shown.
        unsafe {
            let menu = CreatePopupMenu();
            fill(menu, &[Item::Line, party("Hosting", "0 viewers"), Item::Line]);
            let texts = || [0, 1].map(|n| String::from_utf16_lossy(&text_of(GetSubMenu(menu, 1), n)));
            update(menu, &party("Hosting", "1 viewer"));
            assert_eq!(texts(), ["1 viewer\0", "End\0"]);
            // It's over, but the menu is still open.
            update(menu, &party("Watch party", "Host"));
            assert_eq!(texts(), ["1 viewer\0", "End\0"]);
            DestroyMenu(menu);
        }
    }
}
