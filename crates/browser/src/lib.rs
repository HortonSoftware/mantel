//! The one browser extension of Mantel, in `extension/`, and what every module needs that talks to it: how it gets here ([`native`]),
//! who is there ([`listen`]), and the window for the one step that nobody can do for the person ([`setup`]).
//!
//! Each module is a host of its own for the browser, with a program, a pipe and an entry in the registry. So one works without the other,
//! and the person loads and permits only one extension, whichever module has asked for it.
pub mod clip;
#[cfg(feature = "lab")]
pub mod lab;
pub mod native;
pub mod setup;

use mantel_protocol::ends::Ends;
use mantel_protocol::pipe::{Listener, Stopper};
use native::Host;
use serde_json::Value;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// A thread that panicked leaves nothing half done that would matter here.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One extension that is connected: there is one for each browser and profile.
pub struct Voice {
    write: Box<dyn Write + Send>,
    close: Arc<dyn Fn() + Send + Sync>,
    /// The process of the browser. 0: it cannot be found.
    pub browser: u32,
}
impl Voice {
    pub fn say(&mut self, v: Value) {
        // If it is gone, the thread that reads says so.
        let _ = native::write(&mut self.write, &v);
    }
    pub fn close(&self) {
        (self.close)();
    }
}

pub enum Heard {
    Come(u64, Voice),
    Said(u64, Value),
    Gone(u64),
}

/// Tells what the extensions say, on threads of its own, for as long as `tell` returns true. Fails if another module of this user
/// listens already.
pub fn listen(host: &Host, tell: impl Fn(Heard) -> bool + Clone + Send + 'static) -> io::Result<Stopper> {
    let mut listener = Listener::bind(&host.pipe()?)?;
    let stop = listener.stopper();
    std::thread::spawn(move || {
        let mut id = 0;
        while let Ok(stream) = listener.accept() {
            id += 1;
            let browser = stream.client_process().ok().and_then(native::browser_of).unwrap_or(0);
            if let Ok(ends) = stream.ends() {
                hear(id, ends, browser, tell.clone());
            }
        }
    });
    Ok(stop)
}
fn hear(id: u64, ends: Ends, browser: u32, tell: impl Fn(Heard) -> bool + Send + 'static) {
    let Ends { mut read, write, close } = ends;
    std::thread::spawn(move || {
        if !tell(Heard::Come(id, Voice { write, close, browser })) {
            return;
        }
        while let Ok(v) = native::read(&mut read) {
            if !tell(Heard::Said(id, v)) {
                return;
            }
        }
        tell(Heard::Gone(id));
    });
}
