//! A fake relay for watch parties, with the same rules as the real one
//! (see relay/). With KOUSHIN_REAL_RELAY=http://127.0.0.1:8787 the tests use
//! the real one, which `npx wrangler dev` runs on this computer.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{env, ptr, thread};

use serde_json::{json, Value};
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA1_ALG_HANDLE};

#[derive(Default)]
struct Room {
    state: Value,
    /// The number and connection of everyone, and whether it's the host.
    people: Vec<(u32, TcpStream, bool)>,
    /// What they said about themselves.
    names: HashMap<u32, Value>,
}

impl Room {
    fn tell(&mut self, hosts: bool, what: &Value) {
        for (_, person, host) in &mut self.people {
            if *host == hosts {
                let _ = send(person, 1, what.to_string().as_bytes());
            }
        }
    }

    /// Everyone hears who's there.
    fn tell_names(&mut self) {
        let names: Vec<_> = self.names.values().collect();
        let all = json!({"t": "people", "d": names});
        self.tell(true, &all);
        self.tell(false, &all);
    }

    fn viewers(&self) -> usize {
        self.people.iter().filter(|(_, _, host)| !host).count()
    }
}

#[derive(Default)]
struct Inside {
    rooms: HashMap<String, Room>,
    /// What everyone said.
    said: Vec<Value>,
    count: u32,
}

pub struct Relay {
    pub address: String,
    inside: Arc<Mutex<Inside>>,
}

const SECRET: &str = "a-secret";

impl Relay {
    pub fn open() -> Relay {
        let inside = Arc::<Mutex<Inside>>::default();
        if let Ok(address) = env::var("KOUSHIN_REAL_RELAY") {
            return Relay { address, inside };
        }
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let all = inside.clone();
        thread::spawn(move || {
            for client in server.incoming().flatten() {
                let all = all.clone();
                thread::spawn(move || answer(client, &all));
            }
        });
        Relay { address, inside }
    }

    pub fn is_real(&self) -> bool {
        env::var("KOUSHIN_REAL_RELAY").is_ok()
    }

    /// Cuts all connections, like a bad network does.
    pub fn cut(&self) {
        for room in self.inside.lock().unwrap().rooms.values() {
            for (_, person, _) in &room.people {
                let _ = person.shutdown(Shutdown::Both);
            }
        }
    }

    /// Everything of this kind that was said so far.
    pub fn said(&self, kind: &str) -> Vec<Value> {
        let inside = self.inside.lock().unwrap();
        let of_kind = inside.said.iter().filter(|m| m["t"] == kind);
        of_kind.map(|m| m["d"].clone()).collect()
    }
}

fn answer(mut client: TcpStream, all: &Mutex<Inside>) -> Option<()> {
    let mut reader = BufReader::new(client.try_clone().ok()?);
    let mut lines = reader.by_ref().lines().map_while(Result::ok);
    let what = lines.next()?;
    let head: Vec<_> = lines.take_while(|l| !l.is_empty()).collect();
    let header = |name: &str| {
        let mut all = head.iter().filter_map(|l| l.split_once(": "));
        all.find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string())
    };
    let mut reply = |status: u32, body: Value| {
        let body = body.to_string();
        let length = body.len();
        let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        client.write_all((head + &body).as_bytes()).ok()?;
        // The other side closes first, so nothing on its way gets lost.
        client.shutdown(Shutdown::Write).ok()?;
        client.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let _ = client.read(&mut [0; 16]);
        Some(())
    };
    let path = what.split(' ').nth(1)?;
    if what.starts_with("POST /api/rooms ") {
        let mut inside = all.lock().unwrap();
        inside.count += 1;
        // Always another one, without 0/O and 1/I/L.
        let code = format!("TKDE-48{}{}", inside.count % 8 + 2, inside.count / 8 + 2);
        inside.rooms.insert(code.clone(), Room::default());
        return reply(201, json!({"code": code, "hostToken": SECRET}));
    }
    let (code, role) = path.strip_prefix("/api/rooms/")?.split_once("/ws?role=")?;
    let host = role == "host";
    let mut inside = all.lock().unwrap();
    if !inside.rooms.contains_key(code) {
        return reply(404, json!({"error": "This watch party doesn't exist or has ended."}));
    }
    if host && header("Authorization")? != format!("Bearer {SECRET}") {
        return reply(403, json!({"error": "Not the host of this room."}));
    }
    let key = header("Sec-WebSocket-Key")? + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    let accept = base64(&sha1(key.as_bytes()));
    let head = format!("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
    client.write_all(head.as_bytes()).ok()?;

    inside.count += 1;
    let me = inside.count;
    let room = inside.rooms.get_mut(code)?;
    room.people.push((me, client.try_clone().ok()?, host));
    let viewers = room.viewers();
    let host_here = room.people.iter().any(|(_, _, host)| *host);
    let hello = if host {
        room.tell(false, &json!({"t": "host", "online": true}));
        json!({"t": "hello", "role": role, "viewers": viewers})
    } else {
        let state = if host_here { &room.state } else { &Value::Null };
        json!({"t": "hello", "role": role, "hostOnline": host_here, "state": state})
    };
    send(&mut client, 1, hello.to_string().as_bytes()).ok()?;
    room.tell(true, &json!({"t": "count", "viewers": viewers}));
    drop(inside);

    while let Some((kind, text)) = receive(&mut reader) {
        if kind == 8 {
            let _ = send(&mut client, 8, &text);
            break;
        }
        if text == b"ping" {
            let _ = send(&mut client, 1, b"pong");
            continue;
        }
        let message: Value = serde_json::from_slice(&text).ok()?;
        let mut inside = all.lock().unwrap();
        inside.said.push(message.clone());
        let Some(room) = inside.rooms.get_mut(code) else { break };
        match message["t"].as_str()? {
            "state" => {
                room.state = message["d"].clone();
                room.tell(false, &message);
            }
            "me" => {
                let mut who = message["d"].clone();
                if host {
                    who["host"] = true.into();
                }
                room.names.insert(me, who);
                room.tell_names();
            }
            "sync" => room.tell(false, &message),
            "end" => {
                let mut room = inside.rooms.remove(code)?;
                room.tell(false, &json!({"t": "ended"}));
                for (_, person, _) in &mut room.people {
                    let _ = send(person, 8, &4001u16.to_be_bytes());
                }
                return None;
            }
            _ => {}
        }
    }
    let mut inside = all.lock().unwrap();
    let room = inside.rooms.get_mut(code)?;
    room.people.retain(|(n, _, _)| *n != me);
    room.names.remove(&me);
    room.tell_names();
    if host {
        room.tell(false, &json!({"t": "host", "online": false}));
    } else {
        let viewers = room.viewers();
        room.tell(true, &json!({"t": "count", "viewers": viewers}));
    }
    Some(())
}

/// One message. They're all short, and never in parts.
fn receive(from: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0; 2];
    from.read_exact(&mut head).ok()?;
    let mut length = usize::from(head[1] & 127);
    if length == 126 {
        let mut more = [0; 2];
        from.read_exact(&mut more).ok()?;
        length = u16::from_be_bytes(more).into();
    }
    let mut mask = [0; 4];
    from.read_exact(&mut mask).ok()?;
    let mut text = vec![0; length];
    from.read_exact(&mut text).ok()?;
    for (i, b) in text.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    Some((head[0] & 15, text))
}

fn send(to: &mut TcpStream, kind: u8, text: &[u8]) -> std::io::Result<()> {
    let mut all = vec![128 | kind];
    if text.len() < 126 {
        all.push(text.len() as u8);
    } else {
        all.push(126);
        all.extend((text.len() as u16).to_be_bytes());
    }
    all.extend(text);
    to.write_all(&all)
}

fn sha1(text: &[u8]) -> [u8; 20] {
    let mut sum = [0; 20];
    let (none, size) = (ptr::null_mut(), text.len() as u32);
    // SAFETY: Windows only reads `text` and fills in the 20 bytes.
    let status = unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, none, 0, text.as_ptr(), size, sum.as_mut_ptr(), 20) };
    assert_eq!(status, 0);
    sum
}

/// Only for 20 bytes, which always end with one "=".
fn base64(bytes: &[u8; 20]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits: Vec<u8> = bytes.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect();
    let letters = bits.chunks(6).map(|six| {
        let n = (0..6).fold(0, |n, i| n << 1 | six.get(i).copied().unwrap_or(0));
        LETTERS[usize::from(n)] as char
    });
    letters.chain(['=']).collect()
}
