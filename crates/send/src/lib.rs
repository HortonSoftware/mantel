//! Send Files: a file, several or a folder to anybody with a wormhole program, by a short code, and theirs to here.
//! `docs/SEND.md` says how it works and why it is built like this.
//!
//! - [`code`]: the code. [`keys`]: the encryption. [`socket`]: a web socket through WinHTTP.
//! - [`talk`]: the conversation through the mailbox server. [`transit`]: the line on which the files go.
//! - [`parcel`]: what is sent. [`zip`]: folders on the way. [`place`]: names, and where things are put.
//! - [`engine`]: a whole transfer. [`stop`]: ending it from elsewhere. [`why`]: how it can fail.
//! - [`clip`]: the code on the clipboard, and picking files.
//! - [`post`]: what goes on at the moment. [`show`]: what the bar gets. [`module`]: the commands. [`window`]: the one window.
//!
//! Nothing here writes a log, and nothing listens: all lines go out from here.

pub mod clip;
pub mod code;
pub mod engine;
#[cfg(test)]
mod fake;
pub mod keys;
pub mod module;
pub mod parcel;
pub mod place;
pub mod post;
pub mod show;
pub mod socket;
pub mod stop;
pub mod talk;
pub mod transit;
pub mod why;
pub mod window;
pub mod zip;

/// The id in the manifest.
pub const ID: &str = "send";

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
