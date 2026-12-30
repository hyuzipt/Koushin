//! Requests over the internet, made by Windows itself (WinHTTP). It uses the
//! computer's own certificates and proxy settings.

// i hate this shiiiiiiiiiiiiiiiiiiiiiiiiiit
use std::ffi::c_void;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use std::{io, ptr};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::System::Diagnostics::Debug::{
    FormatMessageW, FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_IGNORE_INSERTS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

use super::wide;
use crate::config;

pub struct Response {
    pub status: u32,
    headers: String,
    pub body: Vec<u8>,
}

impl Response {
    #[cfg(test)]
    pub fn new(status: u32, headers: &str, body: Vec<u8>) -> Response {
        Response {
            status,
            headers: headers.into(),
            body,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.headers.lines().filter_map(|l| l.split_once(':'));
        lines
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    }
}

pub fn post_json(url: &str, body: &[u8], headers: &[(&str, &str)]) -> io::Result<Response> {
    let mut all = vec![("Content-Type", "application/json"), ("Accept", "application/json")];
    all.extend_from_slice(headers);
    send("POST", url, &all, body, 16 << 20, PATIENCE)
}

/// The same for something big, which takes long to make.
pub fn post_big(url: &str, body: &[u8], headers: &[(&str, &str)]) -> io::Result<Response> {
    let mut all = vec![("Content-Type", "application/json"), ("Accept", "application/json")];
    all.extend_from_slice(headers);
    send("POST", url, &all, body, 64 << 20, 45_000)
}

pub fn post(url: &str) -> io::Result<Response> {
    send("POST", url, &[], &[], 64 << 10, PATIENCE)
}

/// Gets a page or a file of at most this many bytes.
pub fn get(url: &str, headers: &[(&str, &str)], most: usize) -> io::Result<Response> {
    send("GET", url, headers, &[], most, PATIENCE)
}

/// The same, but if it's somewhere else, it only says where.
pub fn get_here(url: &str, headers: &[(&str, &str)], most: usize) -> io::Result<Response> {
    Exchange::start("GET", url, headers, &[], PATIENCE, Kind::NoRedirects)?.response(most)
}

/// Gets a file, only from places that are `allowed`. `None` if it isn't there,
/// or has more than this many bytes.
pub fn download(url: &str, allowed: impl Fn(&str) -> bool, most: usize) -> io::Result<Option<Vec<u8>>> {
    let mut url = url.to_string();
    for _ in 0..5 {
        if !allowed(&url) {
            return Ok(None);
        }
        let exchange = Exchange::start("GET", &url, &[], &[], 20_000, Kind::NoRedirects)?;
        let head = exchange.head()?;
        match (head.status, head.header("Location")) {
            (200, _) if head.header("Content-Length").and_then(|n| n.parse().ok()) > Some(most) => return Ok(None),
            (200, _) => return exchange.response(most).map(|r| Some(r.body)),
            (404 | 410, _) => return Ok(None),
            (301..=308, Some(next)) => url = next.to_string(),
            (status, _) => return Err(io::Error::other(format!("the site answered {status}"))),
        }
    }
    Err(io::Error::other("too many redirects"))
}

/// Only asks if a page is there, for someone who's waiting for it.
pub fn status(url: &str) -> io::Result<u32> {
    send("HEAD", url, &[], &[], 0, 3000).map(|r| r.status)
}

/// Whether there's a server at this address at all. The body of the answer
/// doesn't matter, so nothing is asked.
pub fn answers(url: &str) -> bool {
    let Ok(address) = Address::read(url) else { return false };
    let all = (address.host, address.port).to_socket_addrs().into_iter().flatten();
    all.into_iter()
        .any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok())
}

struct Address<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

impl Address<'_> {
    fn read(url: &str) -> io::Result<Address<'_>> {
        let bad = |what| io::Error::new(io::ErrorKind::InvalidInput, what);
        let (secure, rest) = match url.split_once("://") {
            Some(("https", rest)) => (true, rest),
            Some(("http", rest)) => (false, rest),
            _ => return Err(bad("not a web address")),
        };
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match host.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| bad("not a port"))?),
            None => (host, if secure { 443 } else { 80 }),
        };
        Ok(Address {
            secure,
            host,
            port,
            path,
        })
    }
}

/// How long looking up the address, connecting, sending and each part of the
/// answer may take, in milliseconds.
pub(super) const PATIENCE: i32 = 8000;

/// A WinHTTP handle that closes itself.
pub(super) struct Handle(pub *mut c_void);

impl Handle {
    pub fn new(h: *mut c_void) -> io::Result<Handle> {
        if h.is_null() {
            return Err(last_error());
        }
        Ok(Handle(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it's open, and nothing else has it.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn last_error() -> io::Error {
    // SAFETY: only reads a number.
    error(unsafe { GetLastError() })
}

/// An error in words. WinHTTP has its own, which Windows doesn't find by
/// itself.
pub(super) fn error(code: u32) -> io::Error {
    if !(WINHTTP_ERROR_BASE..=WINHTTP_ERROR_LAST).contains(&code) {
        return io::Error::from_raw_os_error(code as i32);
    }
    let mut text = [0u16; 512];
    let how = FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_IGNORE_INSERTS;
    // SAFETY: WinHTTP is loaded, and Windows fills in at most 512 letters.
    let size = unsafe {
        let module = GetModuleHandleW(wide("winhttp.dll").as_ptr());
        FormatMessageW(how, module, code, 0, text.as_mut_ptr(), 512, ptr::null())
    };
    let text = String::from_utf16_lossy(&text[..size as usize]);
    io::Error::other(format!("{} ({code})", text.trim().trim_end_matches('.')))
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(last_error());
    }
    Ok(())
}

fn send(method: &str, url: &str, headers: &[(&str, &str)], body: &[u8], most: usize, patience: i32) -> io::Result<Response> {
    Exchange::start(method, url, headers, body, patience, Kind::Normal)?.response(most)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Normal,
    WebSocket,
    /// The answer can be that it's somewhere else.
    NoRedirects,
}

/// A request that has its answer, but not the body yet. The handles close in
/// this order.
pub(super) struct Exchange {
    pub request: Handle,
    pub connection: Handle,
    pub session: Handle,
}

impl Exchange {
    pub fn start(
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        patience: i32,
        kind: Kind,
    ) -> io::Result<Exchange> {
        let Address {
            secure,
            host,
            port,
            path,
        } = Address::read(url)?;
        let (host, path, method) = (wide(host), wide(path), wide(method));
        let agent = wide(&config::user_agent());
        let headers: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
        let headers = wide(&headers);

        // SAFETY: all text ends with a zero and lives until the end, and the
        // sizes are the real ones.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(session.0, patience, patience, patience, patience))?;
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
            let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
            let none = ptr::null();
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                method.as_ptr(),
                path.as_ptr(),
                none,
                none,
                ptr::null(),
                flags,
            ))?;
            if kind == Kind::WebSocket {
                check(WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
                    ptr::null(),
                    0,
                ))?;
            } else {
                // Only makes the answer smaller, so it doesn't matter if it fails.
                let zip = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
                WinHttpSetOption(request.0, WINHTTP_OPTION_DECOMPRESSION, ptr::from_ref(&zip).cast(), 4);
            }

            if kind == Kind::NoRedirects {
                let off = WINHTTP_DISABLE_REDIRECTS;
                let feature = WINHTTP_OPTION_DISABLE_FEATURE;
                check(WinHttpSetOption(request.0, feature, ptr::from_ref(&off).cast(), 4))?;
            }

            let (length, count) = (body.len() as u32, headers.len() as u32 - 1);
            check(WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                count,
                body.as_ptr().cast(),
                length,
                length,
                0,
            ))?;
            check(WinHttpReceiveResponse(request.0, ptr::null_mut()))?;
            Ok(Exchange {
                request,
                connection,
                session,
            })
        }
    }

    /// The answer without its body.
    pub fn head(&self) -> io::Result<Response> {
        // SAFETY: the request has its answer.
        let headers = unsafe { answer_headers(&self.request) }?;
        // "HTTP/1.1 200 OK"
        let status = headers.split(' ').nth(1).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        Ok(Response {
            status,
            headers,
            body: Vec::new(),
        })
    }

    /// All of it, if the body has at most this many bytes.
    pub fn response(&self, most: usize) -> io::Result<Response> {
        let mut response = self.head()?;
        let mut part = [0u8; 16 << 10];
        loop {
            let mut size = 0;
            // SAFETY: Windows fills in at most this many bytes.
            check(unsafe { WinHttpReadData(self.request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut size) })?;
            if size == 0 {
                return Ok(response);
            }
            if response.body.len() + size as usize > most {
                return Err(io::Error::other("the answer is too big"));
            }
            response.body.extend_from_slice(&part[..size as usize]);
        }
    }
}

/// SAFETY: the request must have its answer.
unsafe fn answer_headers(request: &Handle) -> io::Result<String> {
    let (all, none) = (WINHTTP_QUERY_RAW_HEADERS_CRLF, ptr::null_mut());
    let mut bytes = 0;
    WinHttpQueryHeaders(request.0, all, ptr::null(), none, &mut bytes, ptr::null_mut()); // only the size
    let mut text = vec![0u16; bytes as usize / 2 + 1];
    check(WinHttpQueryHeaders(
        request.0,
        all,
        ptr::null(),
        text.as_mut_ptr().cast(),
        &mut bytes,
        ptr::null_mut(),
    ))?;
    Ok(String::from_utf16_lossy(&text[..bytes as usize / 2]))
}
