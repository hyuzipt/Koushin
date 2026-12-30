//! The newest version on GitHub.

use serde::Deserialize;

use crate::windows::{http, sha256};
use crate::{config, log};

/// koushin is like 3 MB, if it's ever this big something went very wrong
const MAX_SIZE: usize = 200 << 20;

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    assets: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: usize,
    /// "sha256:..."
    digest: Option<String>,
}

pub struct Release {
    pub version: String,
    exe: File,
}

pub fn latest() -> Result<Release, String> {
    let answer = http::get(&config::updates_url(), &[], 4 << 20).map_err(|e| e.to_string())?;
    if answer.status != 200 {
        return Err(format!("GitHub answered {}", answer.status));
    }
    let Answer { tag_name, mut assets } = serde_json::from_slice(&answer.body).map_err(|e| e.to_string())?;
    let version = plain(&tag_name).to_string();
    if version.is_empty() {
        return Err("the latest release has no version".into());
    }
    let koushin = assets.iter().position(|f| f.name.eq_ignore_ascii_case("Koushin.exe"));
    let exe = koushin.or_else(|| assets.iter().position(|f| f.name.to_lowercase().ends_with(".exe")));
    let exe = exe
        .map(|i| assets.swap_remove(i))
        .ok_or("the latest release has no .exe file")?;
    Ok(Release { version, exe })
}

impl Release {
    /// Gives back the new exe, but only if it's exactly what GitHub has.
    pub fn download(&self) -> Result<Vec<u8>, String> {
        if self.exe.size > MAX_SIZE {
            return Err(format!("the update is unexpectedly large ({} bytes)", self.exe.size));
        }
        let answer = http::get(&self.exe.browser_download_url, &[], MAX_SIZE).map_err(|e| format!("download failed: {e}"))?;
        if answer.status != 200 {
            return Err(format!("download failed: the answer was {}", answer.status));
        }
        self.exe.check(&answer.body)?;
        Ok(answer.body)
    }
}

impl File {
    fn check(&self, content: &[u8]) -> Result<(), String> {
        if self.size > 0 && content.len() != self.size {
            return Err(format!("download incomplete ({} of {} bytes)", content.len(), self.size));
        }
        match self.digest.as_deref().and_then(|d| d.split_once(':')) {
            Some((kind, sum)) if kind.eq_ignore_ascii_case("sha256") => {
                if !sum.eq_ignore_ascii_case(&sha256(content)) {
                    return Err("the downloaded file doesn't match the release checksum".into());
                }
            }
            _ => log::write("update: the release has no SHA-256 checksum, so only the size was checked"),
        }
        if !content.starts_with(b"MZ") {
            return Err("the downloaded file isn't a Windows program".into());
        }
        Ok(())
    }
}

/// "v0.4.0" is version 0.4.0.
fn plain(version: &str) -> &str {
    let version = version.trim();
    version.strip_prefix('v').unwrap_or(version)
}

/// Whether `latest` is a higher version: 0.10.0 is newer than 0.9.3. What
/// comes after the numbers ("-beta") doesn't count.
pub fn is_newer(current: &str, latest: &str) -> bool {
    let numbers = |version: &str| -> Option<Vec<u32>> {
        let version = plain(version).split(['-', '+', ' ']).next()?;
        let mut numbers: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        while numbers.last() == Some(&0) {
            numbers.pop(); // 0.4 is the same as 0.4.0
        }
        Some(numbers)
    };
    match (numbers(current), numbers(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => plain(current) != plain(latest),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer() {
        for (current, latest) in [("0.9.3", "0.10.0"), ("0.5.0", "v0.5.1"), ("0.5", "0.5.0.1"), ("0.5.0", "1")] {
            assert!(is_newer(current, latest), "{current} {latest}");
            assert!(!is_newer(latest, current), "{latest} {current}");
        }
        for (current, latest) in [("0.5.0", "v0.5.0"), ("0.5.0", "0.5"), ("0.5.0", "v0.5.0-beta"), ("a", "va")] {
            assert!(!is_newer(current, latest), "{current} {latest}");
        }
        assert!(is_newer("0.5.0", "nightly"));
    }

    #[test]
    fn checks_the_download() {
        let file = |size, digest: Option<String>| File {
            name: "Koushin.exe".into(),
            browser_download_url: String::new(),
            size,
            digest,
        };
        let content = b"MZ and the rest";
        let sum = Some(format!("sha256:{}", sha256(content)));
        assert_eq!(file(15, sum.clone()).check(content), Ok(()));
        let why = |f: File, content: &[u8]| f.check(content).unwrap_err();
        assert!(why(file(16, sum.clone()), content).contains("incomplete (15 of 16"));
        assert!(why(file(15, sum), b"MZ and the rest".map(|b| b.to_ascii_uppercase()).as_ref()).contains("checksum"));
        assert!(why(file(4, Some("sha256:12".into())), b"MZ12").contains("checksum"));
        let page = b"<html>";
        assert!(why(file(6, Some(format!("sha256:{}", sha256(page)))), page).contains("Windows program"));
    }
}
