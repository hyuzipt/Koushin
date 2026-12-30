//! `koushin://` links, which people get to join a watch party. Windows starts
//! Koushin with the link. If it's already open, that one gets it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;
use std::{env, io};

use crate::config;
use crate::player::Player;
use crate::web::join;
use crate::windows::registry;

const PATIENCE: Duration = Duration::from_secs(2);

/// What Koushin was started with, if it wasn't one of its own words.
pub fn from_start() -> Option<String> {
    env::args().skip(1).find(|a| !a.starts_with("--"))
}

/// Gives a link to the Koushin that's already open.
pub fn pass_on(link: &str) -> io::Result<()> {
    let address = config::address().parse().map_err(io::Error::other)?;
    let mut other = TcpStream::connect_timeout(&address, PATIENCE)?;
    other.set_write_timeout(Some(PATIENCE))?;
    other.write_all(format!("open {}\n", link.trim()).as_bytes())
}

/// Waits for links from the ones that are started later.
pub fn wait(listener: TcpListener, player: Player) {
    thread::spawn(move || {
        for other in listener.incoming() {
            let Ok(other) = other else {
                // Shouldn't happen, but never over and over without a break.
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            let player = player.clone();
            thread::spawn(move || {
                if let Some(link) = read(&other) {
                    join::open(&player, &link);
                }
            });
        }
    });
}

fn read(other: &TcpStream) -> Option<String> {
    const MOST: u64 = 1024;
    other.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut line = String::new();
    BufReader::new(other.take(MOST)).read_line(&mut line).ok()?;
    let link = line.trim().strip_prefix("open ")?.trim();
    (!link.is_empty()).then(|| link.into())
}

/// Tells Windows to open them with this exe.
pub fn register() -> io::Result<()> {
    let exe = env::current_exe()?;
    let exe = exe.display();
    let key = format!(r"{}\Classes\koushin", config::registry());
    registry::set(&key, "", "URL:Koushin watch party")?;
    registry::set(&key, "URL Protocol", "")?;
    registry::set(&format!(r"{key}\DefaultIcon"), "", &format!("\"{exe}\",0"))?;
    registry::set(&format!(r"{key}\shell\open\command"), "", &format!("\"{exe}\" \"%1\""))
}
