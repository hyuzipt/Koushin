//! What's going on now, in `session.dat`. It's gone when Koushin closes. If
//! it's still there at the next start, Koushin crashed or the computer went
//! off, and what's in it still counts.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::event::{self, App, Event};
use super::journal::set_aside;
use super::vault::{Kind, Vault};
use super::watch::SHORTEST;
use crate::{files, log};

pub const NAME: &str = "session.dat";

/// Don't rename these.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    #[serde(rename = "id")]
    pub run: String,
    pub start: i64,
    #[serde(rename = "alive")]
    pub time: i64,
    #[serde(rename = "z")]
    pub zone: i32,
    #[serde(rename = "uptime")]
    pub seconds: f64,
    #[serde(rename = "mpv")]
    pub with_mpv: f64,
    // can be null in old files
    pub days: Option<BTreeMap<String, f64>>,
    /// A `Watch` as "mpv" for the user's player, and one as "party" for the
    /// host. Kept as raw JSON so other versions don't lose anything.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub watch: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub manga: Value,
}

impl Checkpoint {
    pub fn write(&self, folder: &Path, vault: &Vault) -> io::Result<()> {
        let entry = vault.seal(Kind::Checkpoint, &serde_json::to_vec(self)?);
        let file = [&Kind::Checkpoint.head()[..], &entry].concat();
        files::replace(&folder.join(NAME), &file)
    }

    /// The one that the last run left behind.
    pub fn read(folder: &Path, vault: &Vault) -> Option<Checkpoint> {
        let file = folder.join(NAME);
        let data = fs::read(&file).ok()?;
        let entries = vault.open(Kind::Checkpoint, &data).filter(|e| e.all_fine());
        let found = entries.and_then(|e| serde_json::from_slice(&e.good.first()?.1).ok());
        if found.is_none() {
            let kept = set_aside(&file).unwrap_or_else(|e| e.to_string());
            log::write(&format!("stats: the last session can't be read, kept as {kept}"));
        }
        found
    }

    pub fn into_events(mut self) -> Vec<Event> {
        let new = |kind: &'static str, time| Event {
            kind: kind.into(),
            time,
            zone: self.zone,
            ..Event::default()
        };
        let mut events = Vec::new();
        for who in ["mpv", "party"] {
            let mut watch = self.watch[who].take();
            if watch["play"].as_f64() >= Some(SHORTEST) {
                watch["why"] = "recovered".into();
                let end = watch["end"].as_i64().unwrap_or(self.time);
                events.push(Event {
                    watch,
                    ..new(event::WATCHED, end)
                });
            }
        }
        if self.manga["chs"].as_u64() > Some(0) {
            events.push(Event {
                manga: self.manga.take(),
                ..new(event::READ, self.time)
            });
        }
        events.push(Event {
            app: Some(App {
                run: self.run,
                start: self.start,
                seconds: self.seconds,
                with_mpv: self.with_mpv,
                days: self.days.unwrap_or_default(),
                reason: "no clean shutdown".into(),
                ..App::default()
            }),
            ..new(event::APP_CRASHED, self.time)
        });
        events
    }
}
