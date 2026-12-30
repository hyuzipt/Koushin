//! The pages about what Koushin itself saw.

use super::{hours, round_to, Builder};
use crate::date::{Day, Local};
use crate::text;
use crate::wrapped::doc::{self, BOTH, KOUSHIN};
use crate::wrapped::year::{Episode, Opening, Show, MARATHON};

fn day((time, zone): (i64, i32)) -> String {
    Local::new(time, zone).day.to_string()
}

fn minutes(seconds: f64) -> i64 {
    (seconds / 60.0).round() as i64
}

impl<'a> Builder<'a> {
    /// The key of a show that Koushin saw. If AniList doesn't say what it is,
    /// there's only the title.
    pub fn played_show(&mut self, id: u32, title: &str) -> String {
        let from = self.from;
        if id > 0 {
            let mut list = from.anilist.iter().flat_map(|al| &al.anime);
            if let Some(e) = list.find(|e| e.media.id == id) {
                return self.media(false, &e.media, e.private);
            }
            if let Some(media) = from.others.get(&id) {
                return self.media(false, media, false);
            }
        }
        let mut key = format!("t{}", text::tidy(title).to_lowercase());
        while key.len() > 80 {
            key.pop();
        }
        self.doc.media.entry(key.clone()).or_insert_with(|| doc::Media {
            title: title.into(),
            ..doc::Media::default()
        });
        key
    }

    /// The same, but only if it can be shown.
    fn visible_show(&mut self, id: u32, title: &str) -> Option<String> {
        let key = self.played_show(id, title);
        let adult = self.doc.media.get(&key).is_some_and(|m| m.adult);
        (self.adult || !adult).then_some(key)
    }

    fn moment(&mut self, e: &Episode) -> Option<doc::Moment> {
        let at = Local::new(e.time, e.zone);
        Some(doc::Moment {
            media: self.visible_show(e.id, &e.title)?,
            episode: e.episode.clone(),
            date: at.day.to_string(),
            time: at.clock(),
            count: e.count,
            ..doc::Moment::default()
        })
    }

    fn theme(&mut self, o: &Opening, episodes: i64) -> Option<doc::Theme> {
        Some(doc::Theme {
            source: BOTH,
            media: self.visible_show(o.show, &o.title)?,
            kind: o.theme.kind.clone(),
            slug: o.theme.slug.clone(),
            song: o.theme.song.clone(),
            artist: o.theme.artist.clone(),
            image: String::new(),
            episodes,
        })
    }

    /// The first few that can be shown.
    fn visible_shows(&mut self, shows: &'a [Show], most: usize) -> Vec<(String, &'a Show)> {
        let visible = shows.iter().filter_map(|s| Some((self.visible_show(s.id, &s.title)?, s)));
        visible.take(most).collect()
    }

    pub fn koushin(&mut self) {
        let year = &self.from.koushin;
        let first = year.first.map(|(time, zone)| Local::new(time, zone).day);
        let since = first.map(|day| day.max(self.window.first()));
        let since = since.filter(|day| self.window.contains(*day));
        let since = since.as_ref().map(Day::to_string).unwrap_or_default();
        if year.viewings == 0 && year.play < 60.0 {
            return;
        }
        self.doc.sources.koushin = doc::FromKoushin {
            available: true,
            tracking_since: since.clone(),
        };
        let mut k = doc::Koushin {
            source: KOUSHIN,
            since,
            hours: hours(year.play / 60.0),
            episodes: year.finished,
            shows: year.shows.len() as i64,
            days: year.days.values().filter(|s| **s >= 60.0).count() as i64,
            late_share: round_to(year.late(), 1000.0),
            peak_hour: year.peak_hour(),
            ..doc::Koushin::default()
        };
        if year.play > 0.0 {
            k.clock = year.hours.map(|s| round_to(s / year.play, 1000.0));
        }
        let long = &year.longest;
        k.longest_sitting = (long.play >= 600.0).then(|| doc::Sitting {
            minutes: minutes(long.play),
            episodes: long.finished,
            date: day((long.start, long.zone)),
        });
        let top = self.visible_shows(&year.shows, 5).into_iter();
        k.top = top
            .map(|(media, s)| doc::TopItem {
                media,
                episodes: s.episodes,
                hours: hours(s.play / 60.0),
                ..doc::TopItem::default()
            })
            .collect();
        let known = |o: &&Opening| o.episodes >= 3 && !o.theme.song.is_empty();
        k.theme = year.openings.iter().filter(known).find_map(|o| {
            let mut theme = self.theme(o, o.episodes)?;
            theme.image = self.artist(o.show, &o.theme);
            Some(theme)
        });
        self.habits(&mut k);
        self.doc.koushin = Some(k);
    }

    fn habits(&mut self, k: &mut doc::Koushin) {
        let year = &self.from.koushin;
        let h = &year.habits;
        k.detail_since = h.details_since.map(day).unwrap_or_default();

        if year.play >= 3.0 * 3600.0 {
            // From the end, so the first one wins.
            let days = year.weekdays.into_iter().enumerate().rev();
            let (weekday, seconds) = days.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default();
            k.when = Some(doc::When {
                weekday: weekday as i64,
                weekday_share: round_to(seconds / year.play, 1000.0),
                latest: h.latest.as_ref().and_then(|e| self.moment(e)),
            });
        }

        let streak = h.streak.map_or(0, |(days, _)| days);
        if h.most_in_sitting >= MARATHON || streak >= 3 {
            k.binges = Some(doc::Binges {
                marathons: year.marathons,
                most: h.most_in_sitting,
                day: h.best_day.map(|(day, _)| day.to_string()).unwrap_or_default(),
                day_episodes: h.best_day.map_or(0, |(_, n)| n),
                streak,
                streak_from: h.streak.map(|(_, day)| day.to_string()).unwrap_or_default(),
            });
        }

        if h.faster > 0 && h.saved >= 30.0 {
            let fastest = h.fastest.as_ref().and_then(|e| {
                Some(doc::Moment {
                    speed: e.value,
                    ..self.moment(e)?
                })
            });
            k.speed = Some(doc::Speed {
                episodes: h.faster,
                saved_minutes: minutes(h.saved).max(1),
                fastest,
            });
        }

        if year.viewings >= 5 && h.pauses + h.seeks_forward + h.seeks_back > 0 {
            k.skips = Some(doc::Skips {
                pauses: h.pauses,
                paused_minutes: minutes(year.paused),
                skipped_minutes: minutes(h.skipped),
                rewound_minutes: minutes(h.rewound),
                rewinds: h.seeks_back,
            });
        }

        k.rewound = h.scenes.iter().find_map(|e| {
            Some(doc::Moment {
                position: e.value as i64,
                ..self.moment(e)?
            })
        });
        k.rewatched = h.rewatched.iter().find_map(|e| self.moment(e));
        k.openings = self.openings();

        if year.parties > 0 && year.party >= 60.0 {
            let most = year.people.first().filter(|p| !p.name.is_empty());
            let shows = self.visible_shows(&h.party_shows, 3);
            k.party = Some(doc::Party {
                parties: year.parties,
                hours: hours(year.party / 60.0),
                hosted: h.hosted,
                peak: h.most_viewers,
                with: most.map(|p| p.name.clone()).unwrap_or_default(),
                with_hours: most.map_or(0.0, |p| hours(p.play / 60.0)),
                with_episodes: most.map_or(0, |p| p.finished),
                people: year.people.len() as i64,
                media: shows.into_iter().map(|(key, _)| key).collect(),
            });
        }

        let audio = h.japanese + h.other_audio;
        let resolution = h.resolutions.first();
        if year.finished >= 5 && (audio >= 600.0 || resolution.is_some()) {
            k.setup = Some(doc::Setup {
                japanese: if audio >= 600.0 {
                    round_to(h.japanese / audio, 1000.0)
                } else {
                    0.0
                },
                has_audio: audio >= 600.0,
                resolution: resolution.map(|r| r.name.clone()).unwrap_or_default(),
                resolution_episodes: resolution.map_or(0, |r| r.count),
            });
        }

        if h.filler > 0 {
            let show = self.visible_shows(&h.filler_shows, 1).pop();
            k.filler = Some(doc::Filler {
                episodes: h.filler,
                show_episodes: show.as_ref().map_or(0, |(_, s)| s.finished),
                media: show.map(|(key, _)| key).unwrap_or_default(),
            });
        }

        if year.open >= 3600.0 {
            k.app = Some(doc::App {
                hours: hours(year.open / 60.0),
                launches: year.starts,
                syncs: h.saved_episodes,
                crashes: year.crashes,
                updates: h.updates,
            });
        }
    }

    /// How often openings were watched, from the episodes where that's known.
    fn openings(&mut self) -> Option<doc::Openings> {
        let all = &self.from.koushin.openings;
        let sum = |of: fn(&Opening) -> i64| all.iter().map(of).sum::<i64>();
        let (watched, skipped) = (sum(|o| o.watched), sum(|o| o.skipped));
        if watched + skipped < 10 {
            return None;
        }
        let always = |o: &&Opening| o.watched >= 3 && o.skipped == 0 && !o.theme.song.is_empty();
        let mut never: Vec<_> = all.iter().filter(always).collect();
        never.sort_by_key(|o| -o.watched);
        Some(doc::Openings {
            watched,
            skipped,
            total: sum(|o| o.episodes),
            never: never.into_iter().find_map(|o| self.theme(o, o.watched)),
        })
    }
}
