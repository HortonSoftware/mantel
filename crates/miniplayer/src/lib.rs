//! The mini player. The extension of Mantel moves the browser tab with the playing video into a small window of its own, and
//! back. [`player`] says when, and dresses that window from outside: [`dress`] cuts away what the browser draws around the page and
//! keeps it on top, [`place`] knows where it belongs. The controls on the picture are in the page and belong to the extension.
//!
//! The extension is the one of all modules, in `mantel-browser`. It reaches us as a native messaging host: the browser starts this program
//! once more, and that one only passes on what is said.
pub mod dress;
pub mod module;
pub mod place;
pub mod player;
pub mod store;
mod watch;

use mantel_browser::native::Host;
use std::sync::{Mutex, MutexGuard};

pub const HOST: Host = Host("miniplayer");

/// A thread that panicked leaves nothing half done that would matter here.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
