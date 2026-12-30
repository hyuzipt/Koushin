//! "Run on Windows startup" and the Start Menu, in a part of the registry
//! that only these tests use.

use std::fs;
use std::path::PathBuf;
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Registry::{RegDeleteTreeW, RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

use crate::programs::*;

/// The registry of one test. It's removed when the test ends.
struct Registry(String);

impl Registry {
    fn new(test: &str) -> Registry {
        Registry(format!(r"Software\KoushinTest-{}-{test}", std::process::id()))
    }

    fn run(&self) -> Option<String> {
        self.get(r"Microsoft\Windows\CurrentVersion\Run", "Koushin")
    }

    fn get(&self, key: &str, name: &str) -> Option<String> {
        let key = wide(&format!(r"{}\{key}", self.0));
        let (mut text, mut size) = ([0u16; 1000], 2000);
        let (to, none) = (text.as_mut_ptr().cast(), ptr::null_mut());
        let name = wide(name);
        // SAFETY: the names end with a zero, and the size is the real one.
        let error = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                none,
                to,
                &mut size,
            )
        };
        (error == 0).then(|| String::from_utf16(&text[..size as usize / 2 - 1]).unwrap())
    }

    fn until(&self, want: Option<&str>) {
        let end = Instant::now() + Duration::from_secs(5);
        while self.run().as_deref() != want {
            assert!(Instant::now() < end, "{:?}, not {want:?}", self.run());
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        // SAFETY: only the key of this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
    }
}

fn shortcut(test: &str) -> PathBuf {
    let appdata = folder(test).parent().unwrap().to_path_buf();
    appdata.join(r"Microsoft\Windows\Start Menu\Programs\Koushin\Koushin.lnk")
}

const EXE: &str = env!("CARGO_BIN_EXE_Koushin");

fn start(test: &str, registry: &Registry) -> Koushin {
    let mut command = Koushin::command(test, "127.0.0.1:0", EXE);
    Koushin(command.env("KOUSHIN_REGISTRY", &registry.0).spawn().unwrap())
}

#[test]
fn starts_with_windows() {
    let test = "startup";
    let _ = fs::remove_dir_all(folder(test).parent().unwrap());
    let registry = Registry::new(test);
    let on = format!("\"{EXE}\" --autostart");

    // On for new users, with a shortcut that has the exe in it.
    let koushin = start(test, &registry);
    registry.until(Some(&on));
    let end = Instant::now() + Duration::from_secs(5);
    let link = loop {
        match fs::read(shortcut(test)) {
            Ok(link) if !link.is_empty() => break link,
            _ => assert!(Instant::now() < end, "no shortcut"),
        }
        thread::sleep(Duration::from_millis(20));
    };
    // Links to watch parties open it too.
    let links = r"Classes\koushin";
    assert_eq!(registry.get(links, "").as_deref(), Some("URL:Koushin watch party"));
    assert_eq!(registry.get(links, "URL Protocol").as_deref(), Some(""));
    let command = registry.get(&format!(r"{links}\shell\open\command"), "");
    assert_eq!(command, Some(format!("\"{EXE}\" \"%1\"")));
    let icon = registry.get(&format!(r"{links}\DefaultIcon"), "");
    assert_eq!(icon, Some(format!("\"{EXE}\",0")));
    let name: Vec<u8> = EXE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(link.windows(name.len()).any(|part| part == name));

    koushin.click(TOGGLE_STARTUP);
    registry.until(None);
    koushin.click(TOGGLE_STARTUP);
    registry.until(Some(&on));
    koushin.click(TOGGLE_STARTUP);
    registry.until(None);
    koushin.quit();

    // It stays off, and a shortcut that's already there isn't changed.
    fs::write(shortcut(test), "mine").unwrap();
    let koushin = start(test, &registry);
    koushin.click(TOGGLE_DISCORD); // so it's really started
    koushin.quit();
    assert_eq!(registry.run(), None);
    assert_eq!(fs::read(shortcut(test)).unwrap(), b"mine");
    assert!(!messages(test).exists());
}

/// A copy that's being worked on doesn't take the place of the real one.
#[test]
fn test_copies_stay_away() {
    let test = "test-copy";
    let _ = fs::remove_dir_all(folder(test).parent().unwrap());
    let koushin = Koushin::start_again(test, "127.0.0.1:0");
    koushin.click(TOGGLE_DISCORD);
    koushin.quit();
    assert!(!shortcut(test).exists());
}
