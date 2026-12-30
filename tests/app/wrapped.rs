//! Koushin Wrapped: made once, opened, and deleted when its days are over.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::programs::*;
use crate::site::Site;
use crate::statistics::cipher::Cipher;
use crate::statistics::KEY;

const NOW: &str = "2026-01-01 2026-12-20 2199-01-01";
const OVER: &str = "2020-01-01 2020-01-01 2020-01-02";

fn made_up(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/wrapped");
    serde_json::from_slice(&fs::read(folder.join(name)).unwrap()).unwrap()
}

/// AniList and AnimeThemes for one user, and all pictures. The song only
/// works when it's `ready`.
fn site(ready: Arc<AtomicBool>) -> Site {
    let year = made_up("anilist-2026.json")["anilist"].take();
    let titles = made_up("events.json")["year"]["shows"].take();
    Site::open(move |what, body| match what {
        "POST /anilist" => (200, anilist(&year, &titles, &serde_json::from_str(body).unwrap())),
        "POST /themes" => {
            let id = serde_json::from_str::<Value>(body).unwrap()["variables"]["id"].clone();
            // The address of the site isn't known yet when it's made.
            let song = format!("{}/song.ogg", std::env::var("WRAPPED_SITE").unwrap());
            let theme = json!({"id": 1000, "type": "OP", "sequence": null, "slug": "OP1", "group": null,
                "song": {"title": {"romaji": "Quiet Letters", "native": null}, "performances": []},
                "animethemeentries": [{"version": 1, "episodes": "1-12",
                    "videos": {"nodes": [{"tags": "", "priority": 1, "audio": {"link": song}}]}}]});
            let found = json!([{"siteUrl": "https://animethemes.moe/anime/x",
                "resources": {"nodes": [{"externalId": id}]}, "animethemes": [theme]}]);
            (200, json!({"data": {"findAnimeByExternalSite": found}}).to_string())
        }
        "GET /song.ogg" if ready.load(Ordering::Relaxed) => (200, "OggS la la la".into()),
        "GET /song.ogg" => (500, String::new()),
        "GET /gone.gif" => (404, String::new()),
        _ => (200, "GIF89a...".into()),
    })
}

fn anilist(year: &Value, titles: &Value, question: &Value) -> String {
    let (query, values) = (question["query"].as_str().unwrap(), &question["variables"]);
    crate::anilist::check(query);
    let site = std::env::var("WRAPPED_SITE").unwrap();
    let some = |all: &Value| {
        let all: Vec<_> = values["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| all[id.to_string()].clone())
            .collect();
        json!({"Page": {"media": all}})
    };
    let data = if query.contains("Viewer") {
        let mut viewer = year["viewer"].clone();
        viewer["avatar"] = json!({"large": format!("{site}/me.gif")});
        json!({ "Viewer": viewer })
    } else if query.contains("MediaListCollection") {
        let list = &year[values["t"].as_str().unwrap().to_lowercase()];
        json!({"MediaListCollection": {"lists": [{"entries": list}, null, {"entries": list}]}})
    } else if query.contains("activities") {
        // 50 on every page, like the real one.
        let page = values["p"].as_u64().unwrap() as usize;
        let mut pages = year["activities"].as_array().unwrap().chunks(50).skip(page - 1);
        let activities = pages.next().unwrap_or_default();
        json!({"Page": {"pageInfo": {"hasNextPage": pages.next().is_some()}, "activities": activities}})
    } else if query.contains("characters") {
        some(&year["credits"])
    } else if query.contains("tags") {
        some(&year["details"])
    } else if query.contains("airingSchedules") {
        json!({"Page": {"pageInfo": {"hasNextPage": false}, "airingSchedules": []}})
    } else {
        let titles = titles
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| values["ids"].as_array().unwrap().contains(&s["id"]));
        let cover = |s: &Value| if s["id"] == 100 { "gone" } else { "cover" };
        let media: Vec<_> = titles
            .map(|s| json!({"id": s["id"], "title": {"english": s["title"]}, "format": "TV", "coverImage": {"large": format!("{site}/{}.gif", cover(s))}}))
            .collect();
        json!({"Page": {"media": media}})
    };
    json!({ "data": data })
        .to_string()
        .replace("https://s4.anilist.co/", &format!("{site}/"))
}

fn start(test: &str, site: &str, dates: &str) -> Koushin {
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    command
        .env("KOUSHIN_STATS_KEY", KEY)
        .env("KOUSHIN_WRAPPED", dates)
        .env("KOUSHIN_WRAPPED_WAIT", "0")
        .env("KOUSHIN_ANILIST", format!("{site}/anilist"))
        .env("KOUSHIN_THEMES", format!("{site}/themes"))
        .env("KOUSHIN_FILES", format!("{site}/"));
    Koushin(command.spawn().unwrap())
}

/// Waits until the log has this in it this many times.
fn until_logged(test: &str, text: &str, times: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let log = fs::read_to_string(folder(test).join("koushin.log")).unwrap_or_default();
        if log.matches(text).count() == times {
            return;
        }
        assert!(Instant::now() < end, "no {text:?} in the log:\n{log}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn is_there(test: &str, name: &str) -> bool {
    folder(test).join(".state").join(name).exists()
}

#[test]
fn a_whole_year() {
    let test = "wrapped";
    let _ = fs::remove_dir_all(folder(test));
    let state = folder(test).join(".state");
    fs::create_dir_all(&state).unwrap();
    let settings = json!({"access_token": test, "username": "someone", "user_id": 7});
    fs::write(folder(test).join("auth.json"), settings.to_string()).unwrap();

    // The statistics of a year, in one file.
    let key: Vec<u8> = (1..=32).collect();
    let cipher = Cipher::new(&key.try_into().unwrap());
    let mut journal = b"KSTA\x01\x01\x01\0".to_vec();
    let events = made_up("events.json")["events"].take();
    for (n, event) in (0u64..).zip(events.as_array().unwrap()) {
        let mut nonce = [0; 12];
        nonce[..8].copy_from_slice(&n.to_le_bytes());
        let sealed = cipher.seal(&nonce, b"KSTA\x01\x01\x01\0", event.to_string().as_bytes());
        journal.extend(((12 + sealed.len()) as u32).to_le_bytes());
        journal.extend(nonce);
        journal.extend(sealed);
    }
    fs::write(state.join("2026-01.dat"), journal).unwrap();
    fs::write(state.join("wrapped-2025.dat"), "an old one").unwrap();

    // Everything works, except for the song.
    let ready = Arc::new(AtomicBool::new(false));
    let site = site(ready.clone());
    std::env::set_var("WRAPPED_SITE", &site.address);
    let koushin = start(test, &site.address, NOW);
    until_logged(test, "trying again in 10 min", 1);
    assert!(!is_there(test, "wrapped-2025.dat"));
    assert!(!is_there(test, "wrapped-2026.dat"));
    koushin.quit();

    // Without the song, nothing else is asked for. Koushin also looks up the
    // name of the user at every start.
    let asked = site.asked().len();
    let koushin = start(test, &site.address, NOW);
    until_logged(test, "trying again in 10 min", 2);
    assert_eq!(site.asked().len(), asked + 2);
    koushin.quit();

    ready.store(true, Ordering::Relaxed);
    let koushin = start(test, &site.address, NOW);
    until_logged(test, "wrapped: 2026 is ready (", 1);
    let asked = site.asked().len();
    // The user is only known for what needs it.
    let logins = site.with_login.lock().unwrap().clone();
    assert!(logins.iter().any(|q| q.contains("MediaListCollection")));
    assert!(!logins
        .iter()
        .any(|q| q.contains("statusDistribution") || q.contains("airingSchedules")));

    thread::sleep(Duration::from_millis(300));
    koushin.click(OPEN_WRAPPED);
    let url = opened(test);
    let (page, token) = url.split_once("#t=").unwrap();
    let get = |path: &str| ask("GET", &format!("{page}{path}"), &[("X-Koushin-Token", token)], "");
    assert_eq!(ask("GET", page, &[], "").0, 200);
    assert_eq!(ask("GET", &format!("{page}api/data"), &[], "").0, 403);
    let doc: Value = serde_json::from_str(&get("api/data").1).unwrap();
    assert_eq!(
        (&doc["year"], &doc["sources"]["koushin"]["available"]),
        (&json!(2026), &json!(true))
    );
    assert_eq!(doc["games"]["guessOpening"]["song"], "Quiet Letters");
    assert_eq!(get("api/opening"), (200, "OggS la la la".into()));
    assert_eq!(
        get(&format!("api/img/{}", doc["user"]["avatar"].as_str().unwrap())),
        (200, "GIF89a...".into())
    );
    // One without a picture. The page draws something itself.
    assert_eq!(doc["media"]["a100"]["title"], "Alpha");
    assert_eq!(get("api/img/a100").0, 404);

    // The same page, and nothing new is asked.
    koushin.click(OPEN_WRAPPED);
    assert_eq!(opened(test), url);
    koushin.quit();
    let koushin = start(test, &site.address, NOW);
    thread::sleep(Duration::from_millis(700));
    koushin.click(OPEN_WRAPPED);
    assert_ne!(opened(test), url);
    koushin.quit();
    assert_eq!(site.asked().len(), asked + 1);

    // It's over: only the statistics stay.
    let koushin = start(test, &site.address, OVER);
    thread::sleep(Duration::from_millis(700));
    koushin.click(OPEN_WRAPPED);
    thread::sleep(Duration::from_millis(300));
    koushin.quit();
    assert!(!folder(test).join("browser.txt").exists());
    let left = fs::read_dir(&state)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap());
    let left: Vec<_> = left.filter(|n| n.starts_with("wrapped")).collect();
    assert_eq!(left, [""; 0]);
    assert!(is_there(test, "2026-01.dat"));
    assert_eq!(site.asked().len(), asked + 2);
}

#[test]
fn nothing_to_show() {
    let test = "wrapped-nothing";
    let _ = fs::remove_dir_all(folder(test));
    let koushin = start(test, "http://127.0.0.1:1", NOW);
    until_logged(test, "nothing to show", 1);
    koushin.click(OPEN_WRAPPED);
    thread::sleep(Duration::from_millis(300));
    koushin.quit();
    assert!(!folder(test).join("browser.txt").exists() && !is_there(test, "wrapped-2026.dat"));
}
