//! A WebSocket, made by Windows itself (WinHTTP). One thread can receive
//! while another one sends.

use std::io;

use windows_sys::Win32::Networking::WinHttp::*;

use super::http::{error, Exchange, Handle, Kind, Response, PATIENCE};

pub struct Socket {
    socket: Handle,
    // These have to stay open just as long, and close after it.
    _connection: Handle,
    _session: Handle,
}

// SAFETY: WinHTTP's handles can be used by every thread, and it allows one
// thread to receive while another one sends.
unsafe impl Send for Socket {}
unsafe impl Sync for Socket {}

pub enum Connected {
    Yes(Socket),
    /// The server had another answer.
    No(Response),
}

#[derive(Debug, PartialEq)]
pub enum Received {
    Text(String),
    /// The other side closed it, with this number.
    Closed(u16),
}

fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        return Ok(());
    }
    Err(error(code))
}

impl Socket {
    pub fn open(url: &str, headers: &[(&str, &str)]) -> io::Result<Connected> {
        let exchange = Exchange::start("GET", url, headers, &[], PATIENCE, Kind::WebSocket)?;
        if exchange.head()?.status != 101 {
            return exchange.response(64 << 10).map(Connected::No);
        }
        // SAFETY: the server agreed to the upgrade, and the request can close
        // after that.
        let socket = Handle::new(unsafe { WinHttpWebSocketCompleteUpgrade(exchange.request.0, 0) })?;
        Ok(Connected::Yes(Socket {
            socket,
            _connection: exchange.connection,
            _session: exchange.session,
        }))
    }

    pub fn send(&self, text: &str) -> io::Result<()> {
        let kind = WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE;
        // SAFETY: Windows only reads the text, which is this long.
        check(unsafe { WinHttpWebSocketSend(self.socket.0, kind, text.as_ptr().cast(), text.len() as u32) })
    }

    /// Waits for the next message, however long that takes. When the network is
    /// gone, this only fails after something was sent.
    pub fn receive(&self) -> io::Result<Received> {
        const MOST: usize = 64 << 10;
        let mut all = Vec::new();
        let mut part = [0u8; 4096];
        loop {
            let (mut size, mut kind) = (0, 0);
            // SAFETY: Windows fills in at most this many bytes.
            check(unsafe {
                WinHttpWebSocketReceive(
                    self.socket.0,
                    part.as_mut_ptr().cast(),
                    part.len() as u32,
                    &mut size,
                    &mut kind,
                )
            })?;
            if kind == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                return Ok(Received::Closed(self.why_closed()));
            }
            all.extend_from_slice(&part[..size as usize]);
            if all.len() > MOST {
                return Err(io::Error::other("the message is too big"));
            }
            // Otherwise there's more of it.
            if kind == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE || kind == WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE {
                return Ok(Received::Text(String::from_utf8_lossy(&all).into_owned()));
            }
        }
    }

    fn why_closed(&self) -> u16 {
        let (mut status, mut reason, mut size) = (0, [0u8; 123], 0);
        // SAFETY: a reason never has more than 123 bytes.
        unsafe { WinHttpWebSocketQueryCloseStatus(self.socket.0, &mut status, reason.as_mut_ptr().cast(), 123, &mut size) };
        status
    }

    /// Says goodbye. The other side answers, which ends `receive`.
    pub fn shut_down(&self) {
        // SAFETY: there's no reason to say, so no text is read.
        unsafe { WinHttpWebSocketShutdown(self.socket.0, 1000, std::ptr::null(), 0) };
    }
}
