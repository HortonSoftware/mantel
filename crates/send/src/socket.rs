//! One web socket through WinHTTP, which knows the certificates and the proxy of this computer. Messages are read on one thread and
//! sent from another; a third may cut it at any time.

use crate::lock;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Far more than any message of the mailbox.
const MOST: usize = 1024 * 1024;
const RESOLVE_MS: i32 = 10_000;
const CONNECT_MS: i32 = 15_000;
const TALK_MS: i32 = 20_000;
/// WinHTTP asks the server by itself whether it is still there, so that a line that has died is noticed, and routers keep it.
const PING_MS: u32 = 30_000;

/// The line is gone, or there never was one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

struct Handle(*mut c_void);
// SAFETY: handles of WinHTTP may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: open, and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}
fn handle(h: *mut c_void) -> Result<Handle, Lost> {
    (!h.is_null()).then_some(Handle(h)).ok_or(Lost)
}

#[derive(Debug, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
    path: String,
    secure: bool,
}
impl Target {
    fn local(&self) -> bool {
        self.host == "127.0.0.1"
    }
}

fn target(url: &str) -> Option<Target> {
    let (secure, rest) = match url.strip_prefix("wss://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("ws://")?),
    };
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0)?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let fine = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
    let good = !host.is_empty() && host.chars().all(fine) && path.chars().all(|c| c.is_ascii_graphic());
    good.then(|| Target { host: host.into(), port, path: if path.is_empty() { "/".into() } else { path.into() }, secure })
}
/// Whether this can be the address of a mailbox server.
pub fn good(url: &str) -> bool {
    target(url).is_some()
}

/// What was opened first is closed last.
struct Line {
    socket: Handle,
    _connection: Handle,
    _session: Handle,
}

/// Gone once it is cut.
#[derive(Default)]
pub struct Socket {
    line: Mutex<Option<Line>>,
    /// Handles while it is being opened, so that this can be cut as well: closing one ends what waits on it.
    opening: Mutex<Option<usize>>,
    cut: Mutex<bool>,
}

impl Socket {
    /// Waits until the server has answered.
    pub fn open(&self, url: &str) -> Result<(), Lost> {
        let to = target(url).ok_or(Lost)?;
        let access = if to.local() { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
        // SAFETY: the handles are open, and everything that is handed over lives through each call, because nothing runs in the background.
        unsafe {
            let session = handle(WinHttpOpen(w!("Mantel"), access, PCWSTR::null(), PCWSTR::null(), 0))?;
            WinHttpSetTimeouts(session.0, RESOLVE_MS, CONNECT_MS, TALK_MS, TALK_MS).map_err(|_| Lost)?;
            let connection = handle(WinHttpConnect(session.0, &HSTRING::from(&to.host), to.port, 0))?;
            let flags = if to.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let request = WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(&to.path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
            if request.is_null() {
                return Err(Lost);
            }
            {
                let cut = lock(&self.cut);
                if *cut {
                    drop(Handle(request));
                    return Err(Lost);
                }
                *lock(&self.opening) = Some(request as usize);
            }
            let asked = (|| {
                // Windows must not sign in there with the name of the person.
                let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
                WinHttpSetOption(Some(request), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes()))?;
                WinHttpSetOption(Some(request), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)?;
                WinHttpSendRequest(request, None, None, 0, 0, 0)?;
                WinHttpReceiveResponse(request, std::ptr::null_mut())?;
                // From here on the other side may be silent for hours.
                WinHttpSetOption(Some(request), WINHTTP_OPTION_RECEIVE_TIMEOUT, Some(&u32::MAX.to_ne_bytes()))
            })();
            // Whoever takes it out closes it, and that is done once.
            let request = lock(&self.opening).take().map(|h| Handle(h as *mut c_void)).ok_or(Lost)?;
            asked.map_err(|_| Lost)?;
            // Null unless the server has agreed to a web socket.
            let socket = handle(WinHttpWebSocketCompleteUpgrade(request.0, None))?;
            let _ = WinHttpSetOption(Some(socket.0), WINHTTP_OPTION_WEB_SOCKET_KEEPALIVE_INTERVAL, Some(&PING_MS.to_ne_bytes()));
            let cut = lock(&self.cut);
            if *cut {
                return Err(Lost);
            }
            *lock(&self.line) = Some(Line { socket, _connection: connection, _session: session });
            Ok(())
        }
    }
    fn raw(&self) -> Result<*mut c_void, Lost> {
        lock(&self.line).as_ref().map(|l| l.socket.0).ok_or(Lost)
    }
    #[cfg(test)]
    pub fn stands(&self) -> bool {
        self.raw().is_ok()
    }
    /// Waits for the next message. For one thread only.
    pub fn read(&self) -> Result<Vec<u8>, Lost> {
        let socket = self.raw()?;
        let (mut all, mut part) = (vec![], vec![0u8; 16 * 1024]);
        loop {
            let (mut got, mut kind) = (0u32, WINHTTP_WEB_SOCKET_BUFFER_TYPE::default());
            // SAFETY: the buffer is ours. If the socket is cut while this waits, WinHTTP ends the wait with an error.
            let e = unsafe { WinHttpWebSocketReceive(socket, part.as_mut_ptr().cast(), part.len() as u32, &mut got, &mut kind) };
            if e != 0 || kind == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE || all.len() + got as usize > MOST {
                return Err(Lost);
            }
            all.extend_from_slice(&part[..got as usize]);
            if [WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE].contains(&kind) {
                return Ok(all);
            }
        }
    }
    /// For one thread only.
    pub fn send(&self, message: &[u8]) -> Result<(), Lost> {
        let socket = self.raw()?;
        // The documents want binary messages.
        // SAFETY: the bytes live through the call.
        let e = unsafe { WinHttpWebSocketSend(socket, WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, Some(message)) };
        (e == 0).then_some(()).ok_or(Lost)
    }
    /// Ends whatever waits on it, at once.
    pub fn cut(&self) {
        *lock(&self.cut) = true;
        drop(lock(&self.opening).take().map(|h| Handle(h as *mut c_void)));
        let line = lock(&self.line).take();
        drop(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_taken_apart() {
        let t = |host: &str, port, path: &str, secure| Some(Target { host: host.into(), port, path: path.into(), secure });
        assert_eq!(target("ws://mailbox.example.com:4000/v1"), t("mailbox.example.com", 4000, "/v1", false));
        assert_eq!(target("wss://mailbox.example.com"), t("mailbox.example.com", 443, "/", true));
        for url in ["", "http://example.com/", "ws://", "ws://me@example.com/", "ws://example.com:0/", "ws://example.com:99999/", "ws://a b/", "ws://example.com/a b"] {
            assert_eq!(target(url), None, "{url}");
        }
    }
}
