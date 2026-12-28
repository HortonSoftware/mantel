//! HTTPS through WinHTTP, which knows the certificates and the proxy of this computer. One request at a time, on the thread that asks.

use std::ffi::c_void;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::Networking::WinHttp::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

/// No `Debug`: the headers hold a token.
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Response {
    pub status: u16,
    pub retry_after: Option<String>,
    pub date: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    /// There was no way to Google, so nothing was asked.
    Unreachable,
    /// It may have been asked. The answer did not come.
    Lost,
}

pub trait Web: Send + Sync {
    fn send(&self, request: &Request) -> Result<Response, NetError>;
}

/// More than any answer we ask for.
const MOST: usize = 16 * 1024 * 1024;
const RESOLVE_MS: i32 = 10_000;
const CONNECT_MS: i32 = 15_000;
const TALK_MS: i32 = 30_000;

pub(crate) struct Handle(pub(crate) *mut c_void);
// SAFETY: handles of WinHTTP may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: open, and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}
pub(crate) fn handle(h: *mut c_void) -> Result<Handle, NetError> {
    // Nothing has left the computer yet when a handle cannot be made.
    (!h.is_null()).then_some(Handle(h)).ok_or(NetError::Unreachable)
}

/// Keeps a connection open between reads that follow each other.
#[derive(Default)]
pub struct WinHttp(std::sync::OnceLock<Handle>);

fn session(local: bool) -> Result<Handle, NetError> {
    let access = if local { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
    // SAFETY: plain calls; the option is a number of four bytes.
    unsafe {
        let s = handle(WinHttpOpen(w!("Mantel"), access, PCWSTR::null(), PCWSTR::null(), 0))?;
        let _ = WinHttpSetTimeouts(s.0, RESOLVE_MS, CONNECT_MS, TALK_MS, TALK_MS);
        // Compressed answers, undone by Windows. Without it they are only larger.
        let _ = WinHttpSetOption(Some(s.0), WINHTTP_OPTION_DECOMPRESSION, Some(&3u32.to_ne_bytes()));
        Ok(s)
    }
}

struct Target {
    host: String,
    port: u16,
    path: String,
    local: bool,
}

/// Plain HTTP only goes to this computer, whatever an address says. That is for tests.
fn target(url: &str) -> Option<Target> {
    let (local, rest) = match url.strip_prefix("https://") {
        Some(r) => (false, r),
        None => (true, url.strip_prefix("http://")?),
    };
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let path = if path.is_empty() { "/" } else { path };
    let (host, port) = if local { host.split_once(':').filter(|h| h.0 == "127.0.0.1").and_then(|(h, p)| Some((h, p.parse().ok()?)))? } else { (host, 443) };
    // Neither a port nor a name in front of the host belongs into an address of Google.
    (!host.is_empty() && !host.contains([':', '@'])).then(|| Target { host: host.into(), port, path: path.into(), local })
}

fn header(request: &Handle, which: u32) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the size is that of the buffer, in bytes.
    unsafe { WinHttpQueryHeaders(request.0, which, PCWSTR::null(), Some(buffer.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    String::from_utf16(&buffer[..(size as usize / 2).min(buffer.len())]).ok()
}

impl Web for WinHttp {
    fn send(&self, r: &Request) -> Result<Response, NetError> {
        let to = target(&r.url).ok_or(NetError::Unreachable)?;
        // A change gets a connection of its own. On one that was kept open and is dead by now, nobody could say whether it arrived.
        let own;
        let session = if r.method == Method::Get {
            if self.0.get().is_none() {
                let _ = self.0.set(session(to.local)?);
            }
            self.0.get().ok_or(NetError::Unreachable)?
        } else {
            own = session(to.local)?;
            &own
        };
        let verb = match r.method {
            Method::Get => w!("GET"),
            Method::Post => w!("POST"),
            Method::Patch => w!("PATCH"),
            Method::Delete => w!("DELETE"),
        };
        let secure = if to.local { WINHTTP_OPEN_REQUEST_FLAGS(0) } else { WINHTTP_FLAG_SECURE };
        let headers: Vec<u16> = r.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>().encode_utf16().collect();
        // SAFETY: the handles are open, and everything that is handed over lives until the answer is here, because nothing runs in the background.
        unsafe {
            let connection = handle(WinHttpConnect(session.0, &HSTRING::from(&to.host), to.port, 0))?;
            // What is escaped already must not be escaped again.
            let request = handle(WinHttpOpenRequest(connection.0, verb, &HSTRING::from(&to.path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), secure | WINHTTP_FLAG_ESCAPE_DISABLE))?;
            // A token must not follow to another address, and Windows must not sign in with the name of the person.
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes())).map_err(|_| NetError::Unreachable)?;
            let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes())).map_err(|_| NetError::Unreachable)?;
            let body = (!r.body.is_empty()).then_some(r.body.as_ptr().cast());
            let size = r.body.len() as u32;
            WinHttpSendRequest(request.0, (!headers.is_empty()).then_some(&headers[..]), body, size, size, 0).map_err(|e| {
                // Only for these is it sure that nobody was asked.
                let sure = [ERROR_WINHTTP_NAME_NOT_RESOLVED, ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_SECURE_FAILURE];
                if sure.iter().any(|s| WIN32_ERROR(*s).to_hresult() == e.code()) {
                    NetError::Unreachable
                } else {
                    NetError::Lost
                }
            })?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| NetError::Lost)?;
            let (mut status, mut size) = (0u32, 4u32);
            WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut())
                .map_err(|_| NetError::Lost)?;
            let mut body = Vec::new();
            let mut part = vec![0u8; 32 * 1024];
            loop {
                let mut got = 0u32;
                WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got).map_err(|_| NetError::Lost)?;
                if got == 0 {
                    break;
                }
                body.extend_from_slice(&part[..got as usize]);
                if body.len() > MOST {
                    return Err(NetError::Lost);
                }
            }
            Ok(Response { status: status as u16, retry_after: header(&request, WINHTTP_QUERY_RETRY_AFTER), date: header(&request, WINHTTP_QUERY_DATE), body })
        }
    }
}

/// For a part of an address: everything but letters, digits and four signs is escaped.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `a=1&b=2`, escaped, for an address or a form.
pub fn query(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", escape(k), escape(v))).collect::<Vec<_>>().join("&")
}

/// The other way round.
pub fn read_query(text: &str) -> Vec<(String, String)> {
    let plain = |s: &str| {
        let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
        while i < b.len() {
            let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
            match (b[i], hex(i + 1), hex(i + 2)) {
                (b'%', Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                (b'+', ..) => out.push(b' '),
                (c, ..) => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    text.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (plain(k), plain(v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_escaped_and_only_https_leaves_the_computer() {
        let pairs = [("a b", "x&y=z"), ("name", "Z\u{fc}rich +1")];
        assert_eq!(query(&pairs), "a%20b=x%26y%3Dz&name=Z%C3%BCrich%20%2B1");
        assert_eq!(read_query(&query(&pairs)), pairs.map(|(k, v)| (k.to_string(), v.to_string())));
        assert_eq!(read_query("a=%zz&b=1+2"), [("a".into(), "%zz".into()), ("b".into(), "1 2".into())]);
        assert!(target("https://example.com/x?y").is_some_and(|t| !t.local && t.port == 443 && t.path == "/x?y"));
        assert!(target("http://127.0.0.1:81").is_some_and(|t| t.local && t.path == "/"));
        for url in ["http://example.com/", "http://127.0.0.1.example.com:80/", "http://localhost:80/", "https://me@example.com/", "ftp://example.com/"] {
            assert!(target(url).is_none(), "{url}");
        }
    }
}
