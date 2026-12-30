//! Everything that was ever recorded, in one file for every month (UTC):
//! "2026-12.dat". New events go at the end, and old files are never changed,
//! so nothing that goes wrong can cost more than a bit of one month.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Deserialize;

use super::event::Event;
use super::vault::{Kind, Vault};
use crate::discord::unix_time;
use crate::{date, files, log};

const END: &str = ".dat";

pub struct Journal {
    folder: PathBuf,
    /// The files that something can be added to.
    checked: HashSet<PathBuf>,
}

/// What's in a file.
struct Found {
    events: usize,
    damaged: usize,
    /// The highest number of an event.
    last: u64,
}

impl Journal {
    /// Also gives back the number of the last event. `None` if there's
    /// something, but nothing of it can be read. That's another key, so
    /// nothing may be changed.
    pub fn open(folder: &Path, vault: &Vault) -> Option<(Journal, u64)> {
        let months = months(folder);
        let journal = Journal {
            folder: folder.into(),
            checked: HashSet::new(),
        };
        // The last event is in the last file, or in the one before if it
        // happened there. The others only matter if these can't be read.
        let (mut last, mut events, mut damaged) = (0, 0, 0);
        for (n, file) in months.iter().rev().enumerate() {
            if n >= 2 && events > 0 {
                break;
            }
            let found = look(file, vault);
            last = last.max(found.last);
            events += found.events;
            damaged += found.damaged;
        }
        (events > 0 || damaged == 0).then_some((journal, last))
    }

    pub fn add(&mut self, vault: &Vault, events: &[Event]) -> io::Result<()> {
        let mut months = BTreeMap::<PathBuf, Vec<u8>>::new();
        for event in events {
            let month = &date::write(event.time.div_euclid(1000))[..7];
            let entry = vault.seal(Kind::Journal, &serde_json::to_vec(&serde_json::to_value(event)?)?);
            months
                .entry(self.folder.join(month.to_string() + END))
                .or_default()
                .extend(entry);
        }
        for (file, entries) in months {
            if !self.checked.contains(&file) {
                repair(&file, vault)?;
                self.checked.insert(file.clone());
            }
            let mut out = OpenOptions::new().create(true).append(true).open(&file)?;
            let is_new = out.metadata()?.len() == 0;
            let head = if is_new { &Kind::Journal.head()[..] } else { &[] };
            let written = out.write_all(&[head, &entries].concat()).and_then(|()| out.sync_all());
            if written.is_err() {
                // A part of it could be there now.
                self.checked.remove(&file);
            }
            written?;
        }
        Ok(())
    }
}

/// The files, the oldest first.
fn months(folder: &Path) -> Vec<PathBuf> {
    let is_month = |name: &str| {
        let month = name.strip_suffix(END).unwrap_or_default().as_bytes();
        month.len() == 7
            && month
                .iter()
                .enumerate()
                .all(|(i, b)| if i == 4 { *b == b'-' } else { b.is_ascii_digit() })
    };
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut months: Vec<_> = all
        .filter(|f| is_month(&f.file_name().to_string_lossy()))
        .map(|f| f.path())
        .collect();
    months.sort();
    months
}

/// Every event so far, the oldest first. What's damaged is left out.
pub fn read<T: DeserializeOwned>(folder: &Path, vault: &Vault) -> io::Result<Vec<T>> {
    let mut all = Vec::new();
    for file in months(folder) {
        let data = fs::read(&file)?;
        let entries = vault.open(Kind::Journal, &data);
        let entries = entries.ok_or_else(|| io::Error::other(format!("{} is something else", file.display())))?;
        for (_, text) in entries.good {
            if let (Some(n), Ok(event)) = (number(&text), serde_json::from_slice(&text)) {
                all.push((n, event));
            }
        }
    }
    all.sort_by_key(|(n, _)| *n);
    Ok(all.into_iter().map(|(_, event)| event).collect())
}

/// The number of an event, if it is one.
fn number(text: &[u8]) -> Option<u64> {
    #[derive(Deserialize)]
    struct Number {
        s: u64,
    }
    serde_json::from_slice::<Number>(text).ok().map(|n| n.s)
}

fn look(file: &Path, vault: &Vault) -> Found {
    let mut found = Found {
        events: 0,
        damaged: 1,
        last: 0,
    };
    let Ok(data) = fs::read(file) else { return found };
    if let Some(entries) = vault.open(Kind::Journal, &data) {
        found.damaged = entries.damaged;
        for (_, text) in &entries.good {
            match number(text) {
                Some(n) => {
                    found.events += 1;
                    found.last = found.last.max(n);
                }
                None => found.damaged += 1,
            }
        }
    }
    found
}

/// Makes sure that something can be added to a file. If it's damaged, every
/// event that can be read goes to a new one, and the old one stays next to it.
fn repair(file: &Path, vault: &Vault) -> io::Result<()> {
    let data = match fs::read(file) {
        Ok(data) => data,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let entries = vault.open(Kind::Journal, &data);
    if entries.as_ref().is_some_and(|e| e.all_fine()) {
        return Ok(());
    }
    let entries = entries.unwrap_or_default();
    let mut new = Kind::Journal.head().to_vec();
    for (entry, _) in &entries.good {
        new.extend(*entry);
    }
    let kept = set_aside(file)?;
    files::replace(file, &new)?;
    log::write(&format!(
        "stats: repaired {}: kept {} events, {} unreadable (original kept as {kept})",
        file.file_name().unwrap_or_default().to_string_lossy(),
        entries.good.len(),
        entries.damaged,
    ));
    Ok(())
}

/// Gives a damaged file another name, and says which one. Nothing is ever
/// deleted.
pub fn set_aside(file: &Path) -> io::Result<String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let now = unix_time() as i64;
    let mut names = (now..).map(|n| format!("{name}.damaged-{n}"));
    let name = names.find(|n| !file.with_file_name(n).exists()).unwrap_or_default();
    fs::rename(file, file.with_file_name(&name))?;
    Ok(name)
}
