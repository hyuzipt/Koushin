//! Links from TorBox's API don't say what the file is called. TorBox does,
//! when it's asked where the link goes. It's only asked once for every file.
//!
//! The link has the user's key in it. It only goes to TorBox, and never into
//! the log.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{io, thread};

use serde::Deserialize;

use crate::episodes::is_video;
use crate::text::decode;
use crate::windows::http;
use crate::{config, log, mpv};

type Then = Box<dyn FnOnce() + Send>;

pub enum Name {
    /// It's not a link like this, or TorBox doesn't know.
    None,
    /// TorBox has to be asked, or hasn't answered yet.
    Unknown,
    Known(String),
}

struct Asked {
    link: String,
    /// `None` until TorBox has answered.
    answer: Option<Option<String>>,
    /// What has to wait for that.
    then: Vec<Then>,
}

static LAST: Mutex<Option<Asked>> = Mutex::new(None);

fn last() -> MutexGuard<'static, Option<Asked>> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn name(link: &str) -> Name {
    if question(link).is_none() {
        return Name::None;
    }
    let last = last();
    match last.as_ref().filter(|l| l.link == link).map(|l| &l.answer) {
        Some(Some(Some(name))) => Name::Known(name.clone()),
        Some(Some(None)) => Name::None,
        _ => Name::Unknown,
    }
}

/// Asks TorBox and then calls `then`, unless it was asked already.
pub fn ask(link: &str, then: impl FnOnce() + Send + 'static) {
    let Some(url) = question(link) else { return };
    let mut last = last();
    if last.as_ref().is_some_and(|l| l.link == link) {
        return;
    }
    *last = Some(Asked {
        link: link.into(),
        answer: None,
        then: vec![Box::new(then)],
    });
    drop(last);
    let link = link.to_string();
    thread::spawn(move || {
        let answer = ask_for(&url).unwrap_or_else(|e| {
            log::write(&format!("TorBox: {e}"));
            None
        });
        answered(&link, answer);
    });
}

fn answered(link: &str, answer: Option<String>) {
    let then = match last().as_mut().filter(|l| l.link == link) {
        Some(l) => {
            l.answer = Some(answer);
            std::mem::take(&mut l.then)
        }
        None => return, // something else is open by now
    };
    then.into_iter().for_each(|then| then());
}

/// Calls `then` once the name is known, which can be right now.
pub fn after(link: &str, then: impl FnOnce() + Send + 'static) {
    if let Some(l) = last().as_mut().filter(|l| l.link == link && l.answer.is_none()) {
        l.then.push(Box::new(then));
        return;
    }
    then();
}

/// mpv closed.
pub fn forget() {
    *last() = None;
}

/// The address to ask, if this is a link without a name.
fn question(link: &str) -> Option<String> {
    let site = config::torbox_url();
    let (path, query) = link.strip_prefix(&site)?.split_once('?')?;
    if !path.starts_with("/v1/api/") || !path.ends_with("/requestdl") || mpv::named(query).is_some() {
        return None;
    }
    let ours = |part: &&str| !["redirect", "append_name"].contains(&part.split('=').next().unwrap_or_default());
    let query: Vec<&str> = query.split('&').filter(ours).collect();
    Some(format!("{site}{path}?{}&redirect=false&append_name=true", query.join("&")))
}

fn ask_for(url: &str) -> io::Result<Option<String>> {
    #[derive(Deserialize)]
    struct Answer {
        data: Option<String>,
    }
    let answer = http::get_here(url, &[("Accept", "application/json")], 64 << 10)?;
    if let Some(link) = answer.header("Location") {
        return Ok(name_in(link));
    }
    if answer.status != 200 {
        return Err(io::Error::other(format!("the site answered {}", answer.status)));
    }
    // The error isn't shown, because it could have a part of the link in it.
    let answer: Answer = serde_json::from_slice(&answer.body).map_err(|_| io::Error::other("not the right answer"))?;
    Ok(answer.data.as_deref().and_then(name_in))
}

/// The name of the file in the link to download it.
fn name_in(link: &str) -> Option<String> {
    let (path, query) = link.split_once('?').unwrap_or((link, ""));
    let end = || path.rsplit('/').next().map(decode).filter(|n| is_video(n));
    let name = mpv::named(query).or_else(end)?;
    // Without the folder of the torrent.
    let name = name.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then(|| name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked() {
        let api = "https://api.torbox.app/v1/api";
        assert_eq!(
            question(&format!(
                "{api}/torrents/requestdl?token=a&torrent_id=1&file_id=2&redirect=true"
            ))
            .as_deref(),
            Some(
                "https://api.torbox.app/v1/api/torrents/requestdl?token=a&torrent_id=1&file_id=2&redirect=false&append_name=true"
            )
        );
        assert!(question(&format!("{api}/usenet/requestdl?token=a&append_name=false")).is_some());
        for other in [
            &format!("{api}/torrents/requestdl?token=a&filename=Show.S01E05.mkv"),
            &format!("{api}/torrents/mylist?token=a"),
            "https://api.torbox.app.example.com/v1/api/torrents/requestdl?token=a",
            "https://example.com/v1/api/torrents/requestdl?token=a",
            "D:\\requestdl",
        ] {
            assert_eq!(question(other), None, "{other}");
        }
    }

    #[test]
    fn names() {
        for (link, want) in [
            (
                "https://cdn.example.com/82b5?token=a&filename=Some%20Movie%20(2020).mkv",
                Some("Some Movie (2020).mkv"),
            ),
            (
                "https://cdn.example.com/82b5?filename=Show%20S1%2FShow%20-%2005.mkv",
                Some("Show - 05.mkv"),
            ),
            ("https://cdn.example.com/a/Show%20-%2005.mkv?token=a", Some("Show - 05.mkv")),
            ("https://cdn.example.com/82b584e3?token=a", None),
            ("", None),
        ] {
            assert_eq!(name_in(link).as_deref(), want, "{link}");
        }
    }
}
