//! Asks a Suwayomi server what was read last.

use serde::Deserialize;
use serde_json::json;

use crate::config;
use crate::windows::http;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub chapter_number: f64,
    /// Seconds since 1970, as text. It changes with every page.
    pub last_read_at: String,
    pub manga: Manga,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manga {
    pub id: i64,
    pub title: String,
    pub status: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    chapters: Chapters,
}

#[derive(Deserialize)]
struct Chapters {
    nodes: Vec<Chapter>,
}

/// quick check before the real request
pub fn is_open() -> bool {
    http::answers(&config::suwayomi_url())
}

/// `None` if nothing was ever read.
pub fn last_read() -> Result<Option<Chapter>, String> {
    let query = "query { chapters(orderBy: LAST_READ_AT, orderByType: DESC, first: 1, \
        filter: { lastReadAt: { greaterThan: \"0\" } }) \
        { nodes { chapterNumber lastReadAt manga { id title status } } } }";
    let url = config::suwayomi_url() + "/api/graphql";
    let body = json!({"query": query}).to_string();
    let answer = http::post_json(&url, body.as_bytes(), &[]).map_err(|e| e.to_string())?;
    if answer.status != 200 {
        return Err(format!("it answered {}", answer.status));
    }
    let answer: Answer = serde_json::from_slice(&answer.body).map_err(|e| e.to_string())?;
    let data = answer.data.ok_or("it didn't understand the question")?;
    Ok(data.chapters.nodes.into_iter().next())
}
