//! Reads the pages of animefillerlist.com.

use crate::anilist::title;
use crate::date::day;

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// "/shows/naruto"
    pub path: String,
    /// Its names, already short.
    names: Vec<String>,
    /// The year in its name, or 0.
    year: u32,
}

// reading html by hand like a fucking caveman
/// The page with all shows. Every one is a link with one or two names:
/// "My Hero Academia (Boku no Hero Academia)".
pub fn pages(html: &str) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    for link in html.split("<a href=\"").skip(1).filter(|l| l.starts_with("/shows/")) {
        let parts = link.split_once('"').and_then(|(path, rest)| {
            let (_, text) = rest.split_once('>')?;
            Some((path, text.split_once("</a>")?.0))
        });
        // Some links have a picture instead.
        let Some((path, text)) = parts.filter(|(_, text)| !text.contains('<')) else {
            continue;
        };
        let text = unescape(text.trim());
        let two = text.strip_suffix(')').and_then(|t| t.rsplit_once(" ("));
        let names = two.map_or(vec![&*text], |(first, second)| vec![first, second]);
        let year = |t: &str| {
            t.split(['(', ')'])
                .find_map(|t| t.parse().ok().filter(|y| (1900..2100).contains(y)))
        };
        let year = year(&text).unwrap_or(0);
        let names: Vec<_> = names.into_iter().map(short).filter(|n| !n.is_empty()).collect();
        // The popular ones are there twice.
        if !names.is_empty() && !pages.iter().any(|p| p.path == path) {
            pages.push(Page {
                path: path.into(),
                names,
                year,
            });
        }
    }
    pages
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Episode {
    pub number: u32,
    /// Episodes with a part of the story are "Mixed Canon/Filler", and those
    /// don't count.
    pub filler: bool,
    pub day: i64,
}

/// All episodes on a show's page. They count on over all seasons.
pub fn episodes(html: &str) -> Vec<Episode> {
    let rows = html.split("<tr class=\"").skip(1);
    let episodes = rows.filter_map(|row| {
        let row = row.split_once("</tr>")?.0;
        let cell = |name: &str| {
            let (_, text) = row.split_once(&format!("<td class=\"{name}\">"))?;
            Some(text.split_once('<')?.0.trim())
        };
        let mut date = cell("Date")?.split('-').map(|n| n.parse().ok());
        Some(Episode {
            number: cell("Number")?.parse().ok()?,
            filler: row.starts_with("filler"),
            day: day(date.next()??, date.next()??, date.next()??),
        })
    });
    episodes.collect()
}

/// The number on the page of a season's first episode, for a season that
/// started on this day. `None` if the page is about something else.
pub fn season_start(episodes: &[Episode], start: i64) -> Option<u32> {
    // Shows at night are on one day or the next, depending on who you ask.
    const NEAR: i64 = 3;
    let at = episodes.iter().position(|e| e.day >= start - NEAR)?;
    let first = &episodes[at];
    let fits = if at == 0 {
        // Some shows were seen somewhere before they were on TV.
        first.day <= start + 31
    } else {
        // Without a break before it, it's a spin-off next to the show.
        first.day <= start + NEAR && first.day - episodes[at - 1].day >= 14
    };
    fits.then_some(first.number)
}

/// &#039; and others like it.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out += before;
        let known = after.split_once(';').and_then(|(name, after)| Some((letter(name)?, after)));
        (out, rest) = match known {
            Some((c, after)) => (out + &c.to_string(), after),
            None => (out + "&", after),
        };
    }
    out + rest
}

fn letter(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "quot" => Some('"'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        _ => {
            let number = name.strip_prefix('#')?;
            let hex = number.strip_prefix('x').map(|n| u32::from_str_radix(n, 16));
            char::from_u32(hex.unwrap_or_else(|| number.parse()).ok()?)
        }
    }
}

/// The page of the show with these names, which started in this year.
pub fn find<'a>(pages: &'a [Page], names: &[&str], year: u32) -> Option<&'a Page> {
    let names: Vec<_> = names.iter().map(|n| short(n)).filter(|n| !n.is_empty()).collect();
    let mut best = None;
    for page in pages.iter().filter(|p| p.year <= year) {
        for (place, on_page) in page.names.iter().enumerate() {
            for name in &names {
                let Some(different) = difference(name, on_page) else {
                    continue;
                };
                // Of two shows with one name, the newer one has a year.
                let order = (different, place, year - page.year);
                if best.is_none_or(|(b, _)| order < b) {
                    best = Some((order, page));
                }
            }
        }
    }
    best.map(|(_, page)| page)
}

/// A name without what's different for every season: "II", "Part 2" or
/// "Final Season".
fn short(name: &str) -> String {
    let mut name = title::plain(name);
    while let Some((before, last)) = name.rsplit_once(' ') {
        let number = matches!(last, "ii" | "iii" | "iv" | "v") || (last.len() == 1 && ("2"..="9").contains(&last));
        let word = matches!(
            last,
            "season" | "part" | "final" | "series" | "2nd" | "3rd" | "4th" | "5th" | "6th" | "7th"
        );
        if !number && !word {
            break;
        }
        name.truncate(before.len());
    }
    name
}

/// 0 is the same name. `None` is another show.
fn difference(name: &str, on_page: &str) -> Option<usize> {
    const WITH_MORE: usize = 1000;
    // "Dan Da Dan" and "Dandadan", "Haikyu" and "Haikyuu"
    let (a, b) = (name.replace(' ', ""), on_page.replace(' ', ""));
    let letters = distance(&a, &b);
    if letters <= a.len().max(b.len()) / 7 {
        return Some(letters);
    }
    // "Bleach Thousand Year Blood War": the more words are the same, the better.
    let more = name.strip_prefix(on_page)?;
    more.starts_with(' ').then(|| WITH_MORE - on_page.len().min(WITH_MORE - 100))
}

/// How many letters have to change to get from `a` to `b`.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.bytes().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        assert_eq!(distance("naruto", "naruto"), 0);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!((distance("", "abc"), distance("abc", "")), (3, 3));
    }

    fn page(name: &str) -> String {
        let link = |path: &str, name: &str| format!("<li><a href=\"/shows/{path}\">{name}</a></li>\n");
        let all: String = [
            ("one-pace", "One Pace (One Piece)"),
            ("one-piece", "One Piece"),
            ("one-piece-0", "The One Piece"),
            ("hunter-x-hunter", "Hunter \u{d7} Hunter (2011)"),
            ("hunter-x-hunter-1999", "Hunter \u{d7} Hunter "),
            ("fruits-basket-2001", "Fruits Basket (Furuba)"),
            ("fruits-basket-2019", "Fruits Basket (2019)"),
            ("my-hero-academia", "My Hero Academia (Boku no Hero Academia)"),
            ("my-hero-academia-vigilantes", "My Hero Academia: Vigilantes"),
            ("kuroko", "Kuroko&#039;s Basketball  (Kuroko no Basket)"),
            ("city-hunter", "Noragami OVAs"),
            ("monster", "Monster"),
            ("dandadan", "Dandadan"),
            ("bleach", "BLEACH"),
            ("tybw", "Bleach: Thousand-Year Blood War"),
        ]
        .map(|(path, name)| link(path, name))
        .concat();
        // The popular ones come first, with a picture.
        let pages = pages(&(link("one-piece", "<img src=\"a.jpg\" />") + &all));
        assert_eq!(pages.len(), 15);
        let (name, year) = name.rsplit_once(' ').unwrap();
        let found = find(&pages, &[name], year.parse().unwrap());
        found.map_or("", |p| p.path.trim_start_matches("/shows/")).into()
    }

    #[test]
    fn finds_the_page() {
        for (name_and_year, want) in [
            ("ONE PIECE 1999", "one-piece"),
            ("Hunter x Hunter (2011) 2011", "hunter-x-hunter"),
            ("HUNTER\u{d7}HUNTER 1999", "hunter-x-hunter-1999"),
            ("Fruits Basket 2nd Season 2020", "fruits-basket-2019"),
            ("Fruits Basket 2001", "fruits-basket-2001"),
            ("Boku no Hero Academia 3 2018", "my-hero-academia"),
            ("My Hero Academia FINAL SEASON 2025", "my-hero-academia"),
            ("My Hero Academia: Vigilantes 2025", "my-hero-academia-vigilantes"),
            ("Kuroko's Basketball 2 2013", "kuroko"),
            ("DAN DA DAN Season 2 2025", "dandadan"),
            ("BLEACH: Thousand-Year Blood War - The Separation 2023", "tybw"),
            // No page, and not one that only looks like it
            ("Noragami Aragoto 2015", ""),
            ("My Little Monster 2012", ""),
            ("\u{846c}\u{9001} 2023", ""),
        ] {
            assert_eq!(page(name_and_year), want, "{name_and_year}");
        }
    }

    #[test]
    fn reads_episodes() {
        let row = |kind, n, date| {
            format!(
                "<tr class=\"{kind} even\" id=\"eps-{n}\"><td class=\"Number\">{n}</td><td class=\"Title\"><a href=\"/a\">A</a></td>\
                 <td class=\"Type\"><span>B</span></td><td class=\"Date\">{date}</td> </tr>"
            )
        };
        let html = [
            row("filler", 26, "2003-04-02"),
            row("mixed_canon/filler", 27, "2003-04-09"),
            row("filler", 28, ""),
        ]
        .concat();
        let want = [(26, true, day(2003, 4, 2)), (27, false, day(2003, 4, 9))];
        assert_eq!(
            episodes(&html),
            want.map(|(number, filler, day)| Episode { number, filler, day })
        );
    }

    #[test]
    fn finds_the_season() {
        // 12 episodes in 2020, and 12 more in 2021
        let (first, second) = (day(2020, 1, 5), day(2021, 7, 4));
        let start = |n: u32| if n <= 12 { first } else { second - 7 * 12 };
        let all: Vec<_> = (1..=24)
            .map(|number| Episode {
                number,
                filler: false,
                day: start(number) + i64::from(number - 1) * 7,
            })
            .collect();
        assert_eq!(season_start(&all, first), Some(1));
        assert_eq!(season_start(&all, first - 20), Some(1)); // seen early
        assert_eq!(season_start(&all, second), Some(13));
        assert_eq!(season_start(&all, second + 1), Some(13));
        // Spin-offs next to it, and a new version after it
        assert_eq!(season_start(&all, first + 21), None);
        assert_eq!(season_start(&all, second - 11), None);
        assert_eq!(season_start(&all, second + 2000), None);
    }
}
