//! What Wrapped asks AniList for. A normal year takes about 50 questions.

use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;

use super::data::*;
use super::{Asker, Problem};
use crate::log;

const MEDIA: &str =
    "id title { romaji english native } coverImage { large color } format episodes chapters duration season seasonYear \
    startDate { year } genres popularity meanScore isAdult studios { edges { isMain node { id name isAnimationStudio \
    } } }";

const VIEWER: &str =
    "query { Viewer { id name avatar { large } createdAt options { displayAdultContent disabledListActivity { type \
    disabled } } mediaListOptions { scoreFormat } statistics { anime { minutesWatched genres(limit: 25, sort: \
    COUNT_DESC) { genre count minutesWatched } startYears(limit: 60) { startYear count minutesWatched } } manga { \
    startYears(limit: 60) { startYear chaptersRead } } } } }";

/// A public account, for a preview.
#[cfg(not(feature = "release"))]
const USER: &str =
    "query($name: String) { User(name: $name) { id name avatar { large } createdAt mediaListOptions { scoreFormat } \
    statistics { anime { minutesWatched genres(limit: 25, sort: COUNT_DESC) { genre count minutesWatched } \
    startYears(limit: 60) { startYear count minutesWatched } } manga { startYears(limit: 60) { startYear \
    chaptersRead } } } } }";

/// `MEDIA` goes in the place of "$MEDIA".
const LIST: &str =
    "query($u: Int, $t: MediaType) { MediaListCollection(userId: $u, type: $t, forceSingleCompletedList: true) { lists { \
    entries { id status score(format: POINT_100) s10d: score(format: POINT_10_DECIMAL) s10: score(format: POINT_10) \
    s5: score(format: POINT_5) s3: score(format: POINT_3) progress repeat private startedAt { year month day } \
    completedAt { year month day } createdAt updatedAt media { $MEDIA } } } } }";

const ACTIVITY: &str = "query($u: Int, $p: Int, $from: Int, $to: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage } \
    activities(userId: $u, type_in: [ANIME_LIST, MANGA_LIST], createdAt_greater: $from, createdAt_lesser: $to, sort: \
    ID) { ... on ListActivity { id type status progress createdAt media { id } } } } }";

const CREDITS: &str =
    "query($ids: [Int]) { Page(perPage: 50) { media(id_in: $ids) { id characters(sort: [ROLE, RELEVANCE, ID], perPage: \
    10) { edges { role node { id name { full } gender image { large } } voiceActors(language: JAPANESE, sort: \
    [RELEVANCE, ID]) { id name { full } image { large } } } } staff(sort: [RELEVANCE, ID], perPage: 25) { edges { \
    role node { id name { full } image { large } } } } } } }";

const DETAILS: &str =
    "query($ids: [Int]) { Page(perPage: 50) { media(id_in: $ids) { id tags { name rank category isGeneralSpoiler \
    isMediaSpoiler isAdult } stats { statusDistribution { status amount } } } } }";

const AIRING: &str =
    "query($ids: [Int], $p: Int, $from: Int, $to: Int) { Page(page: $p, perPage: 50) { pageInfo { hasNextPage } \
    airingSchedules(mediaId_in: $ids, airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) { episode airingAt \
    mediaId } } }";

const SHOWS: &str = "query($ids: [Int]) { Page(perPage: 50) { media(id_in: $ids) { $MEDIA } } }";

/// AniList gives at most this many of something.
const PAGE: usize = 50;
/// And at most this many pages.
const DEEPEST: u32 = 100;

data! {
    ViewerAnswer {
        #[serde(rename = "Viewer", alias = "User")]
        viewer: Viewer,
    }

    ListAnswer {
        #[serde(rename = "MediaListCollection")]
        all: Lists,
    }

    Lists {
        lists: List<OneList>,
    }

    OneList {
        entries: List<Entry>,
    }

    PageInfo {
        has_next_page: bool,
    }

    ActivityPage {
        page_info: PageInfo,
        activities: List<Activity>,
    }

    AiringPage {
        page_info: PageInfo,
        airing_schedules: List<Aired>,
    }

    Aired {
        episode: i64,
        airing_at: i64,
        media_id: u32,
    }
}

#[derive(Deserialize)]
struct PageAnswer<T> {
    #[serde(rename = "Page")]
    page: T,
}

#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
struct MediaPage<T> {
    media: List<T>,
}

/// Whose lists it is about.
pub enum Who<'a> {
    Me {
        token: &'a str,
        id: u32,
    },
    #[cfg(not(feature = "release"))]
    Someone(&'a str),
}

impl Who<'_> {
    fn token(&self) -> Option<&str> {
        match self {
            Who::Me { token, .. } => Some(token),
            #[cfg(not(feature = "release"))]
            Who::Someone(_) => None,
        }
    }
}

/// The account, the lists and what happened between two moments (in seconds
/// since 1970).
pub fn lists(ask: &mut Asker, who: &Who, from: i64, to: i64) -> Result<AniList, Problem> {
    let token = who.token();
    let answer: Result<ViewerAnswer, _> = match who {
        Who::Me { .. } => ask.ask(token, VIEWER, json!({})),
        #[cfg(not(feature = "release"))]
        Who::Someone(name) => ask.ask(None, USER, json!({ "name": name })),
    };
    let viewer = answer.map_err(|e| e.about("account"))?.viewer;
    let id = match who {
        Who::Me { id, .. } => *id,
        #[cfg(not(feature = "release"))]
        Who::Someone(_) => viewer.id,
    };
    if viewer.id == 0 {
        return Err(Problem::Other("account: AniList didn't say who it is".into()));
    }
    let mut list = |kind| {
        let query = LIST.replace("$MEDIA", MEDIA);
        ask.ask(token, &query, json!({"u": id, "t": kind})).map(entries)
    };
    let anime = list("ANIME").map_err(|e| e.about("anime list"))?;
    let manga = list("MANGA").map_err(|e| e.about("manga list"))?;
    let activities = activities(ask, token, id, from, to).map_err(|e| e.about("activities"))?;
    Ok(AniList {
        viewer,
        anime,
        manga,
        activities,
        ..AniList::default()
    })
}

/// Something can be on more than one list.
fn entries(answer: ListAnswer) -> Vec<Entry> {
    let mut known = HashSet::new();
    let all = answer.all.lists.0.into_iter().flat_map(|l| l.entries.0);
    all.filter(|e| e.id != 0 && known.insert(e.id)).collect()
}

/// After the last page there is, it starts again from the last one.
pub(super) fn activities(ask: &mut Asker, token: Option<&str>, user: u32, from: i64, to: i64) -> Result<Vec<Activity>, Problem> {
    let mut all = Vec::<Activity>::new();
    let mut known = HashSet::new();
    let (mut page, mut from) = (1, from);
    loop {
        let variables = json!({"u": user, "p": page, "from": from, "to": to});
        let PageAnswer { page: answer }: PageAnswer<ActivityPage> = ask.ask(token, ACTIVITY, variables)?;
        let before = all.len();
        let new = answer.activities.0.into_iter().filter(|a| a.id != 0 && known.insert(a.id));
        all.extend(new);
        if !answer.page_info.has_next_page || all.len() == before && page == 1 {
            return Ok(all);
        }
        page += 1;
        if page > DEEPEST {
            page = 1;
            from = all.last().map_or(from, |a| a.created_at - 1);
        }
    }
}

/// Asks about any number of shows.
fn media<T: DeserializeOwned>(ask: &mut Asker, token: Option<&str>, query: &str, ids: &[u32]) -> Result<Vec<T>, Problem> {
    let mut all = Vec::new();
    for ids in ids.chunks(PAGE) {
        let answer: PageAnswer<MediaPage<T>> = ask.ask(token, query, json!({ "ids": ids }))?;
        all.extend(answer.page.media.0);
    }
    Ok(all)
}

/// Who made these shows, their tags, and when they aired. If AniList doesn't
/// want to answer the last two, their pages are left out.
pub fn more(
    ask: &mut Asker,
    who: Option<&Who>,
    about: &mut AniList,
    ids: &[u32],
    aired: &[u32],
    from: i64,
    to: i64,
) -> Result<(), Problem> {
    let token = who.and_then(Who::token);
    let credits = media(ask, token, CREDITS, ids).map_err(|e| e.about("credits"))?;
    about.credits = credits.into_iter().map(|c: Credits| (c.id, c)).collect();
    let details = optional("details", media(ask, None, DETAILS, ids))?;
    about.details = details.into_iter().map(|d: Details| (d.id, d)).collect();
    about.airing = optional("airing times", airing(ask, aired, from, to))?;
    Ok(())
}

fn optional<T: Default>(what: &str, answer: Result<T, Problem>) -> Result<T, Problem> {
    match answer {
        Err(Problem::Refused(e)) => {
            log::write(&format!("wrapped: {what}: {e}"));
            Ok(T::default())
        }
        other => other.map_err(|e| e.about(what)),
    }
}

fn airing(ask: &mut Asker, ids: &[u32], from: i64, to: i64) -> Result<HashMap<u32, HashMap<i64, i64>>, Problem> {
    let mut all = HashMap::<_, HashMap<_, _>>::new();
    if ids.is_empty() {
        return Ok(all);
    }
    for page in 1..=12 {
        let variables = json!({"ids": ids, "p": page, "from": from, "to": to});
        let PageAnswer { page: answer }: PageAnswer<AiringPage> = ask.ask(None, AIRING, variables)?;
        for a in answer.airing_schedules.iter() {
            all.entry(a.media_id).or_default().insert(a.episode, a.airing_at);
        }
        if !answer.page_info.has_next_page {
            break;
        }
    }
    Ok(all)
}

/// Titles and covers of shows that aren't on the list. Only the ids are sent.
pub fn shows(ask: &mut Asker, ids: &[u32]) -> Result<HashMap<u32, Media>, Problem> {
    let query = SHOWS.replace("$MEDIA", MEDIA);
    let all: Vec<Media> = media(ask, None, &query, ids).map_err(|e| e.about("titles"))?;
    Ok(all.into_iter().map(|m| (m.id, m)).collect())
}
