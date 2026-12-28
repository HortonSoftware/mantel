//! The notifications of an Android phone in the bar. What is dismissed on one side goes on the other. `docs/PHONE.md` says how a
//! person sets it up; the app is in `phone/`.
//!
//! - [`talk`]: what the two say to each other. [`tls`]: the line between them. [`pair`]: getting to know each other.
//! - [`desk`]: what there is and what was dismissed, without a line or a clock of its own.
//! - [`engine`]: connecting, and when what is done. [`alarm`]: sleeping until a time or a word.
//! - [`record`]: when the link was up and how long a dismissal took. [`keep`]: what lies on the disk, protected by Windows.
//! - [`clip`]: text on the clipboard, only when somebody asks for it.
//! - [`remote`], [`pc`], [`shots`], [`parcels`]: what the phone sees of the PC, and files on their way, as pure as the desk.
//!   [`play`] and [`power`] are Windows behind it, [`saved`] the other modules, [`small`] small pictures.
//! - [`lanes`]: a line of its own for each file. [`land`]: where one ends up.
//! - [`places`]: where a click leads on the PC. [`out`]: opening an address from a text.
//! - [`show`]: what the bar gets. [`module`]: the commands. [`window`]: the one window.
//!
//! What the notifications say is only in memory. Nothing here writes a log.

pub mod alarm;
pub mod clip;
pub mod desk;
pub mod engine;
pub mod keep;
pub mod land;
pub mod lanes;
pub mod module;
pub mod out;
pub mod pair;
pub mod parcels;
pub mod pc;
pub mod places;
pub mod play;
pub mod power;
pub mod record;
pub mod remote;
pub mod saved;
pub mod shots;
pub mod show;
pub mod small;
pub mod talk;
pub mod tls;
pub mod when;
pub mod window;

/// The id in the manifest.
pub const ID: &str = "phone";

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
