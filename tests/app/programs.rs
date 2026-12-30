//! Koushin, and a fake mpv and Discord for it to talk to.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_COMMAND};

use crate::anilist;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn make_pipe(name: &str) -> File {
    // SAFETY: a new pipe with a valid name; the File closes it.
    unsafe {
        let h = CreateNamedPipeW(
            wide(name).as_ptr(),
            PIPE_ACCESS_DUPLEX,
            0,
            255,
            65536,
            65536,
            0,
            std::ptr::null(),
        );
        assert_ne!(h, INVALID_HANDLE_VALUE, "{}", std::io::Error::last_os_error());
        File::from_raw_handle(h as _)
    }
}

fn wait_for_client(pipe: &File) {
    // SAFETY: the pipe is open. An error means that the client was faster.
    unsafe { ConnectNamedPipe(pipe.as_raw_handle() as _, std::ptr::null_mut()) };
}

/// Whether there's something to read, or `None` when the other side is gone.
fn has_data(pipe: &File) -> Option<bool> {
    let (none, mut size) = (std::ptr::null_mut::<u32>(), 0);
    // SAFETY: only asks for the number of bytes.
    let open = unsafe { PeekNamedPipe(pipe.as_raw_handle() as _, none.cast(), 0, none, &mut size, none) };
    (open != 0).then_some(size > 0)
}

/// The numbers of `menu::Action`.
pub const TOGGLE_DISCORD: usize = 1;
pub const QUIT: usize = 2;
pub const TOGGLE_PROFILE: usize = 3;
pub const SIGN_IN: usize = 4;
pub const PICK_ANIME: usize = 5;
pub const TOGGLE_TRACKING: usize = 6;
pub const TOGGLE_STARTUP: usize = 7;
pub const CHECK_FOR_UPDATES: usize = 8;
pub const TOGGLE_FILLER: usize = 9;
pub const OPEN_THEME: usize = 10;
pub const TOGGLE_MANGA: usize = 14;
pub const HOST_PARTY: usize = 15;
pub const JOIN_PARTY: usize = 16;
pub const COPY_INVITE: usize = 17;
pub const TOGGLE_SAVING: usize = 18;
pub const LEAVE_PARTY: usize = 19;
pub const OPEN_WRAPPED: usize = 20;

/// A program that is closed when the test ends.
pub struct Koushin(pub Child);

impl Koushin {
    /// Every test has its own pipes and its own empty folder.
    pub fn start(test: &str) -> Koushin {
        let _ = fs::remove_dir_all(folder(test));
        Koushin::start_again(test, "127.0.0.1:0")
    }

    /// Keeps what's in the folder. Only one Koushin can have the address,
    /// but port 0 is a new one every time.
    pub fn start_again(test: &str, address: &str) -> Koushin {
        Koushin(
            Koushin::command(test, address, env!("CARGO_BIN_EXE_Koushin"))
                .spawn()
                .unwrap(),
        )
    }

    /// For tests that need something else too.
    pub fn command(test: &str, address: &str, exe: impl AsRef<OsStr>) -> Command {
        fs::create_dir_all(folder(test)).unwrap();
        let mut c = Command::new(exe);
        c.env("MPV_PIPE", mpv_name(test)).env("DISCORD_PIPE", discord_name(test));
        c.env("APPDATA", folder(test).parent().unwrap())
            .env("KOUSHIN_ADDRESS", address)
            .env("KOUSHIN_ANILIST", anilist::address())
            .env("KOUSHIN_SIGN_IN", sign_in_address(test))
            .env("KOUSHIN_BROWSER", browser(test))
            .env("KOUSHIN_MESSAGES", messages(test))
            .env("KOUSHIN_CLIPBOARD", clipboard(test))
            .env("KOUSHIN_RELAY_URL", "http://127.0.0.1:1")
            // Nobody answers here.
            .env("KOUSHIN_UPDATES", "http://127.0.0.1:1/")
            .env("KOUSHIN_FILLER", "http://127.0.0.1:1")
            .env("KOUSHIN_THEMES", "http://127.0.0.1:1")
            .env("KOUSHIN_TORBOX", "http://127.0.0.1:1")
            .env("SUWAYOMI_URL", "http://127.0.0.1:1");
        c
    }

    /// Someone who is signed in to AniList. Their token is the name of the test.
    pub fn signed_in(test: &str) -> Koushin {
        let _ = fs::remove_dir_all(folder(test));
        fs::create_dir_all(folder(test)).unwrap();
        let settings = json!({"access_token": test, "username": "someone", "user_id": 7});
        fs::write(folder(test).join("auth.json"), settings.to_string()).unwrap();
        Koushin::start_again(test, "127.0.0.1:0")
    }

    /// Clicks an entry of the menu, without opening it.
    pub fn click(&self, action: usize) {
        click(action, |pid| pid == self.0.id());
    }

    pub fn quit(mut self) {
        self.click(QUIT);
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Some(status) = self.0.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("Koushin didn't close");
    }
}

/// Clicks an entry of the Koushin with the right process id.
pub fn click(action: usize, right_one: impl Fn(u32) -> bool) {
    tell(WM_COMMAND, action, right_one);
}

/// Sends something to the window of the tray icon.
pub fn tell(message: u32, what: usize, right_one: impl Fn(u32) -> bool) {
    let class = wide("KoushinTray");
    let mut window = std::ptr::null_mut();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        // SAFETY: only looks for windows by name and sends a message.
        unsafe {
            window = FindWindowExW(std::ptr::null_mut(), window, class.as_ptr(), std::ptr::null());
            if window.is_null() {
                // It's made a moment after Koushin starts.
                assert!(Instant::now() < end, "no tray window");
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if right_one(pid) {
                PostMessageW(window, message, what, 0);
                return;
            }
        }
    }
}

impl Drop for Koushin {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

/// Where the Koushin of a test keeps its files.
pub fn folder(test: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(test).join("Koushin")
}

/// A free one for every test.
pub fn sign_in_address(test: &str) -> String {
    let number = test.bytes().fold(0u16, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
    format!("127.0.0.1:{}", 20000 + number % 20000)
}

/// Addresses are written here instead of opening the browser.
fn browser(test: &str) -> PathBuf {
    folder(test).join("browser.txt")
}

/// Messages are written here instead of showing them.
pub fn messages(test: &str) -> PathBuf {
    folder(test).join("messages.txt")
}

/// And what would be on the clipboard here.
pub fn clipboard(test: &str) -> PathBuf {
    folder(test).join("clipboard.txt")
}

/// The address that was opened in the browser.
pub fn opened(test: &str) -> String {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        match fs::read_to_string(browser(test)) {
            Ok(text) if !text.is_empty() => {
                fs::remove_file(browser(test)).unwrap();
                return text;
            }
            _ => thread::sleep(Duration::from_millis(20)),
        }
    }
    panic!("the browser wasn't opened");
}

/// Asks a page of Koushin, and gives back the status and the answer.
pub fn ask(method: &str, address: &str, headers: &[(&str, &str)], body: &str) -> (u32, String) {
    let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut server = TcpStream::connect(host).unwrap();
    let headers: String = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
    let length = body.len();
    let text = format!("{method} /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {length}\r\n{headers}\r\n{body}");
    server.write_all(text.as_bytes()).unwrap();
    let mut answer = String::new();
    server.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_string())
}

pub fn mpv_name(test: &str) -> String {
    format!(r"\\.\pipe\koushin-test-{}-{test}-mpv", std::process::id())
}

fn discord_name(test: &str) -> String {
    format!(r"\\.\pipe\koushin-test-{}-{test}-discord-", std::process::id())
}

/// mpv, as far as Koushin talks to it.
pub struct Mpv {
    pipe: BufReader<File>,
    pub position: f64,
    /// How often it was asked about the tracks and chapters.
    asked: u32,
}

impl Mpv {
    pub fn open(test: &str, file: &str, position: f64) -> Mpv {
        let pipe = make_pipe(&mpv_name(test));
        wait_for_client(&pipe);
        let mut mpv = Mpv {
            pipe: BufReader::new(pipe),
            position,
            asked: 0,
        };
        for _ in 0..8 {
            assert_eq!(mpv.read()["command"][0], "observe_property");
        }
        for (name, value) in [
            ("media-title", json!(file)),
            ("duration", json!(1400.0)),
            ("working-directory", json!(folder(test))),
            ("path", json!(file)),
            ("filename", json!(file)),
        ] {
            mpv.change(name, value);
        }
        for (name, value) in [("pause", json!(false)), ("core-idle", json!(false)), ("speed", json!(1.0))] {
            mpv.change_and_answer(name, value);
        }
        mpv
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.pipe.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn send(&mut self, v: Value) {
        self.pipe.get_mut().write_all(format!("{v}\n").as_bytes()).unwrap();
    }

    pub fn change(&mut self, name: &str, value: Value) {
        self.send(json!({"event": "property-change", "id": 1, "name": name, "data": value}));
    }

    pub fn change_and_answer(&mut self, name: &str, value: Value) {
        self.change(name, value);
        self.answer();
    }

    pub fn seek(&mut self, to: f64) {
        self.position = to;
        self.send(json!({"event": "seek"}));
        self.send(json!({"event": "playback-restart"}));
        self.answer();
    }

    /// The next one in the folder, which is just as long.
    pub fn next_file(&mut self, file: &str) {
        self.send(json!({"event": "start-file"}));
        self.send(json!({"event": "file-loaded"}));
        let name = file.rsplit('/').next();
        self.change("media-title", json!(name));
        self.change("path", json!(file));
        self.change("filename", json!(name));
        self.position = 0.0;
        self.send(json!({"event": "playback-restart"}));
        self.answer();
    }

    /// Koushin asks for the position.
    fn answer(&mut self) {
        while self.answer_one() != "time-pos" {}
    }

    /// It asks for these once for every file, for statistics.
    pub fn answer_tracks(&mut self) {
        while self.asked < 2 {
            self.answer_one();
        }
        assert_eq!(self.asked, 2);
        self.asked = 0;
    }

    fn answer_one(&mut self) -> String {
        let q = self.read();
        assert_eq!(q["command"][0], "get_property");
        let what = q["command"][1].as_str().unwrap();
        self.asked += u32::from(what != "time-pos");
        let data = match what {
            "time-pos" => json!(self.position),
            "chapter-list" => json!([{"time": 0.0, "title": "Intro"}, {"time": 90.0, "title": "Part A"}]),
            "track-list" => json!([
                {"type": "audio", "lang": "jpn", "selected": true, "main-selection": 0},
                {"type": "sub", "lang": "eng", "selected": true, "main-selection": 0},
            ]),
            _ => panic!("{what}"),
        };
        self.send(json!({"request_id": q["request_id"], "error": "success", "data": data}));
        what.into()
    }
}

// it's 4am why am i writing a fake discord
/// Discord. It passes on every activity it gets.
pub struct Discord {
    pub activities: Receiver<Value>,
    /// The id of every app that connected.
    pub apps: Receiver<String>,
    pub close: mpsc::Sender<()>,
}

impl Discord {
    pub fn open(test: &str) -> Discord {
        let (send, activities) = mpsc::channel();
        let (send_app, apps) = mpsc::channel();
        let (close, closed) = mpsc::channel::<()>();
        let mut pipe = make_pipe(&format!("{}0", discord_name(test)));
        thread::spawn(move || {
            wait_for_client(&pipe);
            // Only reads when there's something, so it can close in between.
            while closed.try_recv() != Ok(()) {
                match has_data(&pipe) {
                    Some(true) => {}
                    Some(false) => {
                        thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    // Koushin hung up. It can come back.
                    None => {
                        // SAFETY: the pipe is open.
                        unsafe { DisconnectNamedPipe(pipe.as_raw_handle() as _) };
                        wait_for_client(&pipe);
                        continue;
                    }
                }
                let Some((kind, message)) = read_message(&mut pipe) else {
                    return;
                };
                let answer = if kind == 0 {
                    let _ = send_app.send(message["client_id"].as_str().unwrap().into());
                    json!({"cmd": "DISPATCH", "evt": "READY"})
                } else {
                    json!({"cmd": message["cmd"]})
                };
                if kind == 1 {
                    let _ = send.send(message["args"]["activity"].clone());
                }
                let text = answer.to_string();
                let _ = pipe.write_all(&[&1u32.to_le_bytes()[..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat());
            }
        });
        Discord { activities, apps, close }
    }

    pub fn next(&self) -> Value {
        self.activities.recv_timeout(Duration::from_secs(9)).expect("no activity")
    }

    /// The first activity with this state. What comes before is only allowed
    /// while a file is loading.
    pub fn until(&self, state: &str, playing: bool) -> Value {
        for _ in 0..10 {
            let a = self.next();
            println!("{}", a["state"]); // only shown when a test fails
            if a["state"] == state && a["timestamps"].is_object() == playing {
                return a;
            }
        }
        panic!("never showed {state:?}");
    }

    pub fn nothing_new(&self) {
        let a = self.activities.recv_timeout(Duration::from_millis(400));
        assert!(a.is_err(), "sent again: {a:?}");
    }
}

fn read_message(pipe: &mut File) -> Option<(u32, Value)> {
    let mut head = [0; 8];
    pipe.read_exact(&mut head).ok()?;
    let mut text = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
    pipe.read_exact(&mut text).ok()?;
    Some((
        u32::from_le_bytes(head[..4].try_into().unwrap()),
        serde_json::from_slice(&text).ok()?,
    ))
}
