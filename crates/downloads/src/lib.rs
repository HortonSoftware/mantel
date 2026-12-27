//! What is being downloaded. The extension of Mantel (`mantel-browser`) tells what the browser does, and [`steam`] reads what Steam writes
//! down about itself. [`book`] keeps both, [`show`] says what the bar gets, and [`engine`] is the one thread in which it all comes together.
//!
//! Everything is in memory only. Addresses never get here.
pub mod book;
pub mod engine;
pub mod module;
pub mod out;
pub mod show;
pub mod steam;

use mantel_browser::native::Host;
use std::sync::{Mutex, MutexGuard};

pub const HOST: Host = Host("downloads");

/// A thread that panicked leaves nothing half done that would matter here.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// Milliseconds since 1970.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
