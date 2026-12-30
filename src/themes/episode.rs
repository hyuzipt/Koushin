//! Which openings and endings an episode has.

use super::saved::{Anime, Theme};
use super::Shown;
use crate::{stats, text};

/// How many fit in the menu.
const MOST: usize = 4;

struct Found<'a> {
    theme: &'a Theme,
    page: &'a str,
    /// AnimeThemes says that this episode has it. Without that, it's one of
    /// all that are possible.
    exact: bool,
}

/// `only` is for movies and others with one episode, which have all of them.
pub fn themes(anime: &Anime, episode: Option<u32>, only: bool) -> Vec<Shown> {
    let mut found = find(anime, episode, only);
    if found.len() > MOST {
        found.retain(|f| f.exact);
    }
    if found.len() > MOST {
        return Vec::new(); // never just some of them
    }
    let only_one = |kind: &str| found.iter().filter(|f| f.exact && f.theme.kind == kind).count() == 1;
    let shown = found.iter().map(|f| {
        let t = f.theme;
        let name = if f.exact && only_one(&t.kind) { &t.kind } else { &t.slug };
        Shown {
            text: menu_text(name, &t.song, &t.artist),
            page: address(anime, f),
            anime_page: anime.url.clone(),
            about: stats::Theme {
                id: t.id,
                kind: t.kind.clone(),
                slug: t.slug.clone(),
                song: t.song.clone(),
                artist: t.artist.clone(),
                exact: f.exact,
            },
        }
    });
    shown.collect()
}

fn find(anime: &Anime, episode: Option<u32>, only: bool) -> Vec<Found<'_>> {
    // Dubs and others only if there's nothing else.
    let all_other = anime.themes.iter().all(|t| t.other_version);
    let mut out = Vec::new();
    for kind in ["OP", "ED"] {
        let (mut exact, mut possible) = (Vec::new(), Vec::new());
        let right = |t: &&Theme| t.kind == kind && (all_other || !t.other_version);
        for theme in anime.themes.iter().filter(right) {
            let known = || theme.entries.iter().filter_map(|e| Some((e, ranges(&e.episodes)?)));
            let has = |r: &[(u32, u32)]| episode.is_some_and(|n| r.iter().any(|(a, b)| (*a..=*b).contains(&n)));
            let entry = known().find(|(_, r)| has(r)).map(|(e, _)| e);
            let mut found = Found {
                theme,
                page: entry.map_or("", |e| &e.page),
                exact: true,
            };
            if entry.is_some() || only {
                exact.push(found);
            } else if episode.is_none() || known().next().is_none() {
                found.exact = false;
                possible.push(found);
            }
        }
        out.extend(if exact.is_empty() { possible } else { exact });
    }
    out
}

/// "1-7, 9-11", "13" or "25-". `None` if it says something else.
fn ranges(text: &str) -> Option<Vec<(u32, u32)>> {
    let range = |part: &str| {
        let number = |t: &str| t.trim().parse::<u32>().ok();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) if b.trim().is_empty() => (number(a)?, u32::MAX),
            Some((a, b)) => (number(a)?, number(b)?),
            None => (number(part)?, number(part)?),
        };
        (a <= b).then_some((a, b))
    };
    text.split(',').map(range).collect()
}

/// The page of this version, else of another one, else of the anime.
fn address(anime: &Anime, found: &Found) -> String {
    let others = found.theme.entries.iter().map(|e| &*e.page);
    match [found.page].into_iter().chain(others).find(|p| !p.is_empty()) {
        Some(page) => format!("{}/{}", anime.url.trim_end_matches('/'), text::encode(page)),
        None => anime.url.clone(),
    }
}

/// "OP: song - artist", not too wide for a menu.
fn menu_text(name: &str, song: &str, artist: &str) -> String {
    const WIDEST: usize = 70;
    let song = if song.is_empty() { "(unknown song)" } else { song };
    let mut text = format!("{name}: {song}");
    if !artist.is_empty() {
        text += &format!(" - {artist}");
    }
    if text.chars().count() > WIDEST {
        text = text.chars().take(WIDEST - 1).collect::<String>() + "…";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::saved::Entry;
    use super::*;

    #[test]
    fn reads_ranges() {
        for (text, want) in [
            ("1-12", Some(vec![(1, 12)])),
            ("1-7, 9-11", Some(vec![(1, 7), (9, 11)])),
            ("13", Some(vec![(13, 13)])),
            ("25-", Some(vec![(25, u32::MAX)])),
            ("", None),
            ("OVA", None),
            ("12-3", None),
            ("1-4, BD", None),
        ] {
            assert_eq!(ranges(text), want, "{text}");
        }
    }

    /// "OP1 1-7, 9-11 = page"
    fn anime(themes: &[&str]) -> Anime {
        let mut anime = Anime::new(1);
        anime.url = "https://animethemes.moe/anime/show".into();
        for (id, text) in (1..).zip(themes) {
            let (slug, rest) = text.split_once(' ').unwrap();
            let entry = |e: &str| {
                let (episodes, page) = e.split_once('=').unwrap_or((e, ""));
                Entry {
                    version: 1,
                    episodes: episodes.trim().into(),
                    page: page.trim().into(),
                    audio: String::new(),
                }
            };
            anime.themes.push(Theme {
                id,
                kind: slug[..2].into(),
                slug: slug.into(),
                other_version: slug.contains('-'),
                song: slug.to_lowercase(),
                artist: String::new(),
                entries: rest.split(';').map(entry).collect(),
            });
        }
        anime
    }

    fn texts(anime: &Anime, episode: Option<u32>, only: bool) -> String {
        let all = themes(anime, episode, only);
        all.iter().map(|t| &*t.text).collect::<Vec<_>>().join(", ")
    }

    /// Bocchi the Rock!: some episodes have no opening, and there are four endings.
    #[test]
    fn right_ones_for_the_episode() {
        let bocchi = ["OP1 1-7, 9-11", "ED1 1-3", "ED2 4-7", "ED3 8-11", "ED4 12", "OP1-Dub 1-12"];
        let show = anime(&bocchi);
        for (n, want) in [
            (1, "OP: op1, ED: ed1"),
            (5, "OP: op1, ED: ed2"),
            (8, "ED: ed3"),
            (12, "ED: ed4"),
            (13, ""),
        ] {
            assert_eq!(texts(&show, Some(n), false), want, "{n}");
        }
        // Five are too many, and four are fine.
        assert_eq!(texts(&show, None, false), "");
        let show = anime(&bocchi[..4]);
        assert_eq!(texts(&show, None, false), "OP1: op1, ED1: ed1, ED2: ed2, ED3: ed3");
    }

    #[test]
    fn when_the_site_does_not_say() {
        let show = anime(&["OP1 ", "OP2 13-24", "ED1 1-24"]);
        assert_eq!(texts(&show, Some(3), false), "OP1: op1, ED: ed1");
        assert_eq!(texts(&show, Some(13), false), "OP: op2, ED: ed1");
        // Two in one episode
        let show = anime(&["OP1 1", "OP2 1"]);
        assert_eq!(texts(&show, Some(1), false), "OP1: op1, OP2: op2");
        // A movie has all of them
        let show = anime(&["OP1 ", "ED1 "]);
        assert_eq!(texts(&show, Some(1), true), "OP: op1, ED: ed1");
        assert_eq!(texts(&Anime::new(1), Some(1), false), "");
    }

    #[test]
    fn pages() {
        let show = anime(&["OP1 1-47 = OP1-NCBD1080; 1000 = OP1v2; 1001", "ED1 2000"]);
        let page = |n| themes(&show, Some(n), false).remove(0).page;
        assert_eq!(page(3), "https://animethemes.moe/anime/show/OP1-NCBD1080");
        assert_eq!(page(1000), "https://animethemes.moe/anime/show/OP1v2");
        assert_eq!(page(1001), "https://animethemes.moe/anime/show/OP1-NCBD1080");
        assert_eq!(page(2000), "https://animethemes.moe/anime/show");
    }

    #[test]
    fn menu_texts() {
        assert_eq!(menu_text("OP", "Song", "A & B"), "OP: Song - A & B");
        assert_eq!(menu_text("ED2", "", ""), "ED2: (unknown song)");
        let long = menu_text("OP", &"\u{30a2}".repeat(100), "");
        assert_eq!((long.chars().count(), long.ends_with('…')), (70, true));
    }
}
