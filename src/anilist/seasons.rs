//! Which season comes after which, to find episodes that are counted on over
//! several seasons: episode 25 of a show with 24 episodes is the first one of
//! season 2.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;

use super::media::{is_series, Anime, Date, Media, FIELDS};
use super::{again, ask, Error};

// "season 2 part 2" just put it all in the same entry bro wtf is wrong with u
#[derive(Default)]
pub struct Seasons {
    known: HashMap<u32, Season>,
}

#[derive(Clone)]
struct Season {
    anime: Anime,
    before: Option<u32>,
    after: Option<u32>,
    at: Instant,
}

/// The longest chain that makes sense, with movies and OVAs in between.
const MOST: usize = 30;

impl Seasons {
    /// Finds the season and the number in it for episode `n`, when `anime`
    /// doesn't have that many. `None` if it doesn't fit anywhere.
    pub fn count_on(&mut self, anime: &Anime, n: u32) -> Result<Option<(Anime, u32)>, Error> {
        let start = self.get(anime.id)?;
        let mut left = n;
        // The second half of this season is out, so it's about that one.
        let goes_on = match start.after {
            Some(id) => Some(self.get(id)?.anime).is_some_and(|a| a.started && a.is_later_part()),
            None => false,
        };
        if !goes_on {
            match self.before(&start)? {
                None => return Ok(None),
                Some(before) if before < n => left = n - before,
                Some(_) => {}
            }
        }
        let mut season = start;
        for _ in 0..MOST {
            let a = &season.anime;
            if a.is_series() {
                // It can't be an episode that doesn't exist yet. One more is
                // fine, because some are out before they're on TV.
                if !a.started {
                    return Ok(None);
                }
                match a.episodes {
                    Some(total) if left > total => left -= total,
                    _ if a.next.is_some_and(|next| left > next) => return Ok(None),
                    _ => return Ok(Some((season.anime, left))),
                }
            }
            match season.after {
                Some(id) => season = self.get(id)?,
                None => break,
            }
        }
        Ok(None)
    }

    /// How many episodes there are in all seasons before this one. `None` if
    /// that's not known.
    fn before(&mut self, season: &Season) -> Result<Option<u32>, Error> {
        let mut sum = 0;
        let mut id = season.before;
        for _ in 0..MOST {
            let Some(season) = id.map(|id| self.get(id)).transpose()? else {
                return Ok(Some(sum));
            };
            if season.anime.is_series() {
                let Some(episodes) = season.anime.episodes else {
                    return Ok(None);
                };
                sum += episodes;
            }
            id = season.before;
        }
        Ok(None)
    }

    fn get(&mut self, id: u32) -> Result<Season, Error> {
        const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
        if let Some(s) = self.known.get(&id).filter(|s| s.at.elapsed() < FRESH) {
            return Ok(s.clone());
        }
        // The ones next to it come along, which halves the number of requests.
        let edges = "relations { edges { relationType(version: 2) node";
        let query = format!(
            "query($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} {edges} {{ type {FIELDS} \
             {edges} {{ id type format startDate {{ year month }} }} }} }} }} }} }} }} }}"
        );
        let found: Found = again(|| ask(None, &query, json!({"id": id})))?;
        let at = Instant::now();
        for e in &found.media.relations.edges {
            if e.is_season() {
                let near = Season::new(e.node.media.anime(), &e.node.relations.edges, at);
                self.known.insert(near.anime.id, near);
            }
        }
        let season = Season::new(found.media.media.anime(), &found.media.relations.edges, at);
        self.known.insert(id, season.clone());
        Ok(season)
    }
}

impl Season {
    fn new<N: Node>(anime: Anime, edges: &[Edge<N>], at: Instant) -> Season {
        // Series before movies, and the ones that are closest in time.
        let find = |kind: &str| {
            let mut all: Vec<_> = edges.iter().filter(|e| e.kind == kind && e.node.info().1).collect();
            all.sort_by_key(|e| {
                let (_, _, format, date) = e.node.info();
                let (year, month) = date.order();
                let time = i64::from(year) * 12 + i64::from(month);
                (
                    !is_series(format),
                    format != "TV",
                    if kind == "PREQUEL" { -time } else { time },
                )
            });
            all.first().map(|e| e.node.info().0)
        };
        Season {
            anime,
            before: find("PREQUEL"),
            after: find("SEQUEL"),
            at,
        }
    }
}

#[derive(Deserialize)]
struct Found {
    #[serde(rename = "Media")]
    media: WithRelations<Near>,
}

#[derive(Deserialize)]
struct WithRelations<N> {
    #[serde(flatten)]
    media: Media,
    relations: Relations<N>,
}

#[derive(Deserialize)]
struct Relations<N> {
    edges: Vec<Edge<N>>,
}

#[derive(Deserialize)]
struct Edge<N> {
    #[serde(rename = "relationType")]
    kind: String,
    node: N,
}

impl Edge<Near> {
    fn is_season(&self) -> bool {
        matches!(self.kind.as_str(), "PREQUEL" | "SEQUEL") && self.node.info().1
    }
}

/// An anime right next to the one that was asked for.
#[derive(Deserialize)]
struct Near {
    r#type: String,
    #[serde(flatten)]
    media: Media,
    relations: Relations<Far>,
}

/// One more step away. Only enough to choose the right one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Far {
    id: u32,
    r#type: String,
    format: Option<String>,
    start_date: Option<Date>,
}

trait Node {
    /// The id, whether it's an anime, the format, and when it started.
    fn info(&self) -> (u32, bool, &str, Date);
}

impl Node for Near {
    fn info(&self) -> (u32, bool, &str, Date) {
        let format = self.media.format.as_deref().unwrap_or_default();
        (self.media.id(), self.r#type == "ANIME", format, self.media.start())
    }
}

impl Node for Far {
    fn info(&self) -> (u32, bool, &str, Date) {
        let format = self.format.as_deref().unwrap_or_default();
        (self.id, self.r#type == "ANIME", format, self.start_date.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain of seasons: the format, episodes and next episode to air.
    /// Their ids are 1, 2, 3, ...
    fn chain(list: &[(&str, &str, Option<u32>, Option<u32>)]) -> Seasons {
        let mut seasons = Seasons::default();
        for (i, (title, format, episodes, next)) in list.iter().enumerate() {
            let id = i as u32 + 1;
            let anime = Anime {
                id,
                title: title.to_string(),
                format: format.to_string(),
                episodes: *episodes,
                next: next.filter(|n| *n > 0),
                started: *next != Some(0),
                ..Anime::default()
            };
            let before = (id > 1).then(|| id - 1);
            let after = (i + 1 < list.len()).then_some(id + 1);
            let at = Instant::now();
            seasons.known.insert(
                id,
                Season {
                    anime,
                    before,
                    after,
                    at,
                },
            );
        }
        seasons
    }

    /// The season and number of episode `n`, counted from season `id`.
    fn count(seasons: &mut Seasons, id: u32, n: u32) -> Option<(u32, u32)> {
        let anime = seasons.known[&id].anime.clone();
        let found = seasons.count_on(&anime, n).unwrap_or_else(|e| panic!("{e}"));
        found.map(|(a, n)| (a.id, n))
    }

    #[test]
    fn seasons_go_on() {
        let mut s = chain(&[
            ("A", "TV", Some(24), None),
            ("A 0", "MOVIE", Some(1), None),
            ("A 2nd Season", "TV", Some(23), None),
            ("A Season 3", "TV", Some(12), None),
            ("A Season 4", "TV", None, Some(0)), // not out yet
        ]);
        assert_eq!(count(&mut s, 1, 25), Some((3, 1)));
        assert_eq!(count(&mut s, 1, 47), Some((3, 23)));
        assert_eq!(count(&mut s, 1, 48), Some((4, 1)));
        assert_eq!(count(&mut s, 1, 60), None);
        // The season is in the name too: "A S2 - 25"
        assert_eq!(count(&mut s, 3, 25), Some((3, 1)));
        assert_eq!(count(&mut s, 3, 48), Some((4, 1)));
        assert_eq!(count(&mut s, 4, 59), Some((4, 12)));
    }

    #[test]
    fn half_a_season() {
        let mut s = chain(&[
            ("B", "TV", Some(12), None),
            ("B Season 2", "TV", Some(12), None),
            ("B Season 2 Part 2", "TV", Some(12), None),
        ]);
        assert_eq!(count(&mut s, 2, 13), Some((3, 1)));
        assert_eq!(count(&mut s, 1, 25), Some((3, 1)));
        // The second half has no episodes yet, so this one counts on.
        let mut s = chain(&[
            ("B", "TV", Some(12), None),
            ("B Season 2", "TV", Some(12), None),
            ("B Season 2 Part 2", "TV", Some(12), Some(0)),
        ]);
        assert_eq!(count(&mut s, 2, 13), Some((2, 1)));
    }

    #[test]
    fn still_airing() {
        // Three episodes of season 2 are out.
        let mut s = chain(&[("C", "TV", Some(12), None), ("C Season 2", "TV", Some(24), Some(4))]);
        assert_eq!(count(&mut s, 2, 14), Some((2, 2)));
        assert_eq!(count(&mut s, 1, 15), Some((2, 3)));
        assert_eq!(count(&mut s, 1, 16), Some((2, 4))); // a bit early
        assert_eq!(count(&mut s, 1, 17), None);
        // Without a known end
        let mut s = chain(&[("C", "TV", Some(12), None), ("C Season 2", "TV", None, Some(4))]);
        assert_eq!(count(&mut s, 1, 14), Some((2, 2)));
        assert_eq!(count(&mut s, 1, 90), None);
    }

    #[test]
    fn unknown_length_before() {
        let mut s = chain(&[("D", "TV", None, None), ("D Season 2", "TV", Some(12), None)]);
        assert_eq!(count(&mut s, 2, 13), None);
    }
}
