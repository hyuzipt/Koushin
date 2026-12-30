//! The pictures on the pages. They only come from AniList.

use std::io;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::is_for_tests;
use crate::base64;
use crate::windows::http;

/// A picture or a song.
#[derive(Clone, Serialize, Deserialize)]
pub struct File {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(serialize_with = "to_text", deserialize_with = "from_text")]
    pub data: Vec<u8>,
}

fn to_text<S: Serializer>(data: &[u8], to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&base64::encode(data))
}

fn from_text<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(from)?;
    base64::decode(&text).ok_or_else(|| serde::de::Error::custom("not base64"))
}

pub fn allowed(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|rest| rest.split('/').next());
    let host = host.unwrap_or_default().to_lowercase();
    let plain = host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    plain && (host == "anilist.co" || host.ends_with(".anilist.co")) || is_for_tests(url)
}

/// `None` if there's no such picture.
pub fn download(url: &str) -> io::Result<Option<File>> {
    let data = http::download(url, allowed, 4 << 20)?;
    Ok(data.and_then(|data| {
        let kind = kind(&data)?.into();
        Some(File { kind, data })
    }))
}

fn kind(data: &[u8]) -> Option<&'static str> {
    const KINDS: [(&[u8], &str); 6] = [
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"BM", "image/bmp"),
        (b"\0\0\x01\0", "image/x-icon"),
    ];
    if data.starts_with(b"RIFF") && data.get(8..14) == Some(b"WEBPVP") {
        return Some("image/webp");
    }
    KINDS.iter().find(|(start, _)| data.starts_with(start)).map(|(_, kind)| *kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_from_anilist() {
        for (url, want) in [
            ("https://s4.anilist.co/file/a.jpg", true),
            ("https://anilist.co/a.jpg", true),
            ("https://S4.AniList.co/a.jpg", true),
            ("http://s4.anilist.co/a.jpg", false),
            ("https://evilanilist.co/a.jpg", false),
            ("https://anilist.co.evil.com/a.jpg", false),
            ("https://anilist.co@evil.com/a.jpg", false),
            ("https://evil.com/.anilist.co", false),
            ("https://evil.com?.anilist.co/", false),
            ("https://evil.com#.anilist.co/", false),
            ("", false),
        ] {
            assert_eq!(allowed(url), want, "{url}");
        }
    }

    #[test]
    fn kinds() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n..."), Some("image/png"));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(kind(b"<svg>"), None);
        assert_eq!(kind(b""), None);
    }

    #[test]
    fn as_text() {
        let file: File = serde_json::from_str(r#"{"type":"image/png","data":"AQID"}"#).unwrap();
        assert_eq!((&*file.kind, &*file.data), ("image/png", &[1, 2, 3][..]));
        assert_eq!(serde_json::to_string(&file).unwrap(), r#"{"type":"image/png","data":"AQID"}"#);
    }
}
