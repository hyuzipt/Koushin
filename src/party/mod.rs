//! Watch parties: the host's Koushin says what it plays, and the others show
//! the same on Discord, in the tray, and on their own lists if they want.

mod connection;
mod host;
pub mod relay;
mod viewer;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::player::Player;
use crate::stats::{self, Moment};
use crate::windows::{clipboard, message, tray};
use crate::{log, settings};
use connection::{Connection, Event};
use host::Host;
use relay::{Episode, News, Room, State};
pub use viewer::Viewer;

const TITLE: &str = "Koushin: Watch party";

struct Party {
    /// Changes with every party, so news from an old one is ignored.
    count: u64,
    starting: bool,
    now: Option<Now>,
}

struct Now {
    room: Room,
    connection: Connection,
    connected: bool,
    role: Role,
    since: Moment,
    reconnects: u32,
}

impl Now {
    fn new(room: &Room, connection: &Connection, role: Role) -> Now {
        let now = Now {
            room: room.clone(),
            connection: connection.clone(),
            connected: true,
            role,
            since: Moment::now(),
            reconnects: 0,
        };
        stats::party_started(now.role_name(), room.code.clone());
        now
    }

    fn role_name(&self) -> &'static str {
        match self.role {
            Role::Host(_) => "host",
            Role::Viewer(_) => "viewer",
        }
    }

    fn connected(&mut self, yes: bool) {
        self.reconnects += u32::from(yes && !self.connected);
        self.connected = yes;
    }

    fn over(&self, reason: String) {
        stats::party_ended(stats::Party {
            role: self.role_name().into(),
            code: self.room.code.clone(),
            start: self.since.time,
            seconds: Moment::now().since(&self.since),
            most_viewers: match &self.role {
                Role::Host(host) => host.most_viewers,
                Role::Viewer(_) => 0,
            },
            reconnects: self.reconnects,
            reason,
            people: Vec::new(), // the statistics know who
        });
    }
}

enum Role {
    Host(Host),
    Viewer(Viewer),
}

static PARTY: Mutex<Party> = Mutex::new(Party {
    count: 0,
    starting: false,
    now: None,
});

/// The player can use this while it's locked itself, so nothing here uses the
/// player while this is locked.
fn lock() -> MutexGuard<'static, Party> {
    PARTY.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, PartialEq)]
pub enum Status {
    Off,
    Starting,
    Hosting {
        code: String,
        connected: bool,
        viewers: u32,
    },
    Watching {
        code: String,
        connected: bool,
        host_here: bool,
        /// The user's list is kept up to date.
        saving: bool,
    },
}

pub fn status() -> Status {
    let party = lock();
    let Some(now) = &party.now else {
        return if party.starting { Status::Starting } else { Status::Off };
    };
    let (code, connected) = (now.room.code.clone(), now.connected);
    match &now.role {
        Role::Host(host) => Status::Hosting {
            code,
            connected,
            viewers: host.viewers,
        },
        Role::Viewer(viewer) => Status::Watching {
            code,
            connected,
            host_here: viewer.host_here,
            saving: viewer.saving,
        },
    }
}

/// Looks at what the host plays. `None` when this isn't a viewer.
pub fn watching<T>(f: impl FnOnce(&Viewer) -> T) -> Option<T> {
    match &lock().now.as_ref()?.role {
        Role::Viewer(viewer) => Some(f(viewer)),
        Role::Host(_) => None,
    }
}

/// Tells the viewers what's playing now, if they don't know it yet.
pub fn publish(state: impl FnOnce() -> Option<State>, speed: f64) {
    if let Some(Now {
        connection,
        role: Role::Host(host),
        ..
    }) = &mut lock().now
    {
        if let Some(state) = state() {
            connection.set_beat(host::beat(&state, speed));
            if host.has_news(&state) {
                connection.send("state", &state);
            }
        }
    }
}

/// Tells the viewers that they've seen enough of an episode.
pub fn enough(episode: &Episode) {
    if let Some(Now {
        connection,
        role: Role::Host(_),
        ..
    }) = &lock().now
    {
        connection.send("sync", episode);
    }
}

/// The user on AniList, if they want to share that.
fn me() -> Option<(i64, String)> {
    let s = settings::get();
    let share = s.party_share_anilist && !s.access_token.is_empty() && s.user_id > 0 && !s.username.trim().is_empty();
    share.then_some((s.user_id, s.username))
}

/// Changes the party with this number, if it's still the current one.
fn update<T>(count: u64, f: impl FnOnce(&mut Now) -> T) -> Option<T> {
    let mut party = lock();
    if party.count != count {
        return None;
    }
    let done = party.now.as_mut().map(f);
    tray::party_changed();
    done
}

// for people with friends (not me)
/// Makes a room, and copies the link to it.
pub fn host(player: &Player) {
    let count = {
        let mut party = lock();
        if party.starting || party.now.is_some() {
            return;
        }
        party.starting = true;
        party.count += 1;
        party.count
    };
    let player = player.clone();
    thread::spawn(move || {
        let made = Room::new(me()).map_err(|e| ("create room", e));
        let made = made.and_then(|room| match room.connect() {
            Ok(socket) => Ok((room, socket)),
            Err(e) => Err(("host connect", e)),
        });
        let mut party = lock();
        party.starting = false;
        let (room, socket) = match made {
            Ok(made) => made,
            Err((what, e)) => {
                drop(party);
                log::write(&format!("party: {what} failed: {e}"));
                stats::party_failed("host", &e.to_string());
                return message::error(TITLE, &format!("Couldn't start a watch party:\n\n{e}"));
            }
        };
        if party.count != count {
            return; // joined another one meanwhile
        }
        let connection = Connection::new();
        let (code, link) = (room.code.clone(), room.invite());
        party.now = Some(Now::new(&room, &connection, Role::Host(Host::default())));
        drop(party);
        log::write(&format!("party: hosting {code}"));
        connection.run(room, socket, move |e| host_event(&player, count, e));

        let copied = if clipboard::copy(&link).is_ok() {
            " (copied to your clipboard)"
        } else {
            ""
        };
        message::info(
            TITLE,
            &format!(
                "Your watch party is live!\n\nInvite link{copied}:\n{link}\n\nRoom code: {code}\n\n\
                 Friends can open the link, or choose Watch party → Join a watch party… in Koushin's tray menu."
            ),
        );
    });
}

fn host_event(player: &Player, count: u64, event: Event) {
    let change = |f: &dyn Fn(&mut Host)| {
        update(count, |now| {
            if let Role::Host(host) = &mut now.role {
                f(host);
            }
        });
    };
    match event {
        Event::Connected => {
            update(count, |now| now.connected(true));
            change(&|host| host.forget()); // the relay gets everything again
            player.publish();
        }
        Event::Lost => {
            update(count, |now| now.connected(false));
        }
        Event::Beat => player.publish(),
        Event::News(News::Viewers(n)) => change(&|host| {
            host.viewers = n;
            host.most_viewers = host.most_viewers.max(n);
        }),
        Event::News(News::People(all)) => people(count, all),
        Event::News(_) => {}
        Event::Ended(why) => ended(player, count, &why),
    }
}

/// Who shares their AniList account with the party. Only for statistics.
fn people(count: u64, mut all: Vec<stats::Companion>) {
    let me = settings::get().user_id;
    all.retain(|p| p.id != me);
    update(count, |_| stats::people(all));
}

/// Joins a room. Waits for the relay, so the page can show how it went.
pub fn join(player: &Player, code: &str, save: bool, share: bool) -> Result<(), String> {
    let code = relay::code(code).ok_or("That doesn't look like a room code. Codes look like ABCD-2345.")?;
    match status() {
        Status::Hosting { .. } => {
            return Err("You're hosting a watch party right now. End it from the tray menu first.".into());
        }
        Status::Watching { code: now, .. } if now == code => return Ok(()),
        _ => {}
    }
    let count = {
        let mut party = lock();
        if let Some(old) = party.now.take() {
            old.connection.leave(false);
            old.over("left".into());
        }
        party.count += 1;
        party.count
    };
    if settings::get().party_share_anilist != share {
        settings::toggle("party_share_anilist", |s| &mut s.party_share_anilist);
    }
    let room = Room {
        code: code.clone(),
        secret: None,
        me: me(),
    };
    let socket = room.connect().map_err(|e| {
        log::write(&format!("party: join failed: {e}"));
        stats::party_failed("viewer", &e.to_string());
        player.refresh(); // it could have been in another room
        e.to_string()
    })?;
    let connection = Connection::new();
    {
        let mut party = lock();
        if party.count != count {
            return Err("Join cancelled.".into());
        }
        party.now = Some(Now::new(&room, &connection, Role::Viewer(Viewer::new(&code, save))));
    }
    // Without an account there was nothing to choose.
    if settings::token().is_some() && settings::get().party_sync_anilist != save {
        settings::change(|s| s.party_sync_anilist = save);
    }
    log::write(&format!("party: joined {code}"));
    player.refresh();
    let player = player.clone();
    connection.run(room, socket, move |e| viewer_event(&player, count, e));
    Ok(())
}

fn viewer_event(player: &Player, count: u64, event: Event) {
    let change = |f: &mut dyn FnMut(&mut Viewer)| {
        update(count, |now| {
            if let Role::Viewer(viewer) = &mut now.role {
                f(viewer);
            }
        });
    };
    let new_state = |state: State, host_here: Option<bool>| {
        let mut state = Some(state);
        change(&mut |viewer| {
            viewer.host_here = host_here.unwrap_or(viewer.host_here);
            viewer.set(state.take().unwrap_or_default());
        });
        viewer::look_up(player, count);
        player.refresh();
    };
    match event {
        Event::Connected | Event::Lost => {
            let connected = matches!(event, Event::Connected);
            update(count, |now| now.connected(connected));
        }
        Event::News(News::People(all)) => people(count, all),
        Event::Beat | Event::News(News::Viewers(_) | News::Ended) => {}
        Event::News(News::HelloViewer { host_here, state }) => new_state(state, Some(host_here)),
        Event::News(News::State(state)) => new_state(state, None),
        Event::News(News::HostHere(here)) => {
            change(&mut |viewer| {
                viewer.host_here = here;
                viewer.record();
            });
            viewer::look_up(player, count);
            player.refresh();
        }
        Event::News(News::Enough(episode)) => {
            let mut save = false;
            change(&mut |viewer| save = viewer.should_save(&episode));
            if save {
                viewer::save(episode);
            }
        }
        Event::Ended(why) => ended(player, count, &why),
    }
}

/// The relay or the host ended it.
fn ended(player: &Player, count: u64, why: &str) {
    {
        let mut party = lock();
        if party.count != count {
            return;
        }
        party.count += 1;
        if let Some(now) = party.now.take() {
            now.over(format!("closed: {why}"));
        }
    }
    log::write(&format!("party: ended: {why}"));
    player.refresh();
    let why = why.to_string();
    thread::spawn(move || message::info(TITLE, &why));
}

/// Leaves the party, or ends it for everyone when hosting.
fn leave_now() -> Option<Connection> {
    let mut party = lock();
    party.count += 1;
    let now = party.now.take()?;
    let hosting = matches!(now.role, Role::Host(_));
    now.connection.leave(hosting);
    now.over(if hosting { "ended" } else { "left" }.into());
    Some(now.connection)
}

pub fn leave(player: &Player) {
    if leave_now().is_some() {
        player.refresh();
    }
}

/// Koushin closes, so the relay has to hear of it before that.
pub fn quit() {
    if let Some(connection) = leave_now() {
        connection.wait_until_over();
    }
}

pub fn copy_invite() {
    let Some(link) = lock().now.as_ref().map(|now| now.room.invite()) else {
        return;
    };
    // Another program can have the clipboard for a moment.
    thread::spawn(move || {
        if clipboard::copy(&link).is_err() {
            message::info(TITLE, &format!("Invite link:\n{link}"));
        }
    });
}

/// "Update my AniList" in the menu.
pub fn toggle_saving() {
    if settings::token().is_none() {
        thread::spawn(|| {
            message::info(TITLE, "Sign in to AniList first (tray menu → Sign in to AniList…).");
        });
        return;
    }
    let mut on = None;
    if let Some(Role::Viewer(viewer)) = lock().now.as_mut().map(|now| &mut now.role) {
        viewer.saving = !viewer.saving;
        on = Some(viewer.saving);
    }
    if let Some(on) = on {
        settings::change(|s| s.party_sync_anilist = on);
        stats::setting("party_sync_anilist", on);
    }
}
