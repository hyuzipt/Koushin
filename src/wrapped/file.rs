//! A finished Wrapped, `wrapped-2026.dat`: what the pages show and all their
//! pictures, encrypted like the statistics. It's made once and never changes.
//! The song for "guess the opening" is in a file next to it.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error};
use std::path::{Path, PathBuf};

use miniz_oxide::{deflate, inflate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::images::File;
use crate::stats::vault::{Kind, Vault};
use crate::{files, log};

/// Far more than any year needs.
const MOST: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
pub struct Finished {
    /// The pages know what's in it. It's not read as a `Doc`, because it
    /// could be from another version.
    pub doc: Value,
    #[serde(default)]
    pub images: BTreeMap<String, File>,
    #[serde(skip)]
    pub song: Option<File>,
}

/// Where the files of a year are.
pub struct Place<'a> {
    pub folder: &'a Path,
    pub year: i64,
}

impl Place<'_> {
    fn file(&self, end: &str) -> PathBuf {
        self.folder.join(format!("wrapped-{}{end}", self.year))
    }

    fn finished(&self) -> PathBuf {
        self.file(".dat")
    }

    pub fn song(&self) -> PathBuf {
        self.file("-opening.ogg")
    }

    /// See opening.rs.
    pub fn opening(&self) -> PathBuf {
        self.file("-opening.json")
    }

    pub fn exists(&self) -> bool {
        self.finished().exists()
    }

    pub fn save(&self, vault: &Vault, finished: &Finished) -> io::Result<()> {
        let small = zip(&serde_json::to_vec(finished)?);
        let sealed = vault.seal(Kind::Wrapped, &small);
        fs::create_dir_all(self.folder)?;
        files::replace(&self.finished(), &[&Kind::Wrapped.head()[..], &sealed].concat())
    }

    pub fn load(&self, vault: &Vault) -> io::Result<Finished> {
        let file = fs::read(self.finished())?;
        let entries = vault.open(Kind::Wrapped, &file).filter(|e| e.all_fine());
        let entry = entries.and_then(|e| e.good.into_iter().next());
        let (_, small) = entry.ok_or_else(|| Error::other("the file is damaged"))?;
        let text = unzip(&small).ok_or_else(|| Error::other("the file is damaged inside"))?;
        let mut finished: Finished = serde_json::from_slice(&text)?;
        finished.song = self.load_song();
        Ok(finished)
    }

    pub fn load_song(&self) -> Option<File> {
        let data = fs::read(self.song()).ok().filter(|data| is_song(data))?;
        let kind = "audio/ogg".into();
        Some(File { kind, data })
    }
}

pub fn is_song(data: &[u8]) -> bool {
    data.starts_with(b"OggS")
}

/// The start of a gzip file, without a name or date.
const GZIP: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];

fn zip(data: &[u8]) -> Vec<u8> {
    let small = deflate::compress_to_vec(data, 6);
    let length = data.len() as u32;
    [&GZIP[..], &small, &checksum(data).to_le_bytes(), &length.to_le_bytes()].concat()
}

/// Nothing checks the checksum, because encrypted files already have a better
/// one.
fn unzip(file: &[u8]) -> Option<Vec<u8>> {
    let small = file.strip_prefix(&GZIP[..4])?.get(6..)?;
    inflate::decompress_to_vec_with_limit(small, MOST).ok()
}

/// CRC-32
fn checksum(data: &[u8]) -> u32 {
    let mut table = [0; 256];
    for (n, value) in (0..).zip(&mut table) {
        *value = (0..8).fold(n, |v: u32, _| if v & 1 == 1 { v >> 1 ^ 0xEDB8_8320 } else { v >> 1 });
    }
    !data
        .iter()
        .fold(!0, |sum: u32, b| table[usize::from(sum as u8 ^ b)] ^ sum >> 8)
}

/// Deletes everything that was made for other years: "wrapped-2026.dat",
/// "wrapped-2026-opening.ogg" and ones that are half finished.
pub fn remove_others(folder: &Path, keep: Option<i64>) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if year_of(&name).is_none_or(|year| Some(year) == keep) {
            continue;
        }
        if let Err(e) = fs::remove_file(file.path()) {
            log::write(&format!("wrapped: can't delete {name}: {e}"));
        }
    }
}

fn year_of(name: &str) -> Option<i64> {
    let (year, end) = name.strip_prefix("wrapped-")?.split_at_checked(4)?;
    let ours = end.starts_with('.') || end.starts_with("-opening.");
    let number = year.bytes().all(|b| b.is_ascii_digit());
    (ours && number).then(|| year.parse().ok())?
}

#[cfg(test)]
mod tests {
    use std::env;

    use serde_json::json;

    use super::*;

    #[test]
    fn saves_and_loads() {
        let folder = env::temp_dir().join(format!("koushin-wrapped-{}", std::process::id()));
        let place = Place {
            folder: &folder,
            year: 2026,
        };
        let vault = Vault::new(&[3; 32]);
        assert!(!place.exists());
        let png = File {
            kind: "image/png".into(),
            data: vec![7; 5000],
        };
        let finished = Finished {
            doc: json!({"year": 2026}),
            images: BTreeMap::from([("a1".into(), png)]),
            song: None,
        };
        place.save(&vault, &finished).unwrap();
        assert!(place.exists());
        // Not a song
        fs::write(place.song(), "<html>").unwrap();
        let loaded = place.load(&vault).unwrap();
        assert_eq!((&loaded.doc, loaded.images["a1"].data.len()), (&finished.doc, 5000));
        assert!(loaded.song.is_none());
        fs::write(place.song(), "OggS...").unwrap();
        assert_eq!(place.load(&vault).unwrap().song.unwrap().kind, "audio/ogg");

        assert!(place.load(&Vault::new(&[4; 32])).is_err());
        let mut file = fs::read(place.finished()).unwrap();
        file.pop();
        fs::write(place.finished(), file).unwrap();
        assert!(place.load(&vault).is_err());

        // Only what belongs to other years goes away.
        for name in [
            "2026-12.dat",
            "wrapped-2025.dat",
            "wrapped-2025-opening.json",
            "wrapped-2025.dat.tmp",
            "wrapped-x.dat",
        ] {
            fs::write(folder.join(name), "").unwrap();
        }
        let left = || {
            let mut all: Vec<_> = fs::read_dir(&folder).unwrap().map(|f| f.unwrap().file_name()).collect();
            all.sort();
            all
        };
        remove_others(&folder, Some(2026));
        assert_eq!(
            left(),
            ["2026-12.dat", "wrapped-2026-opening.ogg", "wrapped-2026.dat", "wrapped-x.dat"]
        );
        remove_others(&folder, None);
        assert_eq!(left(), ["2026-12.dat", "wrapped-x.dat"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    /// Made by 0.4 with a test key.
    #[test]
    fn older_ones() {
        let folder = env::temp_dir().join(format!("koushin-wrapped-old-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let place = Place {
            folder: &folder,
            year: 2026,
        };
        fs::write(place.finished(), include_bytes!("../../tests/wrapped/from-0.4.dat")).unwrap();
        let old = place.load(&Vault::new(&[3; 32]));
        fs::remove_dir_all(&folder).unwrap();
        let old = old.unwrap();
        let picture = &old.images["a1"];
        assert_eq!(old.doc["year"], 2026);
        assert_eq!((&*picture.kind, &*picture.data), ("image/png", &[7; 300][..]));
    }

    #[test]
    fn zips() {
        assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
        let text = "Koushin ".repeat(1000);
        let small = zip(text.as_bytes());
        assert!(small.len() < 200);
        assert_eq!(unzip(&small).unwrap(), text.as_bytes());
        assert!(unzip(b"PK").is_none());
    }
}
