//! Updating, with a fake GitHub. Koushin runs from a folder of its own, so
//! it can really change its exe.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::programs::*;

/// GitHub, with one release.
struct GitHub {
    address: String,
    downloads: Arc<AtomicU32>,
}

impl GitHub {
    fn open(version: &'static str, exe: Vec<u8>, size: usize) -> GitHub {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let downloads = Arc::new(AtomicU32::new(0));
        let github = GitHub {
            address: address.clone(),
            downloads: downloads.clone(),
        };
        thread::spawn(move || {
            for client in server.incoming().flatten() {
                let (address, answer) = (address.clone(), &exe);
                if asked_for(&client).contains("/Koushin.exe") {
                    downloads.fetch_add(1, Ordering::SeqCst);
                    send(client, answer);
                    continue;
                }
                // The new one shouldn't find itself.
                let version = if downloads.load(Ordering::SeqCst) == 0 {
                    version
                } else {
                    "v0.0.1"
                };
                let other = json!({"name": "notes.txt", "browser_download_url": format!("{address}/notes"), "size": 1});
                let file = json!({"name": "Koushin.exe", "browser_download_url": format!("{address}/Koushin.exe"), "size": size});
                send(
                    client,
                    json!({"tag_name": version, "assets": [other, file]}).to_string().as_bytes(),
                );
            }
        });
        github
    }
}

fn asked_for(client: &TcpStream) -> String {
    let mut lines = BufReader::new(client).lines().map_while(Result::ok);
    let first = lines.next().unwrap_or_default();
    lines.find(|l| l.is_empty());
    first
}

fn send(mut client: TcpStream, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = client.write_all(head.as_bytes()).and_then(|()| client.write_all(body));
}

/// Koushin in a folder of its own.
struct Installed {
    test: &'static str,
    exe: PathBuf,
}

impl Installed {
    fn new(test: &'static str) -> Installed {
        let home = folder(test).parent().unwrap().to_path_buf();
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("Program")).unwrap();
        fs::create_dir_all(folder(test)).unwrap();
        let exe = home.join("Program").join("Koushin.exe");
        fs::copy(env!("CARGO_BIN_EXE_Koushin"), &exe).unwrap();
        Installed { test, exe }
    }

    fn start(&self, address: &str, github: &GitHub) -> Koushin {
        let mut command = Koushin::command(self.test, address, &self.exe);
        Koushin(command.env("KOUSHIN_UPDATES", &github.address).spawn().unwrap())
    }

    fn until_message(&self, part: &str) -> String {
        until(part, || {
            fs::read_to_string(messages(self.test)).ok().filter(|t| t.contains(part))
        })
    }

    fn files(&self) -> Vec<String> {
        let files = fs::read_dir(self.exe.parent().unwrap()).unwrap().flatten();
        files.map(|f| f.file_name().to_string_lossy().into_owned()).collect()
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = f() {
            return found;
        }
        assert!(Instant::now() < end, "never: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Whether the process runs from this exe.
fn is_from(pid: u32, exe: &Path) -> bool {
    let (mut text, mut size) = ([0u16; 1000], 1000);
    // SAFETY: only asks for the name, and the size is the real one.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let found = QueryFullProcessImageNameW(process, 0, text.as_mut_ptr(), &mut size);
        CloseHandle(process);
        found != 0 && Path::new(&String::from_utf16_lossy(&text[..size as usize])) == exe
    }
}

/// This version, with something behind it that Windows doesn't look at.
fn new_version() -> Vec<u8> {
    let mut exe = fs::read(env!("CARGO_BIN_EXE_Koushin")).unwrap();
    exe.extend_from_slice(b"the new version");
    exe
}

#[test]
fn updates_itself() {
    let koushin = Installed::new("update");
    let new = new_version();
    let github = GitHub::open("v99.0.0", new.clone(), new.len());
    // The new one has to wait until the old one lets go of this.
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let mut old = koushin.start(&address, &github);
    old.click(CHECK_FOR_UPDATES);

    let status = until("the old one closes", || old.0.try_wait().unwrap());
    assert!(status.success());
    let text = koushin.until_message("restart with the updated version");
    let question = format!("Current: {}\nLatest: 99.0.0\n\nUpdate now?", env!("CARGO_PKG_VERSION"));
    assert!(text.contains(&question), "{text}");
    assert!(fs::read(&koushin.exe).unwrap() == new);

    // It's open, and cleaned up behind the old one.
    until("the old exe is deleted", || {
        (koushin.files() == ["Koushin.exe"]).then_some(())
    });
    click(QUIT, |pid| is_from(pid, &koushin.exe));
    until("the new one closes", || fs::remove_file(&koushin.exe).ok());
    assert_eq!(github.downloads.load(Ordering::SeqCst), 1);
}

#[test]
fn asks_after_the_start() {
    let koushin = Installed::new("update-no");
    fs::write(messages(koushin.test), "no\n").unwrap();
    let github = GitHub::open("v99.0.0", new_version(), 0);
    let running = koushin.start("127.0.0.1:0", &github);
    koushin.until_message("Update now?");
    running.quit();
    assert_eq!(github.downloads.load(Ordering::SeqCst), 0);
    assert_eq!(koushin.files(), ["Koushin.exe"]);
}

#[test]
fn a_broken_download() {
    let koushin = Installed::new("update-broken");
    let github = GitHub::open("v99.0.0", b"MZ but not all of it".to_vec(), 5000);
    let running = koushin.start("127.0.0.1:0", &github);
    running.click(CHECK_FOR_UPDATES);
    koushin.until_message("[Koushin: Update failed] Failed to update:\ndownload incomplete (20 of 5000 bytes)");
    assert_eq!(koushin.files(), ["Koushin.exe"]);
    running.quit();
}

#[test]
fn nothing_new() {
    let koushin = Installed::new("update-none");
    let github = GitHub::open(concat!("v", env!("CARGO_PKG_VERSION")), Vec::new(), 0);
    let running = koushin.start("127.0.0.1:0", &github);
    running.click(CHECK_FOR_UPDATES);
    let text = koushin.until_message("You are up to date.");
    assert!(text.ends_with(concat!("Latest version: ", env!("CARGO_PKG_VERSION"), "\n")));
    running.quit();
}

#[test]
fn no_internet() {
    let koushin = Installed::new("update-offline");
    let nobody = GitHub {
        address: "http://127.0.0.1:1/".into(),
        downloads: Arc::default(),
    };
    let running = koushin.start("127.0.0.1:0", &nobody);
    running.click(CHECK_FOR_UPDATES);
    koushin.until_message("[Koushin: Update check failed] Could not check for updates:\n");
    running.quit();
}
