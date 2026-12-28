//! A picture that a mail names in the web. Whoever wrote the mail chose the address and may own what answers there, so nothing said
//! by either is trusted.
//!
//! - The name is looked up here, once for each hop, and every address of it must be a public one. WinHTTP is then told to connect to
//!   exactly that address (`WINHTTP_OPTION_RESOLUTION_HOSTNAME`), so a name that changes in between changes nothing. The certificate must
//!   still be one for the name.
//! - HTTPS only, few redirects, each checked anew. No cookie, referrer, sign-in or proxy, and no name of this program.
//! - What came is known by its first bytes only.

use crate::http::{handle, Handle};
use mantel_protocol::item::host;
use mantel_protocol::page::MAX_PAGE_PICTURE;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Error, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_STORAGE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not an address in the public web, or its name leads somewhere else.
    Address,
    Redirects,
    /// Not a picture, or one of another kind.
    Kind,
    /// Too many bytes or pixels, or so few that it can only be there to be counted.
    Size,
    /// It took too long, or `stop` said so.
    Time,
    /// Nobody answered, or not with a picture.
    Answer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Such as `image/png`.
    pub kind: &'static str,
    pub bytes: Vec<u8>,
}

const REDIRECTS: usize = 3;
/// All together, with looking up names and redirects.
const TIME: Duration = Duration::from_secs(10);
/// One address that does not answer leaves time for the next.
const CONNECT_MS: i32 = 3_000;
const ADDRESSES: usize = 3;
/// How soon `stop` is seen.
const LOOK: Duration = Duration::from_millis(50);
/// Four bytes each once it is painted.
const PIXELS: u64 = 40_000_000;
/// What is not larger than this either way shows nothing.
const DOT: u32 = 3;

/// Of the SDK's `winhttp.h`, not in the `windows` crate.
const WINHTTP_OPTION_SERVER_CERT_CHAIN_BUILD_FLAGS: u32 = 148;
const WINHTTP_SERVER_CERT_CHAIN_DISABLE_AIA: u32 = 0x2000;

/// Blocks until it is here or refused, or `stop` says that nobody wants it any more.
pub fn fetch(address: &str, stop: &dyn Fn() -> bool) -> Result<Picture, Refused> {
    fetch_by(&Way { find: Arc::new(look_up), fits: public, port: 443, secure: true, time: TIME }, address, stop)
}

type Find = Arc<dyn Fn(&str) -> Vec<IpAddr> + Send + Sync>;

/// How the web is reached. Private, and only the tests in this file make another one than [`fetch`] does.
struct Way {
    find: Find,
    fits: fn(IpAddr) -> bool,
    port: u16,
    secure: bool,
    time: Duration,
}

fn look_up(name: &str) -> Vec<IpAddr> {
    (name, 443).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect()).unwrap_or_default()
}

fn fetch_by(way: &Way, address: &str, stop: &dyn Fn() -> bool) -> Result<Picture, Refused> {
    let until = Instant::now() + way.time;
    let mut at = Place::read(address).ok_or(Refused::Address)?;
    for _ in 0..=REDIRECTS {
        // Before the name is looked up, as that alone tells somebody.
        if stop() {
            return Err(Refused::Time);
        }
        let (tell, told) = channel();
        let (find, name) = (way.find.clone(), at.host.clone());
        // Windows cannot be told to stop looking up a name, so a slow one is left behind on a thread that ends by itself.
        std::thread::Builder::new().name("picture name".into()).spawn(move || tell.send(find(&name))).map_err(|_| Refused::Answer)?;
        let found = next(&told, until, stop)?;
        // One wrong address among good ones is no mistake but an attempt.
        if !found.iter().all(|ip| (way.fits)(*ip)) {
            return Err(Refused::Address);
        }
        match ask(way, &at, &in_turn(&found), until, stop)? {
            Said::Picture(bytes) => return check(bytes),
            Said::Elsewhere(to) => at = at.join(&to).ok_or(Refused::Address)?,
        }
    }
    Err(Refused::Redirects)
}

/// The first of each family before the others, as one family may not work here at all.
fn in_turn(found: &[IpAddr]) -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = found.first().copied().into_iter().collect();
    out.extend(found.iter().find(|ip| ip.is_ipv4() != found[0].is_ipv4()));
    for ip in found {
        if !out.contains(ip) {
            out.push(*ip);
        }
    }
    out.truncate(ADDRESSES);
    out
}

fn next<T>(told: &Receiver<T>, until: Instant, stop: &dyn Fn() -> bool) -> Result<T, Refused> {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stop() {
            return Err(Refused::Time);
        }
        match told.recv_timeout(left.min(LOOK)) {
            Ok(t) => return Ok(t),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Refused::Answer),
        }
    }
}

// ---- Addresses

/// An address in the web, always asked for with HTTPS.
#[derive(Debug, PartialEq)]
struct Place {
    host: String,
    /// With the query, without a fragment. Starts with `/`.
    path: String,
}

impl Place {
    fn read(address: &str) -> Option<Place> {
        let address = address.split('#').next()?;
        let name = host(address)?;
        let rest = &address[address.find("://")? + 3 + name.len()..];
        let path = if rest.starts_with('/') { without_dots(rest) } else { format!("/{rest}") };
        Some(Place { host: name.to_ascii_lowercase(), path })
    }

    /// Where a `Location` leads from here.
    fn join(&self, to: &str) -> Option<Place> {
        let to = to.trim_matches([' ', '\t']).split('#').next()?;
        let path = self.path.split('?').next()?;
        let scheme = to.split(['/', '?']).next()?.contains(':');
        let path = if scheme {
            return Place::read(to);
        } else if to.starts_with("//") {
            return Place::read(&format!("https:{to}"));
        } else if to.is_empty() {
            self.path.clone()
        } else if to.starts_with('/') {
            to.to_string()
        } else if to.starts_with('?') {
            format!("{path}{to}")
        } else {
            format!("{}{to}", &path[..=path.rfind('/')?])
        };
        Place::read(&format!("https://{}{}", self.host, path))
    }
}

/// `/a/../b` is `/b`.
fn without_dots(path: &str) -> String {
    let (path, query) = path.split_at(path.find('?').unwrap_or(path.len()));
    let mut out: Vec<&str> = Vec::new();
    let mut parts = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    while let Some(part) = parts.next() {
        if part == ".." {
            out.pop();
        }
        if part != "." && part != ".." {
            out.push(part);
        } else if parts.peek().is_none() {
            out.push("");
        }
    }
    format!("/{}{query}", out.join("/"))
}

/// Whether an address belongs to the public web. What is not known to is taken as private.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

/// By IANA's list of special addresses.
fn public_v4(ip: Ipv4Addr) -> bool {
    let of_nobody = match ip.octets() {
        [0 | 10 | 127, ..] | [169, 254, ..] | [192, 168, ..] => true,
        // Providers and private networks over the internet.
        [100, b, ..] => b & 0xc0 == 64,
        [172, b, ..] => b & 0xf0 == 16,
        // Protocols, examples, and the old way from 6 to 4.
        [192, 0, 0 | 2, _] | [192, 88, 99, _] | [198, 51, 100, _] | [203, 0, 113, _] => true,
        [198, b, ..] => b & 0xfe == 18,
        // Many at once, not given out, and all.
        [a, ..] => a >= 224,
    };
    !of_nobody
}

fn public_v6(ip: Ipv6Addr) -> bool {
    match ip.segments() {
        // Networks with IPv6 only write addresses of the older kind like this.
        [0x64, 0xff9b, 0, 0, 0, 0, a, b] => public_v4(Ipv4Addr::from((a as u32) << 16 | b as u32)),
        // Protocols (Teredo is one of them), examples, 6to4, and examples again.
        [0x2001, 0..=0x1ff, ..] | [0x2001, 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..] => false,
        // Only this eighth is given out. Loopback, link-local, private, multicast and all forms that hold one of version 4 lie outside.
        [a, ..] => a & 0xe000 == 0x2000,
    }
}

// ---- Asking

enum Said {
    Picture(Vec<u8>),
    Elsewhere(String),
}

/// What WinHTTP reports from its own threads.
enum Told {
    Sent,
    Head,
    Read(usize),
    Failed(u32),
}

const PART: usize = 32 * 1024;

/// What WinHTTP writes to while it works. It holds a count of its own until its last word, so nothing goes away under it when we give up.
struct Talk {
    tell: Sender<Told>,
    part: UnsafeCell<[u8; PART]>,
}
// SAFETY: `part` is written by WinHTTP between a call to read and its answer, and read by us only after that answer.
unsafe impl Send for Talk {}
unsafe impl Sync for Talk {}

unsafe extern "system" fn hear(_: *mut c_void, context: usize, what: u32, about: *mut c_void, size: u32) {
    let talk = context as *const Talk;
    if talk.is_null() {
        return;
    }
    // SAFETY: the count given to WinHTTP is dropped only with its last word, and `about` is what the documentation says for each of these.
    unsafe {
        let told = match what {
            WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Told::Sent,
            WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Told::Head,
            WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Told::Read(size as usize),
            WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Told::Failed((*about.cast::<WINHTTP_ASYNC_RESULT>()).dwError),
            WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => return drop(Arc::from_raw(talk)),
            _ => return,
        };
        // Nobody may be waiting any more.
        let _ = (*talk).tell.send(told);
    }
}

fn number(request: &Handle, option: u32, value: u32) -> Result<(), Refused> {
    // SAFETY: the handle is open, and the options used here are numbers of four bytes.
    unsafe { WinHttpSetOption(Some(request.0), option, Some(&value.to_ne_bytes())) }.map_err(|_| Refused::Answer)
}

fn header(request: &Handle, which: u32) -> Option<String> {
    // More than an address may have.
    let mut buffer = [0u16; 2100];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the size is that of the buffer, in bytes.
    unsafe { WinHttpQueryHeaders(request.0, which, PCWSTR::null(), Some(buffer.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    String::from_utf16(buffer.get(..size as usize / 2)?).ok()
}

/// The other end of the connection, as Windows has it.
fn connected_to(request: &Handle) -> Option<IpAddr> {
    let mut info = WINHTTP_CONNECTION_INFO { cbSize: size_of::<WINHTTP_CONNECTION_INFO>() as u32, ..Default::default() };
    let mut size = info.cbSize;
    // SAFETY: the size is that of the structure.
    unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_CONNECTION_INFO, Some((&raw mut info).cast()), &mut size) }.ok()?;
    let from: SOCKADDR_STORAGE = info.RemoteAddress;
    // SAFETY: the family says which of the two it is, and both are smaller.
    unsafe {
        let ip: IpAddr = match from.ss_family {
            AF_INET => Ipv4Addr::from((*(&raw const from).cast::<SOCKADDR_IN>()).sin_addr).into(),
            AF_INET6 => Ipv6Addr::from((*(&raw const from).cast::<SOCKADDR_IN6>()).sin6_addr).into(),
            _ => return None,
        };
        Some(ip.to_canonical())
    }
}

/// Asks at the first of these addresses that can be reached.
fn ask(way: &Way, at: &Place, ips: &[IpAddr], until: Instant, stop: &dyn Fn() -> bool) -> Result<Said, Refused> {
    for ip in ips {
        if let Some(said) = ask_at(way, at, *ip, until, stop)? {
            return Ok(said);
        }
    }
    Err(Refused::Answer)
}

/// None: there was no connection.
fn ask_at(way: &Way, at: &Place, ip: IpAddr, until: Instant, stop: &dyn Fn() -> bool) -> Result<Option<Said>, Refused> {
    let made = |h| handle(h).map_err(|_| Refused::Answer);
    let failed = |_: Error| Refused::Answer;
    let (tell, told) = channel();
    let talk = Arc::new(Talk { tell, part: UnsafeCell::new([0; PART]) });
    let secure = if way.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    // SAFETY: the handles are open until the end of this function and are closed with the request first. What WinHTTP still needs after a
    // call has returned is in `talk`, or is copied by it.
    unsafe {
        // Asynchronous, because a call that waits must not be broken off. The session is new, so no connection to another address is taken again.
        let session = made(WinHttpOpen(w!("Mozilla/5.0"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), WINHTTP_FLAG_ASYNC))?;
        // Older versions of Windows do not know it. There the connection is not kept (below), so none can be shared either.
        let _ = number(&session, WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1);
        let most = way.time.as_millis() as i32;
        WinHttpSetTimeouts(session.0, most, CONNECT_MS, most, most).map_err(failed)?;
        let connection = made(WinHttpConnect(session.0, &HSTRING::from(&at.host), way.port, 0))?;
        // What is escaped already must not be escaped again.
        let request = made(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(&at.path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), secure | WINHTTP_FLAG_ESCAPE_DISABLE))?;

        // Each of these must hold, or nothing is asked.
        number(&request, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
        number(&request, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_KEEP_ALIVE)?;
        number(&request, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH)?;
        // A certificate can name an address where its issuer is found, and Windows would ask there, at home as well. Only known with HTTPS.
        if way.secure {
            number(&request, WINHTTP_OPTION_SERVER_CERT_CHAIN_BUILD_FLAGS, WINHTTP_SERVER_CERT_CHAIN_DISABLE_AIA)?;
        }
        // The documentation leaves open whether the length counts letters or bytes. The rest of the array is zero, so both are right.
        let mut pin = [0u8; 256];
        let text = ip.to_string();
        for (to, from) in pin.chunks_exact_mut(2).zip(text.encode_utf16()) {
            to.copy_from_slice(&from.to_ne_bytes());
        }
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_RESOLUTION_HOSTNAME, Some(&pin[..(text.len() + 1) * 2])).map_err(failed)?;

        // Before the context: without a callback nobody would give the count back.
        let before = WinHttpSetStatusCallback(request.0, Some(hear), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
        if before.is_some_and(|b| b as usize == usize::MAX) {
            return Err(Refused::Answer);
        }
        let context = Arc::into_raw(talk.clone());
        if let Err(e) = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&(context as usize).to_ne_bytes())) {
            drop(Arc::from_raw(context));
            return Err(failed(e));
        }

        let accept: Vec<u16> = "Accept: image/png,image/jpeg,image/gif,image/webp\r\n".encode_utf16().collect();
        WinHttpSendRequest(request.0, Some(&accept), None, 0, 0, context as usize).map_err(failed)?;
        match next(&told, until, stop)? {
            Told::Sent => {}
            Told::Failed(ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_TIMEOUT) => return Ok(None),
            _ => return Err(Refused::Answer),
        }
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;
        let late = |e| if e == ERROR_WINHTTP_TIMEOUT { Refused::Time } else { Refused::Answer };
        match next(&told, until, stop)? {
            Told::Head => {}
            Told::Failed(e) => return Err(late(e)),
            _ => return Err(Refused::Answer),
        }
        // It was told where to connect to. If it did not listen, nothing of the answer is used.
        if connected_to(&request) != Some(ip.to_canonical()) {
            return Err(Refused::Address);
        }
        match header(&request, WINHTTP_QUERY_STATUS_CODE).as_deref() {
            Some("200") => {}
            Some("301" | "302" | "303" | "307" | "308") => return header(&request, WINHTTP_QUERY_LOCATION).map(|to| Some(Said::Elsewhere(to))).ok_or(Refused::Answer),
            _ => return Err(Refused::Answer),
        }
        let long = header(&request, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|l| l.trim().parse::<u64>().ok());
        if long.is_some_and(|l| l > MAX_PAGE_PICTURE as u64) {
            return Err(Refused::Size);
        }
        let mut bytes = Vec::new();
        loop {
            WinHttpReadData(request.0, talk.part.get().cast(), PART as u32, std::ptr::null_mut()).map_err(failed)?;
            let got = match next(&told, until, stop)? {
                Told::Read(got) => got.min(PART),
                Told::Failed(e) => return Err(late(e)),
                _ => return Err(Refused::Answer),
            };
            if got == 0 {
                break;
            }
            let part: &[u8; PART] = &*talk.part.get();
            bytes.extend_from_slice(&part[..got]);
            if bytes.len() > MAX_PAGE_PICTURE {
                return Err(Refused::Size);
            }
            // The rest of something else is not waited for.
            if bytes.len() >= FIRST && kind(&bytes).is_none() {
                return Err(Refused::Kind);
            }
        }
        if long.is_some_and(|l| l != bytes.len() as u64) {
            return Err(Refused::Answer);
        }
        Ok(Some(Said::Picture(bytes)))
    }
}

// ---- Pictures

/// So many bytes say what it is.
const FIRST: usize = 12;

/// What a picture is, by its first bytes. No SVG: that is a page of its own.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

fn check(bytes: Vec<u8>) -> Result<Picture, Refused> {
    let kind = kind(&bytes).ok_or(Refused::Kind)?;
    let (w, h) = size(&bytes).filter(|(w, h)| *w > 0 && *h > 0).ok_or(Refused::Kind)?;
    if (w <= DOT && h <= DOT) || w as u64 * h as u64 > PIXELS {
        return Err(Refused::Size);
    }
    Ok(Picture { kind, bytes })
}

/// How wide and high, from the header alone. A small file can say that it is huge, and whoever paints it would believe that.
fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    match kind(bytes)? {
        "image/png" => {
            let head = bytes.get(8..24)?.strip_prefix(b"\0\0\0\rIHDR")?;
            Some((u32::from_be_bytes(head[..4].try_into().ok()?), u32::from_be_bytes(head[4..].try_into().ok()?)))
        }
        "image/jpeg" => size_of_jpeg(bytes),
        "image/gif" => size_of_gif(bytes),
        _ => size_of_webp(bytes),
    }
}

fn low(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)
}
fn high(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn size_of_jpeg(b: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // Decoders look for the next mark too when something else lies in between.
        at += b.get(at..)?.iter().position(|x| *x == 0xff)?;
        at += b[at..].iter().position(|x| *x != 0xff)?;
        let mark = b[at];
        at += 1;
        match mark {
            // Not a mark, or one that nothing belongs to.
            0 | 1 | 0xd0..=0xd8 => {}
            // The picture begins, or ends, and nothing has said how large it is.
            0xd9 | 0xda => return None,
            0xc4 | 0xc8 | 0xcc => at += high(b, at)?.max(2) as usize,
            0xc0..=0xcf => return Some((high(b, at + 5)?, high(b, at + 3)?)),
            // A small copy of the picture is in one of these, and is jumped over with it.
            _ => at += high(b, at)?.max(2) as usize,
        }
    }
}

/// The largest of the screen and all its pictures, since browsers make room for a picture that is larger than the screen.
fn size_of_gif(b: &[u8]) -> Option<(u32, u32)> {
    let table = |flags: u8| if flags & 0x80 == 0 { 0 } else { 3usize << ((flags & 7) + 1) };
    let mut most = (low(b, 6)?, low(b, 8)?);
    let mut at = 13 + table(*b.get(10)?);
    loop {
        at += match b.get(at) {
            Some(0x21) => 2,
            Some(0x2c) => {
                let (Some(x), Some(y), Some(w), Some(h), Some(flags)) = (low(b, at + 1), low(b, at + 3), low(b, at + 5), low(b, at + 7), b.get(at + 9)) else { return Some(most) };
                most = (most.0.max(x + w), most.1.max(y + h));
                11 + table(*flags)
            }
            // The end, or cut off. What came until here is what can be shown.
            _ => return Some(most),
        };
        while let Some(n) = b.get(at) {
            at += 1 + *n as usize;
            if *n == 0 {
                break;
            }
        }
    }
}

fn size_of_webp(b: &[u8]) -> Option<(u32, u32)> {
    match b.get(12..16)? {
        b"VP8X" => {
            let three = |at: usize| Some(low(b, at)? | (*b.get(at + 2)? as u32) << 16);
            Some((three(24)? + 1, three(27)? + 1))
        }
        b"VP8 " => (b.get(23..26)? == [0x9d, 1, 0x2a]).then_some((low(b, 26)? & 0x3fff, low(b, 28)? & 0x3fff)),
        b"VP8L" if *b.get(20)? == 0x2f => {
            let bits = low(b, 21)? | low(b, 23)? << 16;
            Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
