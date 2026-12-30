//! Finds the show of a file on AniList.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;

use super::media::{Anime, Media, FIELDS};
use super::title::{is_later_part, plain, season_number_after, season_said, without_season, words};
use super::{again, ask, Error};

#[derive(Deserialize)]
struct Found {
    #[serde(rename = "Page")]
    page: Page,
}

#[derive(Deserialize)]
struct Page {
    media: Vec<Media>,
}

pub fn find(title: &str, season: Option<u32>, year: Option<u32>) -> Result<Anime, Error> {
    // Shows with many seasons have even more movies and specials.
    let most = if season.is_some_and(|s| s > 1) { 25 } else { 10 };
    let found = search(title, most)?;
    pick(&found, title, season, year).map(Media::anime).ok_or(Error::Missing)
}

/// Everything AniList finds, for the page to pick from.
pub fn find_all(text: &str) -> Result<Vec<Anime>, Error> {
    Ok(search(text, 25)?.iter().map(Media::anime).collect())
}

pub fn by_id(id: u32) -> Result<Anime, Error> {
    #[derive(Deserialize)]
    struct Found {
        #[serde(rename = "Media")]
        media: Option<Media>,
    }
    let query = format!("query($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} }} }}");
    let found: Found = again(|| ask(None, &query, json!({"id": id})))?;
    found.media.as_ref().map(Media::anime).ok_or(Error::Missing)
}

fn search(text: &str, most: u32) -> Result<Vec<Media>, Error> {
    let order = "sort: [SEARCH_MATCH, START_DATE_DESC]";
    let query = format!(
        "query($search: String) {{ Page(perPage: {most}) {{ media(search: $search, type: ANIME, {order}) {{ {FIELDS} synonyms }} }} }}"
    );
    let found: Found = again(|| ask(None, &query, json!({"search": text})))?;
    Ok(found.page.media)
}

struct Fit<'a> {
    media: &'a Media,
    score: f64,
    exact: bool,
    /// Words that the best title has in common with the file, and in total.
    shared: usize,
    words: usize,
}

fn fit<'a>(media: &'a Media, title: &str) -> Fit<'a> {
    let wanted = words(title);
    let mut best = Fit {
        media,
        score: 0.0,
        exact: false,
        shared: 0,
        words: 0,
    };
    for t in media.title.all() {
        let t = plain(t);
        if t.is_empty() || title.is_empty() {
            continue;
        }
        let has = words(&t);
        let shared = wanted.intersection(&has).count();
        let of = |all: usize| if all > 0 { shared as f64 / all as f64 } else { 0.0 };
        let exact = t == title;
        let mut score = of(wanted.len()) + 0.25 * of(wanted.len() + has.len() - shared);
        if t.starts_with(title) || title.starts_with(&t) {
            score += 0.15;
        }
        if exact {
            score += 1.0;
        }
        if score > best.score {
            best = Fit {
                media,
                score,
                exact,
                shared,
                words: has.len(),
            };
        }
    }
    best
}

fn is_tv(f: &Fit) -> bool {
    f.media.format.as_deref() == Some("TV")
}

fn pick<'a>(found: &'a [Media], title: &str, season: Option<u32>, year: Option<u32>) -> Option<&'a Media> {
    let title = plain(title);
    // One word in common is too little when there are more.
    let needed = words(&title).len().min(2);
    let mut list: Vec<Fit> = found
        .iter()
        .map(|m| fit(m, &title))
        .filter(|f| f.exact || f.shared >= needed)
        .collect();
    // A title without Latin letters can't be compared: AniList's own order is
    // the best there is, but seasons still have to be in order.
    if !title.is_empty() || season.is_some() {
        list.sort_by(|a, b| {
            let when = |f: &Fit| (f.media.year().unwrap_or(u32::MAX), f.media.id());
            let better = b.exact.cmp(&a.exact).then(b.score.total_cmp(&a.score));
            better.then(a.words.cmp(&b.words)).then(when(a).cmp(&when(b)))
        });
    }
    let by_season = season.and_then(|s| pick_season(&list, &title, s));
    if by_season.is_none() && season.is_some() && list.iter().any(is_tv) {
        list.retain(is_tv);
    }
    let by_year = || {
        list.iter()
            .find(|f| year.is_some() && f.media.year() == year)
            .map(|f| f.media)
    };
    by_season.or_else(by_year).or_else(|| Some(list.first()?.media))
}

/// The season AniList says it is, and the title that says it.
fn season_of<'a>(media: &'a Media, name: &str) -> Option<(u32, &'a str)> {
    let titles = || media.title.all();
    let others = || media.synonyms.iter().map(String::as_str);
    let said = |t| Some((season_said(t)?, t));
    let after = |t| Some((season_number_after(t, name)?, t));
    let found = titles().find_map(said).or_else(|| others().find_map(said));
    found
        .or_else(|| titles().find_map(after))
        .or_else(|| others().find_map(after))
}

/// `list` is sorted, the best one first.
fn pick_season<'a>(list: &[Fit<'a>], title: &str, season: u32) -> Option<&'a Media> {
    let is_series = |f: &&Fit| f.media.format.as_deref().is_some_and(super::media::is_series);
    let is_part = |f: &Fit| f.media.title.all().any(is_later_part);
    let mut tv: Vec<&Fit> = list.iter().filter(|f| is_tv(f)).collect();
    if tv.is_empty() {
        tv = list.iter().collect();
    }

    // The first season mostly doesn't say so.
    if season == 1 {
        let same = |t: &str| plain(t) == title && season_said(t).is_none() && !is_later_part(t);
        if let Some(f) = tv.iter().find(|f| f.media.title.all().any(same)) {
            return Some(f.media);
        }
    }

    let number = |f: &Fit| season_of(f.media, title).map(|(n, _)| n);
    // "Show: Spin-off Season 2" isn't season 2 of "Show".
    let show = tv.iter().find(|f| number(f).is_none() && !is_part(f)).map(|f| f.media.id());
    let is_spin_off = |f: &Fit| {
        season_of(f.media, title).is_some_and(|(_, said)| {
            let name = without_season(said);
            let other = |o: &Fit| !o.exact && !is_part(o) && Some(o.media.id()) != show && number(o).is_none();
            name != title && list.iter().any(|o| other(o) && o.media.title.all().any(|t| plain(t) == name))
        })
    };

    // The best is when AniList says which season it is.
    let most = list.iter().map(|f| f.shared).max();
    let right = list
        .iter()
        .filter(is_series)
        .filter(|f| Some(f.shared) == most && number(f) == Some(season) && !is_spin_off(f));
    if let Some(f) = right.min_by_key(|f| (is_part(f), !is_tv(f))) {
        return Some(f.media);
    }

    // Otherwise they come one after another. The ones with another number
    // can't be it, but they count.
    let real = || tv.iter().filter(|f| !is_spin_off(f));
    let earlier: HashSet<u32> = real().filter_map(|f| number(f)).filter(|n| *n < season).collect();
    let mut rest = real().filter(|f| number(f).is_none() && !is_part(f));
    let at = (season as usize).checked_sub(earlier.len() + 1)?;
    let found = rest.nth(at);
    // Some releases count the second half as a season.
    let other = || tv.get(season as usize - 1).filter(|f| is_part(f) || is_spin_off(f));
    found.or_else(other).map(|f| f.media)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The titles, with synonyms behind them, the format and the year.
    fn show(id: usize, (titles, format, year): &(&str, &str, u32)) -> Media {
        let titles: Vec<&str> = titles.split(" | ").collect();
        let media = json!({"id": id, "title": {"english": titles[0], "romaji": titles.get(1)}, "format": format,
            "synonyms": titles.get(2..).unwrap_or_default(), "startDate": {"year": year}});
        serde_json::from_value(media).unwrap()
    }

    /// The title of every season, with the shows in the order AniList has them.
    #[track_caller]
    fn check(title: &str, shows: &[(&str, &str, u32)], want: &[&str]) {
        let found: Vec<Media> = shows.iter().enumerate().map(|(i, s)| show(i + 1, s)).collect();
        for (season, want) in (1..).zip(want) {
            let media = pick(&found, title, Some(season), None).unwrap();
            assert_eq!(media.title.all().next(), Some(*want), "{title} S{season}");
        }
    }

    #[test]
    fn second_halves() {
        check(
            "Spy x Family",
            &[
                ("SPY x FAMILY | SPY×FAMILY", "TV", 2022),
                ("SPY x FAMILY Season 2 | SPY×FAMILY Season 2", "TV", 2023),
                ("SPY x FAMILY Season 3 | SPY×FAMILY Season 3", "TV", 2025),
                ("SPY x FAMILY Cour 2 | SPY×FAMILY Part 2", "TV", 2022),
                ("SPY x FAMILY CODE: White | SPY×FAMILY CODE: White", "MOVIE", 2023),
            ],
            &["SPY x FAMILY", "SPY x FAMILY Season 2", "SPY x FAMILY Season 3"],
        );
        let (one, two) = (
            "Mushoku Tensei: Isekai Ittara Honki Dasu",
            "Mushoku Tensei II: Isekai Ittara Honki Dasu",
        );
        check(
            "Mushoku Tensei",
            &[
                (&format!("Mushoku Tensei: Jobless Reincarnation | {one}"), "TV", 2021),
                (
                    &format!("Mushoku Tensei: Jobless Reincarnation Season 2 | {two} | {one} 2nd Season"),
                    "TV",
                    2023,
                ),
                (
                    &format!("Mushoku Tensei: Jobless Reincarnation Season 2 Part 2 | {two} Part 2"),
                    "TV",
                    2024,
                ),
                (
                    &format!("Mushoku Tensei: Jobless Reincarnation Cour 2 | {one} Part 2"),
                    "TV",
                    2021,
                ),
            ],
            &[
                "Mushoku Tensei: Jobless Reincarnation",
                "Mushoku Tensei: Jobless Reincarnation Season 2",
            ],
        );
        let stone = [
            ("Dr. STONE | Dr. STONE | Dcst", "TV", 2019),
            ("Dr. STONE: STONE WARS | Dr. STONE: STONE WARS | Dr. STONE 2", "TV", 2021),
            ("Dr. STONE New World | Dr. STONE: NEW WORLD | Dr.STONE Season 3", "TV", 2023),
            (
                "Dr. STONE SCIENCE FUTURE | Dr. STONE: SCIENCE FUTURE | Dr.STONE Season 4",
                "TV",
                2025,
            ),
            (
                "Dr. STONE New World Part 2 | Dr. STONE: NEW WORLD Part 2 | Dr.STONE Season 3 Part 2",
                "TV",
                2023,
            ),
            (
                "Dr. STONE SCIENCE FUTURE Cour 2 | Dr. STONE: SCIENCE FUTURE Part 2 | Dr.STONE Season 4 Part 2",
                "TV",
                2025,
            ),
        ];
        let want = [
            "Dr. STONE",
            "Dr. STONE: STONE WARS",
            "Dr. STONE New World",
            "Dr. STONE SCIENCE FUTURE",
        ];
        check("Dr. Stone", &stone, &want);
        check("Dr Stone New World", &stone, &["Dr. STONE New World"]);
        // Nothing else it could be
        let halves = [
            ("86 EIGHTY-SIX | 86", "TV", 2021),
            ("86 EIGHTY-SIX Part 2 | 86 Part 2", "TV", 2021),
        ];
        check("86", &halves, &["86 EIGHTY-SIX", "86 EIGHTY-SIX Part 2"]);
    }

    #[test]
    fn numbers_and_spin_offs() {
        let live = [
            "Date A Live",
            "Date A Live II",
            "Date A Live III",
            "Date A Live IV",
            "Date A Live V",
        ];
        let shows: Vec<_> = [4, 0, 2, 1, 3].map(|i| (live[i], "TV", 2013 + i as u32)).into();
        check("Date A Live", &shows, &live);
        check(
            "JoJo's Bizarre Adventure",
            &[
                ("JoJo's Bizarre Adventure (TV)", "TV", 2012),
                ("JoJo's Bizarre Adventure: Stardust Crusaders", "TV", 2014),
                (
                    "JoJo's Bizarre Adventure: Stardust Crusaders - Battle in Egypt | JoJo - Egypt-hen | \
                     JoJo's Bizarre Adventure: Stardust Crusaders 2nd Season",
                    "TV",
                    2015,
                ),
            ],
            &[
                "JoJo's Bizarre Adventure (TV)",
                "JoJo's Bizarre Adventure: Stardust Crusaders",
            ],
        );
        let sins = "The Seven Deadly Sins";
        let knights = "The Seven Deadly Sins: Four Knights of the Apocalypse";
        check(
            sins,
            &[
                (sins, "TV", 2014),
                (&format!("{sins}: Revival of the Commandments"), "TV", 2018),
                (knights, "TV", 2023),
                (&format!("{knights} Season 2"), "TV", 2024),
            ],
            &[sins, "The Seven Deadly Sins: Revival of the Commandments"],
        );
        let ace = "Ace of the Diamond";
        let seasons = ["", " Second Season", " act II", " act II -Second Season-"].map(|s| format!("{ace}{s}"));
        let shows: Vec<_> = (2013..).zip(&seasons).map(|(year, s)| (&**s, "TV", year)).collect();
        check(ace, &shows, &seasons.each_ref().map(|s| &**s));
        // Not every season is on TV.
        let rent = [("Rent-a-Girlfriend", "TV", 2020), ("Rent-a-Girlfriend Season 2", "ONA", 2025)];
        check(
            "Rent-a-Girlfriend",
            &rent,
            &["Rent-a-Girlfriend", "Rent-a-Girlfriend Season 2"],
        );
    }
}
