//! A Discord call in the bar, over the local interface of the Discord program. `docs/DISCORD.md` says what Discord allows and how a person sets it up.
//!
//! - [`rpc`]: the conversation with Discord on this computer, over its named pipe.
//! - [`sign`]: the application of the person, and tokens. [`call`]: what is known about a call.
//! - [`engine`]: when what is done, on one thread. [`show`]: what the bar gets.
//! - [`module`]: the commands. [`window`]: the one window.
//!
//! Nothing here writes a log, so nothing private can end up in one.

pub mod call;
pub mod engine;
pub mod module;
pub mod rpc;
pub mod show;
pub mod sign;
pub mod window;

/// The id in the manifest.
pub const ID: &str = "discord";

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
