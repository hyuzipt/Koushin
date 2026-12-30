//! Makes titles easy to compare: "Attack on Titan Season 3 (2018)" and
//! "attack.on.titan" are the same show.

use std::collections::HashSet;

use crate::text::{digits, edge, is_dash, skip, tidy, word_at};

/// In small letters, without seasons, years and what's in brackets.
pub fn clean(title: &str) -> String {
    let mut t: Vec<char> = title.to_lowercase().chars().collect();
    for part in [brackets, year, season_and_episode] {
        t = without(&t, part);
    }
    t.truncate(before_last_episode(&t));
    for c in &mut t {
        if matches!(c, '_' | '.') {
            *c = ' ';
        }
    }
    for part in [season, season_word] {
        t = without(&t, part);
    }
    let text: String = t.into_iter().collect();
    tidy(text.trim_matches(|c| c == ' ' || is_dash(c)))
}

/// Only Latin letters and numbers. It's empty when a title has none.
pub fn plain(title: &str) -> String {
    let letters = |c: char| if c.is_ascii_alphanumeric() { c } else { ' ' };
    tidy(&clean(title).chars().map(letters).collect::<String>())
}

/// The words of a `plain` title that say something.
pub fn words(plain: &str) -> HashSet<&str> {
    plain.split(' ').filter(|w| w.len() >= 2).collect()
}

fn all_words(title: &str) -> Vec<String> {
    let title = title.to_lowercase();
    let words = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words.map(String::from).collect()
}

/// "2nd" or "second"
fn nth(word: &str) -> Option<u32> {
    let all = ["first", "second", "third", "fourth", "fifth"];
    let number = |end: &&str| word.strip_suffix(*end)?.parse().ok();
    let place = all.iter().position(|w| *w == word).map(|i| i as u32 + 1);
    place.or_else(|| ["st", "nd", "rd", "th"].iter().find_map(number))
}

/// The `plain` title, also without "2nd Season".
pub fn without_season(title: &str) -> String {
    let title = plain(title);
    let words: Vec<&str> = title.split(' ').collect();
    match words.windows(2).position(|w| nth(w[0]).is_some() && w[1] == "season") {
        Some(i) => [&words[..i], &words[i + 2..]].concat().join(" "),
        None => title,
    }
}

/// "Season 2", "2nd Season" or "S2"
pub fn season_said(title: &str) -> Option<u32> {
    let words = all_words(title);
    let two = words.windows(2).find_map(|w| match (&*w[0], &*w[1]) {
        ("season", n) => n.parse().ok().or_else(|| roman(n)),
        (n, "season") => nth(n),
        _ => None,
    });
    let short = || words.iter().find_map(|w| w.strip_prefix('s')?.parse().ok());
    two.or_else(short).filter(|n| (1..100).contains(n))
}

/// The 2 of "Show 2" or "Show II: The Return". `name` is the `plain` title of
/// the show.
pub fn season_number_after(title: &str, name: &str) -> Option<u32> {
    let words = all_words(title);
    let is_part = |i: usize| i > 0 && matches!(&*words[i - 1], "part" | "cour" | "act");
    // Others could be a part of the name, like in "Hunter x Hunter".
    let sure = |w: &str| roman(w).filter(|n| *n <= 4);
    if let Some(n) = (0..words.len()).filter(|i| !is_part(*i)).find_map(|i| sure(&words[i])) {
        return Some(n);
    }
    let name: Vec<&str> = name.split(' ').collect();
    let (start, rest) = words.split_at_checked(name.len())?;
    let next = rest.first().filter(|_| start == name)?;
    let digit = next.parse().ok().filter(|n| next.len() == 1 && *n > 1);
    digit.or_else(|| roman(next))
}

fn roman(word: &str) -> Option<u32> {
    let all = ["ii", "iii", "iv", "v", "vi", "vii"];
    all.iter().position(|r| *r == word).map(|i| i as u32 + 2)
}

/// "Part 2" or "Cour 2". They have their own page on AniList, but belong to
/// the season before.
pub fn is_later_part(title: &str) -> bool {
    let words = all_words(title);
    let later = |w: &str| matches!(w, "2" | "3" | "4" | "ii" | "iii");
    words.iter().any(|w| w == "cour") || words.windows(2).any(|w| w[0] == "part" && later(&w[1]))
}

/// Takes out every part that `find` gives the end of, when it's asked for a
/// beginning.
fn without(t: &[char], find: fn(&[char], usize) -> Option<usize>) -> Vec<char> {
    let mut out = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        match find(t, i) {
            Some(end) => i = end,
            None => {
                out.push(t[i]);
                i += 1;
            }
        }
    }
    out
}

/// " (TV)" or " [1080p]"
fn brackets(t: &[char], i: usize) -> Option<usize> {
    let open = skip(t, i, char::is_whitespace);
    if !matches!(t.get(open), Some('[' | '(')) {
        return None;
    }
    let close = skip(t, open + 1, |c| !matches!(c, ']' | ')'));
    (close < t.len()).then_some(close + 1)
}

/// "2019"
fn year(t: &[char], i: usize) -> Option<usize> {
    let end = digits(t, i);
    let right = end == i + 4 && matches!((t[i], t[i + 1]), ('1', '9') | ('2', '0'));
    (right && edge(t, i) && edge(t, end)).then_some(end)
}

/// "s2"
fn season(t: &[char], i: usize) -> Option<usize> {
    let end = season_number(t, i)?;
    edge(t, end).then_some(end)
}

fn season_number(t: &[char], i: usize) -> Option<usize> {
    if t.get(i) != Some(&'s') || !edge(t, i) {
        return None;
    }
    let end = digits(t, i + 1);
    (2..=3).contains(&(end - i)).then_some(end)
}

/// "s01e05"
fn season_and_episode(t: &[char], i: usize) -> Option<usize> {
    let e = skip(t, season_number(t, i)?, |c| matches!(c, ' ' | '.' | '_' | '-'));
    if t.get(e) != Some(&'e') {
        return None;
    }
    let end = digits(t, e + 1);
    ((2..=4).contains(&(end - e)) && edge(t, end)).then_some(end)
}

/// "season 2" or "cour 2"
fn season_word(t: &[char], i: usize) -> Option<usize> {
    let word = ["season", "cour"].into_iter().find_map(|w| word_at(t, i, w))?;
    let start = skip(t, word, char::is_whitespace);
    let end = digits(t, start);
    (edge(t, i) && (1..=2).contains(&(end - start)) && edge(t, end)).then_some(end)
}

/// Where " - 05" at the end begins.
fn before_last_episode(t: &[char]) -> usize {
    (0..t.len())
        .find(|&i| {
            let dash = skip(t, i, char::is_whitespace);
            if !t.get(dash).is_some_and(|c| is_dash(*c)) {
                return false;
            }
            let mut at = skip(t, dash + 1, char::is_whitespace);
            if let Some(end) = ["episode", "ep"].into_iter().find_map(|w| word_at(t, at, w)) {
                at = skip(t, end, char::is_whitespace);
            }
            let mut end = digits(t, at);
            if !(1..=4).contains(&(end - at)) {
                return false;
            }
            if t.get(end) == Some(&'v') && digits(t, end + 1) > end + 1 {
                end = digits(t, end + 1);
            }
            skip(t, end, char::is_whitespace) == t.len()
        })
        .unwrap_or(t.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons() {
        for (title, want) in [
            ("SPY x FAMILY Season 2", Some(2)),
            ("Mushoku Tensei: Isekai Ittara Honki Dasu 2nd Season", Some(2)),
            ("Show Second Season Part 2", Some(2)),
            ("Show S3", Some(3)),
            ("Show Season 12", Some(12)),
            ("SPY x FAMILY Cour 2", None),
            ("The Final Season", None),
            ("Mob Psycho 100 II", None),
        ] {
            assert_eq!(season_said(title), want, "{title}");
        }
        assert_eq!(without_season("Show: Second Season - The End"), "show the end");
        assert_eq!(without_season("Show 2nd Season"), "show");
        for (title, name, want) in [
            ("Dr. STONE 2", "dr stone", Some(2)),
            ("Mushoku Tensei II: Isekai Part 2", "mushoku tensei", Some(2)),
            ("Date A Live V", "date a live", Some(5)),
            ("Mob Psycho 100", "mob psycho", None),
            ("SPY x FAMILY Part 2", "spy x family", None),
            ("Show Part II", "show", None),
            ("Ace of the Diamond act II", "ace of the diamond", None),
            ("Show", "show", None),
        ] {
            assert_eq!(season_number_after(title, name), want, "{title}");
        }
    }

    #[test]
    fn plain_titles() {
        for (title, want) in [
            ("Attack on Titan Season 3 Part 2", "attack on titan part 2"),
            ("Attack.on.Titan", "attack on titan"),
            ("Fruits Basket (2019)", "fruits basket"),
            (
                "Saekano: How to Raise a Boring Girlfriend ♭",
                "saekano how to raise a boring girlfriend",
            ),
            ("Mob Psycho 100 II", "mob psycho 100 ii"),
            ("Show S2 - 05v2", "show"),
            ("Show s01e05 [1080p]", "show"),
            ("Show - Episode 12", "show"),
            (
                "Re:ZERO -Starting Life in Another World-",
                "re zero starting life in another world",
            ),
            ("86 EIGHTY-SIX", "86 eighty six"),
            ("葬送のフリーレン", ""),
        ] {
            assert_eq!(plain(title), want, "{title}");
        }
    }
}
