//! Releases that start at episode 0. They're remembered in
//! `zero_based_releases.json`, because someone who streams or deletes
//! episode 0 still watches the rest.

use std::collections::BTreeSet;
use std::fs;
use std::sync::{LazyLock, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::text::{digits, edge, is_dash, skip, tidy, word_at};
use crate::{files, log};

const NAME: &str = "zero_based_releases.json";

/// Don't rename, old files use this name.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    /// Names with "__" where the episode was.
    #[serde(default)]
    sigs: BTreeSet<String>,
}

static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(|| {
    let text = fs::read(files::path(NAME)).unwrap_or_default();
    Mutex::new(serde_json::from_slice(&text).unwrap_or_default())
});

// who the fuck starts counting at 0
/// Whether this file is from a release with an episode 0. `others` are the
/// names of the files next to it.
pub fn has_episode_0(name: &str, others: &[String]) -> bool {
    let Some((release, episode)) = release(name) else {
        return false;
    };
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if known.sigs.contains(&release) {
        return true;
    }
    let is_first = |n: &String| self::release(n).is_some_and(|(r, e)| e == 0 && r == release);
    if episode != 0 && !others.iter().any(is_first) {
        return false;
    }
    known.sigs.insert(release);
    let saved = serde_json::to_vec_pretty(&*known).map_err(Into::into);
    if let Err(e) = saved.and_then(|text| files::write(NAME, &text)) {
        log::write(&format!("episode 0: couldn't be saved: {e}"));
    }
    true
}

/// Where a number begins and ends.
type Place = (usize, usize);
/// Looks for a number that belongs to what begins at a character.
type Find = fn(&[char], usize) -> Option<Place>;
type Check = fn(u32) -> bool;

/// The name with "__" instead of the episode, which is the same for the whole
/// release, and the episode.
fn release(name: &str) -> Option<(String, u32)> {
    let name = name.trim().to_lowercase();
    let name = name.rsplit_once('.').map_or(name.as_str(), |(n, _)| n);
    let t: Vec<char> = without_checksum(name.trim()).trim().chars().collect();
    let all = |find: Find| (0..t.len()).filter_map(|i| find(&t, i)).collect::<Vec<_>>();
    let number = |(from, to): Place| t[from..to].iter().collect::<String>().parse::<u32>().ok();

    // From the clearest way to write it to the vaguest
    let found = all(season_episode);
    if let Some(first) = found.first() {
        let episode = number(*first)?;
        return Some((hide(&t, &found), episode));
    }
    let short = |n: u32| n < 1000 && real(n);
    let ways: [(Vec<Place>, Check); 4] = [
        (all(e_number).into_iter().take(1).collect(), short),
        (all(episode_word), real),
        (all(dash), short),
        (all(last_number).into_iter().take(1).collect(), short),
    ];
    for (found, good) in ways {
        for at in found {
            if let Some(n) = number(at).filter(|n| good(*n)) {
                return Some((hide(&t, &[at]), n));
            }
        }
    }
    None
}

/// Not a year, a resolution or a codec.
fn real(n: u32) -> bool {
    !(1900..=2099).contains(&n) && !matches!(n, 2160 | 1440 | 1080 | 720 | 576 | 480 | 4320 | 264 | 265)
}

fn hide(t: &[char], numbers: &[Place]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (from, to) in numbers {
        out.extend(&t[at..*from]);
        out += "__";
        at = *to;
    }
    out.extend(&t[at..]);
    tidy(&out)
}

/// Without the "[1A2B3C4D]" at the end.
fn without_checksum(name: &str) -> &str {
    let inside = name.strip_suffix(']').and_then(|n| n.rsplit_once('['));
    match inside {
        Some((rest, sum)) if sum.len() >= 6 && sum.bytes().all(|b| b.is_ascii_hexdigit()) => rest,
        _ => name,
    }
}

/// `most` digits or fewer, and the end of the word.
fn number_at(t: &[char], i: usize, most: usize) -> Option<Place> {
    let end = digits(t, i);
    ((1..=most).contains(&(end - i)) && edge(t, end)).then_some((i, end))
}

/// The number of "s01e05"
fn season_episode(t: &[char], i: usize) -> Option<Place> {
    let start = word_at(t, i, "s").filter(|_| edge(t, i))?;
    let end = digits(t, start);
    let e = skip(t, end, |c| matches!(c, ' ' | '.' | '_' | '-'));
    ((1..=2).contains(&(end - start))).then_some(())?;
    number_at(t, word_at(t, e, "e")?, 3)
}

/// The number of "e05"
fn e_number(t: &[char], i: usize) -> Option<Place> {
    number_at(t, word_at(t, i, "e").filter(|_| edge(t, i))?, 3)
}

/// The number of "Episode 05"
fn episode_word(t: &[char], i: usize) -> Option<Place> {
    if !edge(t, i) {
        return None;
    }
    ["episode", "eps", "ep"].into_iter().find_map(|w| {
        let start = skip(t, word_at(t, i, w)?, |c| c.is_whitespace() || matches!(c, '-' | '_' | '.'));
        number_at(t, start, 4)
    })
}

/// The number of " - 05v2"
fn dash(t: &[char], i: usize) -> Option<Place> {
    let first = i == 0 || t[i - 1].is_whitespace();
    if !first || !is_dash(t[i]) {
        return None;
    }
    let start = skip(t, i + 1, char::is_whitespace);
    let end = digits(t, start);
    ((1..=3).contains(&(end - start)) && edge(t, version(t, end))).then_some((start, end))
}

/// The number of "Show 05v2" at the end
fn last_number(t: &[char], i: usize) -> Option<Place> {
    let first = i == 0 || t[i - 1].is_whitespace() || matches!(t[i - 1], '.' | '_' | '-');
    let end = digits(t, i);
    let last = skip(t, version(t, end), char::is_whitespace) == t.len();
    (first && (1..=3).contains(&(end - i)) && last).then_some((i, end))
}

/// Where "v2" ends, if it's there.
fn version(t: &[char], i: usize) -> usize {
    match word_at(t, i, "v").map(|v| (v, digits(t, v))) {
        Some((v, end)) if end > v => end,
        _ => i,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_without_the_episode() {
        for (name, want, episode) in [
            ("[Kumo] Show - 00 (1080p) [1A2B3C4D].mkv", "[kumo] show - __ (1080p)", 0),
            ("Show.S01E05.1080p.WEB.mkv", "show.s01e__.1080p.web", 5),
            ("Show - 05v2 [1080p].mkv", "show - __v2 [1080p]", 5),
            ("Show Episode 12 1080p.mkv", "show episode __ 1080p", 12),
            ("Show E03.mkv", "show e__", 3),
            ("Show 07.mkv", "show __", 7),
        ] {
            assert_eq!(release(name), Some((want.into(), episode)), "{name}");
        }
        for none in ["Some Movie (2019).mkv", "Show 1080.mkv", ""] {
            assert_eq!(release(none), None, "{none}");
        }
    }
}
