//! The named pipe of Windows. It is not on the network, and its access list has the user of this process and nobody else.

use crate::connection::{Connection, Handler};
use crate::ends::Ends;
use crate::message::{Hello, Refused};
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT};
use windows::Win32::Security::{GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const PREFIX: &str = r"\\.\pipe\";
/// Names another pipe, for tests and scratch copies: a full name, starting with `\\.\pipe\`.
pub const PIPE_VARIABLE: &str = "MANTEL_PIPE";
/// What Windows keeps for a side that is not reading at the moment.
const BUFFER: u32 = 64 * 1024;
/// How long a side may take for its hello.
pub const HELLO_TIME: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipeName(String);

impl PipeName {
    /// The one that Core has for this user, or the one in `MANTEL_PIPE`.
    pub fn current() -> io::Result<PipeName> {
        match std::env::var(PIPE_VARIABLE) {
            Ok(name) => Self::named(&name),
            Err(_) => Ok(PipeName(format!("{PREFIX}mantel-{}", user_sid()?))),
        }
    }

    /// Any name on this computer. One with another computer in it would go over the network, so it is refused.
    pub fn named(full: &str) -> io::Result<PipeName> {
        let tail = full.strip_prefix(PREFIX).filter(|t| !t.is_empty() && t.len() <= 200 && !t.contains(['\\', '/']));
        tail.map(|_| PipeName(full.into())).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not the name of a pipe on this computer"))
    }

    /// Another pipe of this user, for a module with a helper that Core does not start.
    pub fn of_user(what: &str) -> io::Result<PipeName> {
        Self::named(&format!("{PREFIX}{what}-{}", user_sid()?))
    }

    /// A name that nothing else has, for a test.
    pub fn for_test(what: &str) -> PipeName {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        PipeName(format!("{PREFIX}mantel-test-{what}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The event that says somebody listens now.
    fn event(&self) -> HSTRING {
        HSTRING::from(format!(r"Local\{}-up", &self.0[PREFIX.len()..]))
    }
}

/// The error with the number that `io::Error` knows, so that its kind is right.
fn os(e: windows::core::Error) -> io::Error {
    WIN32_ERROR::from_error(&e).map_or_else(|| io::Error::other(e.message()), |w| io::Error::from_raw_os_error(w.0 as i32))
}

fn is(e: &windows::core::Error, code: WIN32_ERROR) -> bool {
    WIN32_ERROR::from_error(e) == Some(code)
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn owned(h: HANDLE) -> OwnedHandle {
    // SAFETY: only called with a handle that was just made and that nobody else closes.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

/// Memory that Windows allocated for us.
struct Local(HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: every use of this type holds memory whose documentation says LocalFree.
        unsafe { LocalFree(Some(self.0)) };
    }
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: the caller's SID is valid; the text is ours to free.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text).map_err(os)?;
        let _free = Local(HLOCAL(text.0.cast()));
        text.to_string().map_err(io::Error::other)
    }
}

fn user_sid() -> io::Result<String> {
    // SAFETY: the buffer is aligned for the structure, as large as Windows asked for, and outlives the SID in it.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(os)?;
        let token = owned(token);
        let mut size = 0;
        let _ = GetTokenInformation(raw(&token), TokenUser, None, 0, &mut size);
        let mut buf = vec![0u64; (size as usize).div_ceil(8).max(1)];
        GetTokenInformation(raw(&token), TokenUser, Some(buf.as_mut_ptr().cast()), size, &mut size).map_err(os)?;
        sid_text((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// Owner and full access for this user; for everybody else, administrators included, nothing.
struct OnlyMe(Local);

impl OnlyMe {
    fn new() -> io::Result<OnlyMe> {
        let sid = user_sid()?;
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text lives through the call; the descriptor is ours to free.
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(format!("O:{sid}D:P(A;;GA;;;{sid})")), SDDL_REVISION_1, &mut sd, None) }.map_err(os)?;
        Ok(OnlyMe(Local(HLOCAL(sd.0))))
    }
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0 .0 .0, bInheritHandle: false.into() }
    }
}

/// Stays set until it is reset.
struct Event(OwnedHandle);

impl Event {
    fn new() -> io::Result<Event> {
        // SAFETY: no pointers but an empty name.
        unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map(|h| Event(owned(h))).map_err(os)
    }
    fn named(name: &PipeName) -> io::Result<Event> {
        let me = OnlyMe::new()?;
        // SAFETY: the attributes and the name live through the call.
        unsafe { CreateEventW(Some(&me.attributes()), true, false, &name.event()) }.map(|h| Event(owned(h))).map_err(os)
    }
    fn set(&self) {
        // SAFETY: the handle is open as long as we are.
        let _ = unsafe { SetEvent(raw(&self.0)) };
    }
    fn reset(&self) {
        // SAFETY: as above.
        let _ = unsafe { ResetEvent(raw(&self.0)) };
    }
    fn is_set(&self) -> bool {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(raw(&self.0), 0) == WAIT_OBJECT_0 }
    }
}

/// Ends something that waits on another thread. Stays ended.
#[derive(Clone)]
pub struct Stopper(Arc<Event>);

impl Stopper {
    pub fn new() -> io::Result<Stopper> {
        Event::new().map(|e| Stopper(Arc::new(e)))
    }
    pub fn stop(&self) {
        self.0.set();
    }
    pub fn is_stopped(&self) -> bool {
        self.0.is_set()
    }
}

/// One end of a pipe. Reading and writing at the same time needs overlapped calls: with plain ones Windows lets a write
/// wait for the read that is already waiting.
pub struct PipeStream {
    handle: Arc<OwnedHandle>,
    stop: Stopper,
}

impl PipeStream {
    fn new(handle: OwnedHandle) -> io::Result<PipeStream> {
        Ok(PipeStream { handle: Arc::new(handle), stop: Stopper::new()? })
    }

    pub fn ends(self) -> io::Result<Ends> {
        let half = || Ok::<_, io::Error>(Half { handle: self.handle.clone(), stop: self.stop.clone(), event: Event::new()? });
        let (read, write) = (half()?, half()?);
        // Holds no handle: the pipe has to close once both halves are gone, whoever still has a connection.
        let stop = self.stop.clone();
        Ok(Ends { read: Box::new(read), write: Box::new(write), close: Arc::new(move || stop.stop()) })
    }

    /// The process at the other end, for whoever accepted it.
    pub fn client_process(&self) -> io::Result<u32> {
        let mut id = 0;
        // SAFETY: the handle is open.
        unsafe { GetNamedPipeClientProcessId(raw(&self.handle), &mut id) }.map_err(os)?;
        Ok(id)
    }
}

struct Half {
    handle: Arc<OwnedHandle>,
    stop: Stopper,
    event: Event,
}

/// Starts something overlapped and waits for it, or for `stop`.
fn overlapped(handle: &OwnedHandle, event: &Event, stop: &Stopper, begin: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>) -> io::Result<usize> {
    if stop.is_stopped() {
        return Err(io::ErrorKind::ConnectionAborted.into());
    }
    let mut o = OVERLAPPED { hEvent: raw(&event.0), ..Default::default() };
    let o: *mut OVERLAPPED = &mut o;
    if let Err(e) = begin(o) {
        if !is(&e, ERROR_IO_PENDING) {
            return Err(os(e));
        }
        // SAFETY: both handles are open.
        let woken = unsafe { WaitForMultipleObjects(&[raw(&event.0), raw(&stop.0 .0)], false, INFINITE) };
        if woken != WAIT_OBJECT_0 {
            // SAFETY: `o` belongs to a call on this handle.
            let _ = unsafe { CancelIoEx(raw(handle), Some(o)) };
        }
    }
    let mut n = 0;
    // SAFETY: this waits until Windows is done with `o` and the buffer, so neither is left to it afterwards.
    unsafe { GetOverlappedResult(raw(handle), o, &mut n, true) }.map_err(os)?;
    Ok(n as usize)
}

impl Read for Half {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: `overlapped` returns only when Windows no longer uses the buffer.
        let r = overlapped(&self.handle, &self.event, &self.stop, |o| unsafe { ReadFile(raw(&self.handle), Some(buf), None, Some(o)) });
        match r {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            r => r,
        }
    }
}

impl Write for Half {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // SAFETY: as above.
        overlapped(&self.handle, &self.event, &self.stop, |o| unsafe { WriteFile(raw(&self.handle), Some(buf), None, Some(o)) })
    }
    fn flush(&mut self) -> io::Result<()> {
        // FlushFileBuffers would wait until the other side has read everything.
        Ok(())
    }
}

pub struct Listener {
    name: PipeName,
    me: OnlyMe,
    /// There is always one ready, so that nobody who comes finds the pipe missing or busy for long.
    next: Option<OwnedHandle>,
    event: Event,
    stop: Stopper,
    up: Event,
}

// SAFETY: the security descriptor in it is only read, and every handle may be used from any thread.
unsafe impl Send for Listener {}

impl Listener {
    /// Fails with `AddrInUse` if somebody has the name already, such as another Core.
    pub fn bind(name: &PipeName) -> io::Result<Listener> {
        let me = OnlyMe::new()?;
        let next =
            instance(name, &me, true).map_err(|e| if e.kind() == io::ErrorKind::PermissionDenied { io::Error::new(io::ErrorKind::AddrInUse, "somebody listens on this pipe already") } else { e })?;
        let up = Event::named(name)?;
        up.set();
        Ok(Listener { name: name.clone(), me, next: Some(next), event: Event::new()?, stop: Stopper::new()?, up })
    }

    /// Ends `accept` for good.
    pub fn stopper(&self) -> Stopper {
        self.stop.clone()
    }

    pub fn accept(&mut self) -> io::Result<PipeStream> {
        loop {
            let handle = match self.next.take() {
                Some(h) => h,
                None => instance(&self.name, &self.me, false)?,
            };
            let connected = overlapped(&handle, &self.event, &self.stop, |o| {
                // SAFETY: `overlapped` waits until Windows is done with `o`.
                match unsafe { ConnectNamedPipe(raw(&handle), Some(o)) } {
                    // Came before we asked. Nothing was started, so the result has to be made up.
                    Err(e) if is(&e, ERROR_PIPE_CONNECTED) => {
                        unsafe { (*o).Internal = 0 };
                        Ok(())
                    }
                    r => r,
                }
            });
            // If it cannot be made now, the next call tries again.
            self.next = instance(&self.name, &self.me, false).ok();
            match connected {
                Ok(_) => return PipeStream::new(handle),
                // Came and left.
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.up.reset();
    }
}

fn instance(name: &PipeName, me: &OnlyMe, first: bool) -> io::Result<OwnedHandle> {
    let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { Default::default() };
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: the name and the attributes live through the call.
    let h = unsafe { CreateNamedPipeW(&HSTRING::from(name.as_str()), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first, mode, PIPE_UNLIMITED_INSTANCES, BUFFER, BUFFER, 0, Some(&me.attributes())) };
    if h.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(owned(h))
}

/// Connects to somebody who listens. `NotFound` at once if nobody does; `timeout` is only for one who is busy.
pub fn connect(name: &PipeName, timeout: Duration) -> io::Result<PipeStream> {
    let until = Instant::now() + timeout;
    let wide = HSTRING::from(name.as_str());
    // The other side may learn who we are, but not act as us.
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    loop {
        // SAFETY: the name lives through the call.
        match unsafe { CreateFileW(&wide, (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None) } {
            Ok(h) => {
                let handle = owned(h);
                check_owner(&handle)?;
                return PipeStream::new(handle);
            }
            Err(e) if is(&e, ERROR_PIPE_BUSY) => {
                let left = until.saturating_duration_since(Instant::now()).as_millis() as u32;
                if left == 0 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                // Whatever it says, the next try tells more. SAFETY: as above.
                let _ = unsafe { WaitNamedPipeW(&wide, left) };
            }
            Err(e) => return Err(os(e)),
        }
    }
}

/// Another user could have taken the name first and would then be told everything.
fn check_owner(handle: &OwnedHandle) -> io::Result<()> {
    let (mut owner, mut sd) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: the owner points into the descriptor, which is freed after it was read.
    let theirs = unsafe {
        GetSecurityInfo(raw(handle), SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut sd)).ok().map_err(os)?;
        let _free = Local(HLOCAL(sd.0));
        sid_text(owner)?
    };
    if theirs != user_sid()? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe belongs to another user"));
    }
    Ok(())
}

/// Connects as soon as somebody listens, and sleeps until then: whoever listens sets an event. Meant for the bar, which is there before Core and after it.
pub fn connect_when_up(name: &PipeName, stop: &Stopper) -> io::Result<PipeStream> {
    // Not kept beyond this call: if Core dies, the event has to go with it.
    let up = Event::named(name)?;
    let mut stale = false;
    loop {
        if stop.is_stopped() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        match connect(name, HELLO_TIME) {
            Err(e) if e.kind() == io::ErrorKind::TimedOut => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            other => return other,
        }
        if up.is_set() && !stale {
            // Left over from one that died while we held the event. Then look once more: one may have come just before the reset.
            up.reset();
            stale = true;
            continue;
        }
        stale = false;
        // SAFETY: both handles are open.
        unsafe { WaitForMultipleObjects(&[raw(&up.0), raw(&stop.0 .0)], false, INFINITE) };
    }
}

pub type Admit = dyn Fn(&Hello, u32) -> Result<Arc<dyn Handler>, Refused> + Send + Sync;

/// Accepts whoever comes, each on threads of its own. Dropping it stops that; conversations that run go on.
pub struct Server {
    stop: Stopper,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    /// `admit` gets the hello and the process it came from.
    pub fn start(mut listener: Listener, ours: Hello, admit: Arc<Admit>) -> io::Result<Server> {
        let stop = listener.stopper();
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("mantel accept".into()).spawn(move || {
            while !stopped.is_stopped() {
                let Ok(stream) = listener.accept() else {
                    // Out of memory or handles. Trying again without a pause would not help.
                    if !stopped.is_stopped() {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    continue;
                };
                let (ours, admit) = (ours.clone(), admit.clone());
                // Somebody who says nothing keeps only this thread, and not for long.
                let _ = std::thread::Builder::new().name("mantel hello".into()).spawn(move || {
                    let process = stream.client_process().unwrap_or(0);
                    if let Ok(ends) = stream.ends() {
                        let _ = Connection::accept(ends, &ours, HELLO_TIME, |hello| admit(hello, process));
                    }
                });
            }
        })?;
        Ok(Server { stop, thread: Some(thread) })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows::Win32::Security::DACL_SECURITY_INFORMATION;

    /// Asks Windows what the pipe has, not us what we wanted.
    #[test]
    fn pipe_lets_in_this_user_only() {
        let name = PipeName::for_test("access");
        let listener = Listener::bind(&name).unwrap();
        let text = unsafe {
            let (mut sd, mut text) = (PSECURITY_DESCRIPTOR::default(), PWSTR::null());
            let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
            GetSecurityInfo(raw(listener.next.as_ref().unwrap()), SE_KERNEL_OBJECT, what, None, None, None, None, Some(&mut sd)).ok().unwrap();
            let _sd = Local(HLOCAL(sd.0));
            ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, what, &mut text, None).unwrap();
            let _text = Local(HLOCAL(text.0.cast()));
            text.to_string().unwrap()
        };
        let me = user_sid().unwrap();
        assert!(text.starts_with(&format!("O:{me}D:P(A;;")), "{text}");
        assert!(text.ends_with(&format!(";;;{me})")) && text.matches("(A;").count() == 1 && text.matches('(').count() == 1, "{text}");
    }
}
