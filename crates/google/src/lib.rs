//! Google Calendar, Tasks and Gmail, kept in step both ways. `docs/GOOGLE.md` says how a person sets it up.
//!
//! - [`sign`]: signing in with the browser. [`keep`]: what lies on the disk, protected by Windows.
//! - [`http`]: HTTPS through WinHTTP. [`api`]: one request to Google, and what became of it.
//! - [`calendar`], [`tasks`], [`mail`]: what Google has, and how to hear what is different.
//! - [`letter`]: a mail that is open in the panel. [`prose`]: its text. [`sheet`]: the same as its sender made it. [`pictures`]: those from
//!   the web.
//! - [`outbox`]: changes made here, each sent once. [`engine`]: when what is done.
//! - [`show`]: what the bar gets. [`days`]: what its calendar gets. [`module`]: the commands. [`window`]: the one window.
//! - [`alarm`]: sleeping until a time or a word. [`when`]: dates and times.
//!
//! Nothing here writes a log, so nothing private can end up in one.

pub mod alarm;
pub mod api;
pub mod calendar;
pub mod days;
pub mod engine;
pub mod http;
pub mod keep;
pub mod letter;
pub mod mail;
pub mod module;
pub mod outbox;
pub mod pictures;
pub mod prose;
pub mod sheet;
pub mod show;
pub mod sign;
pub mod tasks;
pub mod when;
pub mod window;

/// The id in the manifest.
pub const ID: &str = "google";

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
