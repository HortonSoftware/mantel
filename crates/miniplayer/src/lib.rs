//! The mini player. The extension in `extension/` moves the browser tab with the playing video into a small window of its own, and
//! back. [`player`] says when, and dresses that window from outside: [`dress`] cuts away what the browser draws around the page and
//! keeps it on top, [`place`] knows where it belongs. The controls on the picture are in the page and belong to the extension.
//!
//! The extension reaches us as a native messaging host, see [`native`]: the browser starts this program once more, and that one only
//! passes on what is said.
pub mod clip;
pub mod dress;
pub mod module;
pub mod native;
pub mod place;
pub mod player;
pub mod setup;
pub mod store;

use std::sync::{Mutex, MutexGuard};

/// A thread that panicked leaves nothing half done that would matter here.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
