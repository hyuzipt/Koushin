//! Finding the anime of a file, with a fake AniList.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::programs::*;

/// How often every title was asked for, and how often the seasons of an id.
static ASKED: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// The lists of all users: the token and id, then the status and progress.
static LISTS: Mutex<Option<Lists>> = Mutex::new(None);
type Lists = HashMap<(String, u32), (String, u32)>;

static ADDRESS: LazyLock<String> = LazyLock::new(|| {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", server.local_addr().unwrap());
    thread::spawn(move || {
        for client in server.incoming().flatten() {
            thread::spawn(move || answer(client));
        }
    });
    address
});

/// The fake AniList, which all tests share.
pub fn address() -> &'static str {
    &ADDRESS
}

fn asked(what: &str) -> u32 {
    ASKED.lock().unwrap().as_ref().and_then(|a| a.get(what).copied()).unwrap_or(0)
}

/// Counts it, and gives back how often it was.
fn count(what: &str) -> u32 {
    let mut asked = ASKED.lock().unwrap();
    let times = asked.get_or_insert_default().entry(what.into()).or_default();
    *times += 1;
    *times
}

fn put_on_list(token: &str, id: u32, status: &str, progress: u32) {
    let mut lists = LISTS.lock().unwrap();
    lists
        .get_or_insert_default()
        .insert((token.into(), id), (status.into(), progress));
}

fn on_list(token: &str, id: u32) -> Option<(String, u32)> {
    LISTS.lock().unwrap().as_ref()?.get(&(token.into(), id)).cloned()
}

/// Waits until the list says this.
pub fn until_on_list(token: &str, id: u32, status: &str, progress: u32) {
    let want = Some((status.to_string(), progress));
    let end = Instant::now() + Duration::from_secs(8);
    while on_list(token, id) != want {
        assert!(Instant::now() < end, "{id} is {:?}, not {want:?}", on_list(token, id));
        thread::sleep(Duration::from_millis(20));
    }
}

/// The real AniList refuses a question with a bracket too many or too few.
pub fn check(query: &str) {
    let mut open = Vec::new();
    for c in query.chars() {
        match c {
            '{' => open.push('}'),
            '(' => open.push(')'),
            '[' => open.push(']'),
            '}' | ')' | ']' => assert_eq!(open.pop(), Some(c), "{query}"),
            _ => {}
        }
    }
    assert!(open.is_empty(), "{query}");
}

fn answer(client: TcpStream) -> Option<()> {
    let mut client = BufReader::new(client);
    let (mut length, mut token) = (0, String::new());
    loop {
        let mut line = String::new();
        client.read_line(&mut line).ok()?;
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().ok()?;
        }
        if let Some(t) = line.strip_prefix("Authorization: Bearer ") {
            token = t.trim().into();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    client.read_exact(&mut body).ok()?;
    let body: Value = serde_json::from_slice(&body).ok()?;
    let (query, values) = (body["query"].as_str()?, &body["variables"]);
    check(query);
    let id = values["id"].as_u64().unwrap_or(0) as u32;
    let mut status = "200 OK";
    let mut extra = "";
    let data = if query.contains("Viewer") {
        if token == "wrong" {
            status = "400 Bad Request";
        }
        let id = if token.ends_with("viewer") { 8 } else { 7 };
        json!({"Viewer": {"id": id, "name": if token == "renamed" { "new name" } else { "someone" }}})
    } else if query.contains("type: MANGA") {
        let title = values["search"].as_str()?;
        count(&format!("manga {title}"));
        if title != "Good Manga" {
            status = "404 Not Found";
        }
        json!({"Media": {"id": 50, "title": {"english": null, "romaji": "Good Manga!"}, "chapters": 100,
            "coverImage": {"extraLarge": "https://example.com/m.jpg", "large": "https://example.com/sm.jpg"}}})
    } else if query.contains("SaveMediaListEntry") {
        if token == "busy-list" && count("busy-list") == 1 {
            (status, extra) = ("429 Too Many Requests", "Retry-After: 1\r\n");
        } else {
            put_on_list(&token, id, values["status"].as_str()?, values["progress"].as_u64()? as u32);
        }
        json!({"SaveMediaListEntry": {"id": 1}})
    } else if query.contains("mediaListEntry") {
        assert!(!token.is_empty());
        let entry = on_list(&token, id).map(|(status, _)| json!({"status": status}));
        json!({"Media": {"mediaListEntry": entry}})
    } else if query.contains("relations") {
        count(&format!("seasons {id}"));
        json!({"Media": with_relations(id, 2)})
    } else if query.contains("Media(id") {
        let found = shows().into_iter().find(|s| s["id"] == id);
        if found.is_none() {
            status = "404 Not Found";
        }
        json!({"Media": found})
    } else {
        assert!(token.is_empty(), "the token isn't needed to search");
        let title = values["search"].as_str()?;
        match (title, count(title)) {
            ("Busy Show", 1) => (status, extra) = ("429 Too Many Requests", "Retry-After: 1\r\n"),
            ("Broken Show", _) => status = "500 Internal Server Error",
            _ => {}
        }
        let has = |s: &Value| {
            s["title"]["romaji"]
                .as_str()
                .is_some_and(|t| t.to_lowercase().starts_with(&title.to_lowercase()))
        };
        json!({"Page": {"media": shows().into_iter().filter(has).collect::<Vec<_>>()}})
    };
    let text = json!({"data": data}).to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        text.len()
    );
    client.get_mut().write_all((head + &text).as_bytes()).ok()
}

fn shows() -> Vec<Value> {
    let show = |id: u32, name: &str, format: &str, episodes: Value, year: u32| {
        json!({"id": id, "title": {"romaji": name, "english": name, "native": null}, "format": format, "episodes": episodes,
            "coverImage": {"large": format!("https://example.com/{id}.jpg"), "medium": format!("https://example.com/s{id}.jpg")},
            "startDate": {"year": year, "month": 4, "day": 1}, "status": "FINISHED", "nextAiringEpisode": null, "description": "A story."})
    };
    let mut all = vec![
        show(1, "Boring Girlfriend", "TV", 13.into(), 2015),
        show(2, "Boring Girlfriend ♭", "TV", 12.into(), 2017),
        show(3, "Boring Girlfriend Movie", "MOVIE", 1.into(), 2019),
        show(4, "Some Movie", "MOVIE", 1.into(), 2020),
        show(5, "Endless Show", "TV", Value::Null, 1999),
        show(6, "Busy Show", "TV", 24.into(), 2021),
        show(7, "Long Show", "TV", 24.into(), 2020),
        show(8, "Long Show 0", "MOVIE", 1.into(), 2021),
        show(9, "Long Show 2nd Season", "TV", 23.into(), 2023),
        show(10, "Zero Show", "TV", 13.into(), 2010),
        show(11, "New Show", "TV", 12.into(), 2024),
        show(12, "New Show Season 2", "TV", 24.into(), 2026),
    ];
    for i in [0, 1] {
        all[i]["description"] = json!("A story.<br>\n<i>Note: Includes episode 0.</i>");
    }
    all[11]["status"] = json!("RELEASING");
    all[11]["nextAiringEpisode"] = json!({"episode": 4});
    all
}

/// An anime, and the ones that come before and after it.
fn with_relations(id: u32, depth: u32) -> Value {
    let mut show = shows().into_iter().find(|s| s["id"] == id).unwrap();
    show["type"] = "ANIME".into();
    if depth > 0 {
        let mut edges = Vec::new();
        for (before, after) in [(7, 8), (8, 9), (11, 12)] {
            if id == before {
                edges.push(json!({"relationType": "SEQUEL", "node": with_relations(after, depth - 1)}));
            } else if id == after {
                edges.push(json!({"relationType": "PREQUEL", "node": with_relations(before, depth - 1)}));
            }
        }
        edges.push(
            json!({"relationType": "ADAPTATION", "node": {"id": 99, "type": "MANGA", "format": "MANGA",
            "title": {"romaji": "A book"}, "relations": {"edges": []}}}),
        );
        show["relations"] = json!({"edges": edges});
    }
    show
}

/// Plays a file and gives back the activity with this state.
fn play(test: &str, file: &str, state: &str) -> Value {
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let mpv = Mpv::open(test, file, 100.0);
    let a = discord.until(state, true);
    koushin.quit();
    drop(mpv);
    a
}

#[test]
fn seasons() {
    let discord = Discord::open("seasons");
    let koushin = Koushin::start("seasons");
    let mut mpv = Mpv::open("seasons", "BORING.GIRLFRIEND.S02E10.1080p.BluRay.mkv", 100.0);
    let a = discord.until("Episode 11/12", true);
    assert_eq!(
        (&a["name"], &a["details"]),
        (&json!("Boring Girlfriend ♭"), &json!("Boring Girlfriend ♭"))
    );
    assert_eq!(a["assets"]["large_image"], "https://example.com/2.jpg");
    assert_eq!(a["assets"]["large_url"], "https://anilist.co/anime/2");
    assert_eq!(asked("BORING GIRLFRIEND"), 1);

    // The next episode of the same season doesn't ask again.
    mpv.next_file("BORING.GIRLFRIEND.S02E11.1080p.BluRay.mkv");
    discord.until("Episode 12/12", true);
    assert_eq!(asked("BORING GIRLFRIEND"), 1);

    mpv.next_file("BORING.GIRLFRIEND.S01E01.1080p.BluRay.mkv");
    discord.until("Episode 2/13", true);
    assert_eq!(asked("BORING GIRLFRIEND"), 2);
    koushin.quit();
}

#[test]
fn a_movie_is_episode_1() {
    let a = play("movie", "[Kumo] Some Movie (BD 1080p).mkv", "Episode 1/1");
    assert_eq!(a["name"], "Some Movie");
}

#[test]
fn no_end_in_sight() {
    play("endless", "[Kumo] Endless Show - 1122.mkv", "Episode 1122/??");
}

#[test]
fn too_many_requests() {
    let a = play("busy", "[Kumo] Busy Show - 03.mkv", "Episode 3/24");
    assert_eq!(a["assets"]["large_url"], "https://anilist.co/anime/6");
    assert_eq!(asked("Busy Show"), 2);
}

#[test]
fn anilist_is_down() {
    let a = play("down", "[Kumo] Broken Show - 03.mkv", "Episode 3/??");
    assert_eq!(
        (&a["name"], &a["assets"]["large_image"]),
        (&json!("Broken Show"), &json!("koushin"))
    );
    assert!(a["assets"]["large_url"].is_null());
}

/// Files next to the one that's playing.
fn put_files(test: &str, names: &[String]) {
    for name in names {
        fs::write(folder(test).join(name), "").unwrap();
    }
}

fn settings(test: &str) -> Value {
    // Not there right at the start
    let text = fs::read(folder(test).join("auth.json")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn until_signed_in(test: &str, yes: bool) -> Value {
    for _ in 0..200 {
        let s = settings(test);
        if s["access_token"].as_str().is_some_and(|t| t.is_empty() != yes) {
            return s;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("signed in is still {}", !yes);
}

#[test]
fn signing_in_and_out() {
    let test = "sign-in";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let _mpv = Mpv::open(test, "[Kumo] Some Show - 05.mkv", 100.0);
    let a = discord.until("Episode 5/??", true);
    assert!(a["assets"]["small_image"].is_null());

    // Cancelling stops the page, and it can be tried again right away.
    koushin.click(SIGN_IN);
    assert!(opened(test).starts_with("https://anilist.co/api/v2/oauth/authorize?client_id=31833&"));
    koushin.click(SIGN_IN);
    koushin.click(SIGN_IN);
    opened(test);

    let page = format!("http://{}", sign_in_address(test));
    let (status, html) = ask("GET", &format!("{page}/callback"), &[], "");
    assert!(status == 200 && html.contains("Completing login"));
    // Another website can't sign someone in.
    let submit = format!("{page}/submit");
    let body = json!({"token": "my-token"}).to_string();
    assert_eq!(ask("POST", &submit, &[("Origin", "https://example.com")], &body).0, 403);
    assert_eq!(ask("POST", &submit, &[("Origin", &page)], &body).0, 200);
    let a = discord.until("Episode 5/??", true);
    assert_eq!(
        (&a["assets"]["small_image"], &a["assets"]["small_text"]),
        (&json!("anilist"), &json!("someone on AniList"))
    );
    let s = until_signed_in(test, true);
    assert_eq!(
        (&s["access_token"], &s["username"], &s["user_id"]),
        (&json!("my-token"), &json!("someone"), &json!(7))
    );

    koushin.click(TOGGLE_PROFILE);
    assert!(discord.until("Episode 5/??", true)["assets"]["small_image"].is_null());
    koushin.click(TOGGLE_PROFILE);
    assert!(discord.until("Episode 5/??", true)["assets"]["small_image"].is_string());

    koushin.click(SIGN_IN);
    assert!(discord.until("Episode 5/??", true)["assets"]["small_image"].is_null());
    let s = until_signed_in(test, false);
    assert_eq!(
        (&s["username"], &s["user_id"], &s["show_ani_profile"]),
        (&json!(""), &json!(0), &json!(false))
    );
    let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap();
    assert!(!log.contains("my-token"), "{log}");
    koushin.quit();
}

#[test]
fn a_wrong_token() {
    let test = "wrong-token";
    let koushin = Koushin::start(test);
    until_signed_in(test, false);
    koushin.click(SIGN_IN);
    opened(test);
    let submit = format!("http://{}/submit", sign_in_address(test));
    assert_eq!(ask("POST", &submit, &[], &json!({"token": "wrong"}).to_string()).0, 200);
    thread::sleep(Duration::from_millis(500));
    until_signed_in(test, false);
    koushin.click(SIGN_IN);
    opened(test);
    assert_eq!(
        ask("POST", &submit, &[], &json!({"error": "access_denied"}).to_string()).0,
        400
    );
    koushin.quit();
    assert!(fs::read_to_string(folder(test).join("koushin.log"))
        .unwrap()
        .contains("access_denied"));
}

#[test]
fn a_new_name() {
    let koushin = Koushin::signed_in("renamed");
    for _ in 0..200 {
        if settings("renamed")["username"] == "new name" {
            return koushin.quit();
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("still the old name");
}

#[test]
fn saving_progress() {
    let test = "progress";
    let discord = Discord::open(test);
    let koushin = Koushin::signed_in(test);
    // 80% of 1400 seconds is 1120, which is 1.5 seconds away.
    let mut mpv = Mpv::open(test, "[Kumo] Long Show - 05.mkv", 1118.5);
    discord.until("Episode 5/24", true);
    mpv.change_and_answer("pause", true.into());
    thread::sleep(Duration::from_millis(1800));
    assert_eq!(on_list(test, 7), None, "not while it's paused");
    mpv.change_and_answer("pause", false.into());
    until_on_list(test, 7, "CURRENT", 5);

    // Only once
    put_on_list(test, 7, "PAUSED", 1);
    mpv.seek(100.0);
    mpv.seek(1300.0);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(on_list(test, 7), Some(("PAUSED".into(), 1)));

    // The last one completes it, and jumping there is enough.
    mpv.next_file("[Kumo] Long Show - 24.mkv");
    discord.until("Episode 24/24", true);
    assert_eq!(on_list(test, 7), Some(("PAUSED".into(), 1)));
    mpv.seek(1200.0);
    until_on_list(test, 7, "COMPLETED", 24);

    // From now on it's watched again.
    mpv.next_file("[Kumo] Long Show - 01.mkv");
    discord.until("Rewatching - Episode 1/24", true);
    mpv.change_and_answer("pause", true.into());
    discord.until("Paused - Rewatching - Episode 1/24", false);
    mpv.change_and_answer("pause", false.into());
    mpv.seek(1200.0);
    until_on_list(test, 7, "REPEATING", 1);

    koushin.click(TOGGLE_TRACKING);
    mpv.next_file("[Kumo] Long Show - 02.mkv");
    discord.until("Rewatching - Episode 2/24", true);
    mpv.seek(1200.0);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(on_list(test, 7), Some(("REPEATING".into(), 1)), "it's turned off");
    koushin.quit();
}

#[test]
fn saving_while_anilist_is_busy() {
    let test = "busy-list";
    let koushin = Koushin::signed_in(test);
    let _mpv = Mpv::open(test, "[Kumo] Zero Show - 05.mkv", 1300.0);
    until_on_list(test, 10, "CURRENT", 5);
    koushin.quit();
}

#[test]
fn picking_the_right_one() {
    let test = "pick";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let mut mpv = Mpv::open(test, "[Kumo] Long Show - 05.mkv", 100.0);
    discord.until("Episode 5/24", true);
    koushin.click(PICK_ANIME);
    let address = opened(test);
    let (page, secret) = address.split_once("#t=").unwrap();
    assert!(ask("GET", page, &[], "").1.contains("Select the correct anime"));

    let get = |path: &str| ask("GET", &format!("{page}{path}"), &[("X-Koushin-Token", secret)], "");
    let json = |text: String| serde_json::from_str::<Value>(&text).unwrap();
    assert_eq!(
        ask("GET", &format!("{page}api/context"), &[], "").0,
        403,
        "without the secret"
    );
    let c = json(get("api/context").1);
    assert_eq!(
        (&c["query"], &c["file"]),
        (&json!("Long Show"), &json!("[Kumo] Long Show - 05.mkv"))
    );
    assert_eq!(
        c["current"],
        json!({"id": 7, "title": "Long Show", "cover": "https://example.com/7.jpg"})
    );

    let before = asked("Zero Sho");
    let r = json(get("api/search?q=Zero%20Sho").1)["results"].clone();
    get("api/search?q=zero+sho");
    assert_eq!(asked("Zero Sho") - before, 1, "it's remembered");
    let want = json!([{"id": 10, "title": "Zero Show", "altTitle": "", "year": 2010, "format": "TV", "episodes": 13,
        "cover": "https://example.com/s10.jpg"}]);
    assert_eq!(r, want);
    assert_eq!(get("api/search?q=a").0, 400);

    let select = |id: u32| {
        let headers = [("X-Koushin-Token", secret)];
        ask("POST", &format!("{page}api/select"), &headers, &json!({"id": id}).to_string()).0
    };
    assert_eq!((select(0), select(10)), (400, 200));
    let a = discord.until("Episode 5/13", true);
    assert_eq!(a["name"], "Zero Show");
    let saved: Value = serde_json::from_slice(&fs::read(folder(test).join("overrides.json")).unwrap()).unwrap();
    assert_eq!(saved, json!({"by_key": {"long show": 10}}));

    // The whole series, also when a number is too high for it, but not season 2.
    mpv.next_file("[Kumo] Long Show - 25.mkv");
    assert_eq!(discord.until("Episode 25/13", true)["name"], "Zero Show");
    mpv.next_file("[Kumo] Long Show S2 - 03.mkv");
    assert_eq!(discord.until("Episode 3/23", true)["name"], "Long Show 2nd Season");
    koushin.quit();
}

#[test]
fn picks_that_are_gone() {
    let test = "gone";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let picks = json!({"by_key": {"long show#s1": 555, "boring girlfriend#y2015#s1": 10}});
    fs::write(folder(test).join("overrides.json"), picks.to_string()).unwrap();
    let mut mpv = Mpv::open(test, "[Kumo] Long Show S1 - 05.mkv", 100.0);
    discord.until("Episode 5/24", true);
    mpv.next_file("Boring.Girlfriend.S01E05.mkv");
    assert_eq!(discord.until("Episode 5/13", true)["name"], "Zero Show");
    koushin.quit();
}

#[test]
fn counting_on() {
    let test = "count-on";
    let discord = Discord::open(test);
    let koushin = Koushin::signed_in(test);
    let mut mpv = Mpv::open(test, "[Kumo] Long Show - 25 (1080p).mkv", 1300.0);
    let a = discord.until("Episode 1/23", true);
    assert_eq!(a["name"], "Long Show 2nd Season");
    until_on_list(test, 9, "CURRENT", 1);
    assert_eq!(on_list(test, 7), None);
    let requests = || (7..=9).map(|id| asked(&format!("seasons {id}"))).sum::<u32>();
    let before = requests();
    mpv.next_file("[Kumo] Long Show - 26 (1080p).mkv");
    discord.until("Episode 2/23", true);
    assert_eq!(requests(), before, "the seasons are remembered");
    mpv.next_file("[Kumo] Long Show S2 - 47 (1080p).mkv");
    discord.until("Episode 23/23", true);
    // Doesn't exist
    mpv.next_file("[Kumo] Long Show - 60 (1080p).mkv");
    discord.until("Episode 60/24", true);
    // Season 2 has 24 episodes, but only 3 are out.
    mpv.next_file("[Kumo] New Show S2 - 14 (1080p).mkv");
    assert_eq!(discord.until("Episode 2/24", true)["name"], "New Show Season 2");
    mpv.next_file("[Kumo] New Show S2 - 03 (1080p).mkv");
    discord.until("Episode 3/24", true);
    koushin.quit();
}

#[test]
fn episode_0_and_specials() {
    let test = "saekano";
    let discord = Discord::open(test);
    let koushin = Koushin::signed_in(test);
    let name = |season: &str, n: u32| format!("Boring.Girlfriend.{season}E{n:02}.1080p.BluRay.mkv");
    put_files(
        test,
        &(1..=11).map(|n| name("S02", n)).chain([name("S00", 2)]).collect::<Vec<_>>(),
    );
    let mut mpv = Mpv::open(test, &name("S00", 2), 1300.0);
    assert_eq!(discord.until("Episode 1/12", true)["name"], "Boring Girlfriend ♭");
    until_on_list(test, 2, "CURRENT", 1);
    mpv.next_file(&name("S02", 11));
    discord.until("Episode 12/12", true);
    mpv.seek(1300.0);
    until_on_list(test, 2, "COMPLETED", 12);

    // Streams have no folder, so it can't be known which one it is. It's not saved.
    mpv.next_file(&format!("https://example.com/x?filename={}", name("S00", 1)));
    let a = discord.until("Episode 1/13", true);
    assert_eq!(a["name"], "Boring Girlfriend");
    mpv.seek(1300.0);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(on_list(test, 1), None);
    koushin.quit();
}

#[test]
fn a_release_with_episode_0() {
    let test = "zero";
    let discord = Discord::open(test);
    let koushin = Koushin::start(test);
    let name = |n: u32| format!("[Kumo] Zero Show - {n:02} (1080p) [1A2B3C{n:02}].mkv");
    let mut mpv = Mpv::open(test, &name(3), 100.0);
    discord.until("Episode 3/13", true);
    mpv.next_file(&name(0));
    discord.until("Episode 1/13", true);
    // It's remembered, so the rest moves up too.
    mpv.next_file(&name(3));
    discord.until("Episode 4/13", true);
    let saved = fs::read_to_string(folder(test).join("zero_based_releases.json")).unwrap();
    assert!(saved.contains("\"[kumo] zero show - __ (1080p)\""), "{saved}");
    koushin.quit();
}
