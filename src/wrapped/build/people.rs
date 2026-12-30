//! Who made the shows of the year, and whose voices are in them.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::entries::{plain, same_show, Seen};
use super::Builder;
use crate::stats::Theme;
use crate::wrapped::anilist::data::{AniList, Person};
use crate::wrapped::doc::{self, ANILIST};

/// Someone, and the shows they were in.
struct Part<'a> {
    who: &'a Person,
    shows: Vec<&'a Seen<'a>>,
}

/// The one in the most shows, or with the most time.
fn most<'a>(parts: HashMap<u32, Part<'a>>) -> Option<Part<'a>> {
    let all = parts.into_values().filter(|p| p.shows.len() >= 2);
    all.max_by(|a, b| {
        let shows = a.shows.len().cmp(&b.shows.len());
        shows
            .then(minutes(&a.shows).total_cmp(&minutes(&b.shows)))
            .then(b.who.id.cmp(&a.who.id))
    })
}

fn minutes(shows: &[&Seen]) -> f64 {
    shows.iter().map(|s| s.minutes).sum()
}

fn add<'a>(parts: &mut HashMap<u32, Part<'a>>, who: &'a Person, show: &'a Seen<'a>) -> bool {
    let part = parts.entry(who.id).or_insert(Part { who, shows: Vec::new() });
    let new = part.shows.last().is_none_or(|last| last.media.id != show.media.id);
    if new {
        part.shows.push(show);
    }
    new
}

struct Known<'a> {
    who: &'a Person,
    show: &'a Seen<'a>,
    voices: Vec<u32>,
}

impl<'a> Builder<'a> {
    // if rie takahashi isn't in here ur year was ass
    /// The studio and the voice that were in the most shows.
    pub fn people<'s>(&mut self, al: &'s AniList, anime: &'s [Seen<'a>])
    where
        'a: 's,
    {
        let list = self.ranked(anime);
        let mut studios = HashMap::<u32, (&str, Vec<&Seen>)>::new();
        for &s in &list {
            for e in s.media.studios.edges.iter() {
                if e.is_main && e.node.is_animation_studio {
                    let studio = studios.entry(e.node.id).or_insert((&e.node.name, Vec::new()));
                    studio.1.push(s);
                }
            }
        }
        let studio = studios.into_values().max_by(|(a, x), (b, y)| {
            let shows = x.len().cmp(&y.len());
            shows.then(minutes(x).total_cmp(&minutes(y))).then(b.cmp(a))
        });
        let studio = studio.filter(|(_, shows)| shows.len() >= 2).map(|(name, shows)| doc::Studio {
            name: name.into(),
            count: shows.len() as i64,
            media: self.shows(shows, 3),
        });

        let mut voices = HashMap::new();
        // Everyone they were, and whether that was a main character.
        let mut roles = HashMap::<u32, Vec<(bool, &Person, &Seen)>>::new();
        for &s in &list {
            for e in al.credits.get(&s.media.id).iter().flat_map(|c| c.characters.edges.iter()) {
                for voice in e.voice_actors.iter() {
                    if add(&mut voices, voice, s) {
                        let of = roles.entry(voice.id).or_default();
                        of.push((e.role == "MAIN", &e.node, s));
                    }
                }
            }
        }
        let voice = most(voices).map(|voice| {
            let mut roles = roles.remove(&voice.who.id).unwrap_or_default();
            roles.sort_by_key(|(main, ..)| !main);
            let characters = roles.into_iter().take(3).map(|(_, who, show)| self.character(who, show));
            let characters = characters.collect();
            doc::VoiceActor {
                name: voice.who.name.full.clone(),
                image: self.image(format!("p{}", voice.who.id), &voice.who.image.large),
                shows: voice.shows.len() as i64,
                characters,
            }
        });
        if studio.is_some() || voice.is_some() {
            self.doc.people = Some(doc::People {
                source: ANILIST,
                studio,
                voice_actor: voice,
            });
        }
    }

    fn character(&mut self, who: &Person, show: &Seen) -> doc::Character {
        doc::Character {
            name: who.name.full.clone(),
            image: self.image(format!("c{}", who.id), &who.image.large),
            media: self.show(show),
        }
    }

    /// The director and the composer of the most shows.
    pub fn crew<'s>(&mut self, al: &'s AniList, anime: &'s [Seen<'a>])
    where
        'a: 's,
    {
        let (mut directors, mut composers) = (HashMap::new(), HashMap::new());
        for s in self.ranked(anime) {
            for e in al.credits.get(&s.media.id).iter().flat_map(|c| c.staff.edges.iter()) {
                // "Director (eps 1-12)"
                let role = e.role.split('(').next().unwrap_or("").trim().to_lowercase();
                let parts = match &*role {
                    "director" | "chief director" | "series director" => &mut directors,
                    "music" | "music composer" => &mut composers,
                    _ => continue,
                };
                add(parts, &e.node, s);
            }
        }
        let mut credit = |parts| {
            most(parts).map(|part: Part| doc::Credit {
                name: part.who.name.full.clone(),
                image: self.photo('p', part.who.id, &part.who.image.large),
                shows: part.shows.len() as i64,
                media: self.shows(part.shows, 3),
            })
        };
        let (director, composer) = (credit(directors), credit(composers));
        if director.is_some() || composer.is_some() {
            self.doc.crew = Some(doc::Crew {
                source: ANILIST,
                director,
                composer,
            });
        }
    }

    /// A photo of the artist of an opening, if AniList has them with this
    /// opening or with the same name.
    pub fn artist(&mut self, show: u32, theme: &Theme) -> String {
        let staff = self.from.anilist.as_ref().and_then(|al| al.credits.get(&show));
        let (artist, slug) = (plain(&theme.artist), theme.slug.to_uppercase());
        let found = staff.iter().flat_map(|c| c.staff.edges.iter()).find(|e| {
            // "Theme Song Performance (OP1)"
            let role = e.role.to_uppercase();
            let name = plain(&e.node.name.full);
            let same = name == artist || name.len() >= 4 && artist.contains(&name);
            let by_name = same && !name.is_empty() && !artist.is_empty();
            let by_slug = !slug.is_empty() && role.replace(' ', "").contains(&format!("({slug})"));
            role.contains("THEME SONG") && !e.node.image.large.is_empty() && (by_slug || by_name)
        });
        found.map_or(String::new(), |e| self.photo('p', e.node.id, &e.node.image.large))
    }

    /// "Who else has this voice?" It asks about main characters, because those
    /// are the ones people remember.
    pub fn same_voice<'s>(&mut self, al: &'s AniList, anime: &'s [Seen<'a>])
    where
        'a: 's,
    {
        let mut heard = HashMap::new();
        let mut known = Vec::<Known>::new();
        let mut seen = HashSet::new();
        for s in self.ranked(anime) {
            for e in al.credits.get(&s.media.id).iter().flat_map(|c| c.characters.edges.iter()) {
                for voice in e.voice_actors.iter() {
                    add(&mut heard, voice, s);
                }
                let photo = &e.node.image.large;
                let shown = !photo.is_empty() && !photo.contains("default");
                // A character can be in more than one season.
                if e.role == "MAIN" && shown && !e.voice_actors.is_empty() && seen.insert(e.node.id) {
                    known.push(Known {
                        who: &e.node,
                        show: s,
                        voices: e.voice_actors.iter().map(|v| v.id).collect(),
                    });
                }
            }
        }
        // In the same order as for the voice that was heard the most.
        let mut voices: Vec<_> = heard.into_values().collect();
        voices.sort_by(|a, b| {
            let shows = b.shows.len().cmp(&a.shows.len());
            shows
                .then(minutes(&b.shows).total_cmp(&minutes(&a.shows)))
                .then(a.who.id.cmp(&b.who.id))
        });
        let game = voices.iter().find_map(|v| Some((v.who, question(&known, v.who.id)?)));
        let Some((actor, [clue, right, first, second])) = game else {
            return;
        };
        let clue = self.character(clue.who, clue.show);
        let answer = (self.window.year as usize + right.who.id as usize) % 3;
        let mut options: Vec<_> = [right, first, second].map(|k| self.character(k.who, k.show)).into();
        options.swap(0, answer);
        let most = self.doc.people.as_ref().and_then(|p| p.voice_actor.as_ref());
        self.doc.games.same_voice = Some(doc::SameVoice {
            most: most.is_some_and(|v| v.name == actor.name.full),
            actor: actor.name.full.clone(),
            image: self.photo('p', actor.id, &actor.image.large),
            clue,
            options,
            answer: answer as i64,
        });
    }
}

/// Two characters with this voice, and two others.
fn question<'k, 'a>(known: &'k [Known<'a>], voice: u32) -> Option<[&'k Known<'a>; 4]> {
    let theirs = known.iter().enumerate().filter(|(_, k)| k.voices.contains(&voice));
    let theirs: Vec<_> = theirs.collect();
    let mut pairs = Vec::new();
    for (n, &(i, a)) in theirs.iter().enumerate() {
        for &(j, b) in &theirs[n + 1..] {
            let different = a.show.media.id != b.show.media.id && a.who.name.full != b.who.name.full;
            if different && !same_show(a.show.media, b.show.media) {
                pairs.push((i + j, a, b));
            }
        }
    }
    // From the shows that were watched the most.
    let &(_, clue, right) = pairs.iter().min_by_key(|(place, ..)| *place)?;
    let mut others = known
        .iter()
        .filter(|k| !k.voices.contains(&voice) && [clue, right].iter().all(|o| o.show.media.id != k.show.media.id))
        .collect::<Vec<_>>();
    // The same gender, so it isn't too easy.
    others.sort_by_key(|k| Reverse(k.who.gender == right.who.gender));
    let first = *others.first()?;
    let second = others
        .iter()
        .find(|k| k.show.media.id != first.show.media.id && k.who.id != first.who.id)?;
    Some([clue, right, first, second])
}
