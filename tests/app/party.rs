//! Watch parties, with a fake relay (see relay.rs).

use std::fs;
use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::anilist::until_on_list;
use crate::programs::*;
use crate::relay::Relay;

const EXE: &str = env!("CARGO_BIN_EXE_Koushin");

/// Someone who is signed in to AniList. A viewer is someone else.
pub fn start(test: &str, relay: &Relay, address: &str) -> Koushin {
    let _ = fs::remove_dir_all(folder(test));
    fs::create_dir_all(folder(test)).unwrap();
    let id = if test.ends_with("viewer") { 8 } else { 7 };
    let settings = json!({"access_token": test, "username": "someone", "user_id": id});
    fs::write(folder(test).join("auth.json"), settings.to_string()).unwrap();
    Koushin(command(test, relay, address).spawn().unwrap())
}

pub fn command(test: &str, relay: &Relay, address: &str) -> Command {
    let mut command = Koushin::command(test, address, EXE);
    command.env("KOUSHIN_RELAY_URL", &relay.address);
    command
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(9);
    while Instant::now() < end {
        if let Some(found) = look() {
            return found;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never came");
}

fn message(test: &str) -> String {
    let text = until("the message", || {
        fs::read_to_string(messages(test)).ok().filter(|t| t.ends_with('\n'))
    });
    fs::remove_file(messages(test)).unwrap();
    text
}

fn until_in_log(test: &str, text: &str) {
    until(text, || {
        let log = fs::read_to_string(folder(test).join("koushin.log")).ok()?;
        log.contains(text).then_some(())
    });
}

/// Makes a room and gives back its code.
pub fn host(koushin: &Koushin, test: &str, relay: &Relay) -> String {
    koushin.click(HOST_PARTY);
    let text = message(test);
    let link = fs::read_to_string(clipboard(test)).expect(&text);
    let code = link.strip_prefix(&format!("{}/join/", relay.address)).unwrap().to_string();
    assert_eq!(
        text,
        format!(
            "[Koushin: Watch party] Your watch party is live!\n\nInvite link (copied to your clipboard):\n{link}\n\n\
             Room code: {code}\n\nFriends can open the link, or choose Watch party → Join a watch party… in Koushin's \
             tray menu.\n"
        )
    );
    code
}

/// The page to join a party.
struct Page {
    address: String,
    token: String,
}

impl Page {
    fn opened(test: &str) -> Page {
        let address = opened(test);
        let (address, token) = address.split_once("#t=").unwrap();
        Page {
            address: address.into(),
            token: token.into(),
        }
    }

    fn ask(&self, method: &str, path: &str, body: &str) -> Value {
        let token = [("X-Koushin-Token", &*self.token)];
        let (status, answer) = ask(method, &format!("{}{path}", self.address), &token, body);
        assert_eq!(status, 200);
        serde_json::from_str(&answer).unwrap()
    }

    fn join(&self, code: &str) -> Value {
        let body = json!({"code": code, "syncAniList": true, "shareAniList": true});
        self.ask("POST", "api/join", &body.to_string())
    }
}

pub fn join(koushin: &Koushin, test: &str, code: &str) {
    koushin.click(JOIN_PARTY);
    assert_eq!(Page::opened(test).join(code), json!({"ok": true}));
}

#[test]
fn watching_together() {
    let (one, two) = ("party-host", "party-viewer");
    let relay = Relay::open();
    let (discord_one, discord_two) = (Discord::open(one), Discord::open(two));
    let first = start(one, &relay, "127.0.0.1:0");
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let second = start(two, &relay, &free);
    let mut mpv = Mpv::open(one, "Long Show - 05.mkv", 100.0);
    let shown = discord_one.until("Episode 5/24", true);
    let code = host(&first, one, &relay);

    // The link goes to the Koushin that's already open.
    let link = format!("koushin://join/{code}/");
    let mut third = command(two, &relay, &free).arg(link).spawn().unwrap();
    let page = Page::opened(two);
    assert!(third.wait().unwrap().success());
    assert_eq!(
        page.ask("GET", "api/context", ""),
        json!({"code": code, "signedIn": true, "username": "someone", "syncAniList": true, "shareAniList": true,
            "hosting": false, "configured": true})
    );
    assert_eq!(ask("GET", &format!("{}api/context", page.address), &[], "").0, 403);
    assert_eq!(page.join(&code), json!({"ok": true}));

    // The same as the host, down to the time.
    let same = discord_two.until("Episode 5/24", true);
    assert_eq!((&same["details"], &same["assets"]), (&shown["details"], &shown["assets"]));
    let start = |a: &Value| a["timestamps"]["start"].as_i64().unwrap();
    assert!((start(&same) - start(&shown)).abs() <= 2);
    mpv.change_and_answer("pause", true.into());
    discord_two.until("Paused - Episode 5/24", false);
    mpv.position = 200.0;
    mpv.change_and_answer("pause", false.into());
    let later = discord_two.until("Episode 5/24", true);
    assert!((start(&shown) - start(&later) - 100).abs() <= 3);

    // Both have seen enough of it.
    mpv.seek(1200.0);
    until_on_list(one, 7, "CURRENT", 5);
    until_on_list(two, 7, "CURRENT", 5);
    mpv.next_file("Long Show - 06.mkv");
    discord_two.until("Episode 6/24", true);
    // Not the last ones, when the viewer doesn't want it anymore.
    second.click(TOGGLE_SAVING);
    until("the choice", || {
        let text = fs::read_to_string(folder(two).join("auth.json")).ok()?;
        text.contains("\"party_sync_anilist\": false").then_some(())
    });
    mpv.seek(1200.0);
    until_on_list(one, 7, "CURRENT", 6);

    drop(mpv);
    while !discord_two.next().is_null() {}
    until_on_list(two, 7, "CURRENT", 5);
    first.click(LEAVE_PARTY);
    assert_eq!(message(two), "[Koushin: Watch party] The host ended the watch party.\n");
    if !relay.is_real() {
        assert_eq!(relay.said("me").len(), 2);
        assert_eq!(relay.said("me")[0], json!({"id": 7, "name": "someone"}));
        assert_eq!(relay.said("sync").len(), 2);
        assert_eq!(relay.said("sync")[0], json!({"aniId": 7, "episode": 5, "totalEps": 24}));
        let sent = relay.said("state").len();
        assert!(sent <= 16, "{sent} updates are too many");
    }
    first.quit();
    second.quit();
}

/// What the user plays themselves only counts without a party.
#[test]
fn own_mpv() {
    let (one, two) = ("party-own-host", "party-own-viewer");
    let relay = Relay::open();
    let discord = Discord::open(two);
    let (first, second) = (start(one, &relay, "127.0.0.1:0"), start(two, &relay, "127.0.0.1:0"));
    let mut own = Mpv::open(two, "Zero Show - 03.mkv", 100.0);
    discord.until("Episode 3/13", true);
    let code = host(&first, one, &relay);
    join(&second, two, &code);
    while !discord.next().is_null() {}
    let host_mpv = Mpv::open(one, "Long Show - 05.mkv", 100.0);
    discord.until("Episode 5/24", true);
    own.next_file("Zero Show - 04.mkv");
    own.seek(1300.0);
    discord.nothing_new();
    // The host is gone, but the room is still there.
    drop(first);
    drop(host_mpv);
    while !discord.next().is_null() {}
    discord.nothing_new();
    second.click(LEAVE_PARTY);
    discord.until("Episode 4/13", true);
    until_on_list(two, 10, "CURRENT", 4);
    assert!(!messages(two).exists());
    second.quit();
}

#[test]
fn comes_back_by_itself() {
    let (one, two) = ("party-cut-host", "party-cut-viewer");
    let relay = Relay::open();
    if relay.is_real() {
        return; // it doesn't cut connections when a test wants it
    }
    let discord = Discord::open(two);
    let (first, second) = (start(one, &relay, "127.0.0.1:0"), start(two, &relay, "127.0.0.1:0"));
    let mut mpv = Mpv::open(one, "Long Show - 05.mkv", 100.0);
    let code = host(&first, one, &relay);
    join(&second, two, &code);
    discord.until("Episode 5/24", true);
    relay.cut();
    until_in_log(one, "party: connection lost, retrying");
    until_in_log(two, "party: connection lost, retrying");
    mpv.change_and_answer("pause", true.into());
    discord.until("Paused - Episode 5/24", false);
    // Everyone says who they are again.
    until("both", || (relay.said("me").len() == 4).then_some(()));

    // Closing Koushin ends the party too.
    first.quit();
    assert_eq!(message(two), "[Koushin: Watch party] The host ended the watch party.\n");
    second.quit();
}

#[test]
fn wrong_codes() {
    let (one, two) = ("party-wrong", "party-wrong-viewer");
    let relay = Relay::open();
    let first = start(one, &relay, "127.0.0.1:0");
    first.click(JOIN_PARTY);
    let page = Page::opened(one);
    let error = |code: &str| page.join(code)["error"].clone();
    assert_eq!(
        error("hello"),
        "That doesn't look like a room code. Codes look like ABCD-2345."
    );
    assert_eq!(error("AAAA-2345"), "This watch party doesn't exist or has ended.");
    let code = host(&first, one, &relay);
    assert_eq!(page.ask("GET", "api/context", "")["hosting"], true);
    assert_eq!(
        error(&code),
        "You're hosting a watch party right now. End it from the tray menu first."
    );
    // Hosting again does nothing, and the link can be copied again.
    first.click(HOST_PARTY);
    fs::remove_file(clipboard(one)).unwrap();
    first.click(COPY_INVITE);
    until("the link", || {
        let link = fs::read_to_string(clipboard(one)).ok()?;
        link.ends_with(&code).then_some(())
    });
    assert!(!messages(one).exists());

    // Without an account nothing is shared or saved, and the choices stay.
    let _ = fs::remove_dir_all(folder(two));
    let second = Koushin(
        command(two, &relay, "127.0.0.1:0")
            .arg(format!("koushin://join/{code}"))
            .spawn()
            .unwrap(),
    );
    let page = Page::opened(two);
    let context = page.ask("GET", "api/context", "");
    assert_eq!((&context["code"], &context["shareAniList"]), (&json!(code), &json!(false)));
    let body = json!({"code": code, "syncAniList": false, "shareAniList": false});
    assert_eq!(page.ask("POST", "api/join", &body.to_string()), json!({"ok": true}));
    second.click(TOGGLE_SAVING);
    assert_eq!(
        message(two),
        "[Koushin: Watch party] Sign in to AniList first (tray menu → Sign in to AniList…).\n"
    );
    let text = fs::read_to_string(folder(two).join("auth.json")).unwrap();
    assert!(text.contains("\"party_sync_anilist\": true") && text.contains("\"party_share_anilist\": true"));
    second.quit();
    first.quit();
}

#[test]
fn no_relay() {
    let test = "party-no-relay";
    let koushin = Koushin::start(test);
    koushin.click(HOST_PARTY);
    let text = message(test);
    assert!(
        text.starts_with("[Koushin: Watch party] Couldn't start a watch party:\n\ncouldn't reach the watch party server: "),
        "{text}"
    );
    koushin.quit();
}
