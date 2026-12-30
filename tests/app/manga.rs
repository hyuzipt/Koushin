//! Manga, with a fake Suwayomi.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::programs::*;
use crate::site::Site;

const APP: &str = "1485726894795133021";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

/// The chapter that was read last, and the status of the answers.
struct Suwayomi {
    site: Site,
    last: Arc<Mutex<(u32, Value)>>,
}

impl Suwayomi {
    fn open() -> Suwayomi {
        let last = Arc::new(Mutex::new((200, Value::Null)));
        let says = last.clone();
        let site = Site::open(move |what, body| {
            assert!(what == "POST /api/graphql" && body.contains("LAST_READ_AT"), "{what}");
            let (status, chapter) = says.lock().unwrap().clone();
            let nodes = if chapter.is_null() { json!([]) } else { json!([chapter]) };
            (status, json!({"data": {"chapters": {"nodes": nodes}}}).to_string())
        });
        Suwayomi { site, last }
    }

    fn read(&self, manga: &str, chapter: f64, at: u64) {
        let id = manga.len();
        *self.last.lock().unwrap() = (
            200,
            json!({"chapterNumber": chapter, "lastReadAt": at.to_string(),
                "manga": {"id": id, "title": manga, "status": "COMPLETED"}}),
        );
    }
}

fn start(test: &str, suwayomi: &Suwayomi) -> Koushin {
    let _ = fs::remove_dir_all(folder(test));
    let mut command = Koushin::command(test, "127.0.0.1:0", env!("CARGO_BIN_EXE_Koushin"));
    command.env("SUWAYOMI_URL", format!("{}/", suwayomi.site.address));
    command
        .env("SUWAYOMI_POLL_SEC", "1")
        .env("SUWAYOMI_READING_TIMEOUT_SEC", "10");
    Koushin(command.spawn().unwrap())
}

/// Nothing new for a few looks at Suwayomi.
fn quiet(discord: &Discord) {
    let a = discord.activities.recv_timeout(Duration::from_millis(2500));
    assert!(a.is_err(), "sent again: {a:?}");
}

#[test]
fn reading() {
    let test = "manga";
    let suwayomi = Suwayomi::open();
    suwayomi.read("Good Manga", 5.0, now());
    let discord = Discord::open(test);
    let koushin = start(test, &suwayomi);
    let a = discord.next();
    let start = a["timestamps"]["start"].as_u64().unwrap();
    assert!(now() - start < 5);
    assert_eq!(
        a,
        json!({"name": "Suwayomi", "details": "Good Manga!", "state": "Reading: Ch. 5 / 100 chapters", "type": 3,
            "assets": {"large_image": "https://example.com/m.jpg", "large_text": "Good Manga!",
                "large_url": "https://anilist.co/manga/50", "small_image": "suwayomi", "small_text": "Suwayomi"},
            "timestamps": {"start": start}})
    );
    assert_eq!(discord.apps.recv().unwrap(), APP);
    // Another page, and then a server that's confused for a moment
    suwayomi.read("Good Manga", 5.0, now() + 1);
    suwayomi.last.lock().unwrap().0 = 500;
    quiet(&discord);
    suwayomi.read("Good Manga", 5.5, now() + 2);
    let a = discord.next();
    assert_eq!(
        (&a["state"], &a["timestamps"]["start"]),
        (&json!("Reading: Ch. 5.5 / 100 chapters"), &json!(start))
    );
    // Not on AniList
    suwayomi.read("Other", 1.0, now() + 3);
    let a = discord.next();
    assert_eq!(
        (&a["details"], &a["state"], &a["assets"]["large_image"]),
        (&json!("Other"), &json!("Reading: Ch. 1"), &json!("suwayomi"))
    );
    assert!(a["assets"].get("large_url").is_none() && a["timestamps"]["start"].as_u64().unwrap() > start);
    // No page for a while
    let since = Instant::now();
    assert!(discord.activities.recv_timeout(Duration::from_secs(13)).unwrap().is_null());
    assert!(since.elapsed() > Duration::from_secs(8));
    koushin.quit();
}

#[test]
fn only_what_is_read_now() {
    let test = "manga-old";
    let suwayomi = Suwayomi::open();
    suwayomi.read("Good Manga", 5.0, now() - 3600);
    let discord = Discord::open(test);
    let koushin = start(test, &suwayomi);
    quiet(&discord);
    suwayomi.read("Good Manga", 5.0, now());
    assert_eq!(discord.next()["state"], "Reading: Ch. 5 / 100 chapters");
    // Off and on again
    koushin.click(TOGGLE_MANGA);
    assert!(discord.next().is_null());
    let asked = suwayomi.site.asked().len();
    quiet(&discord);
    assert_eq!(suwayomi.site.asked().len(), asked);
    koushin.click(TOGGLE_MANGA);
    assert_eq!(discord.next()["state"], "Reading: Ch. 5 / 100 chapters");
    // Suwayomi closes
    suwayomi.site.close();
    assert!(discord.next().is_null());
    koushin.quit();
}

#[test]
fn next_to_an_anime() {
    let test = "manga-anime";
    let suwayomi = Suwayomi::open();
    suwayomi.read("Good Manga", 5.0, now());
    let manga = Discord::open(test);
    let koushin = start(test, &suwayomi);
    assert_eq!(manga.next()["name"], "Suwayomi");
    let anime = Discord::open(test);
    let mpv = Mpv::open(test, "Long Show - 01.mkv", 100.0);
    anime.until("Episode 1/24", true);
    assert_eq!(
        (manga.apps.recv().unwrap(), anime.apps.recv().unwrap()),
        (APP.into(), "1434412611411120198".into())
    );
    manga.nothing_new();
    // "Enable Discord Rich Presence" is for both.
    koushin.click(TOGGLE_DISCORD);
    assert!(manga.next().is_null() && anime.next().is_null());
    drop(mpv);
    koushin.quit();
}
