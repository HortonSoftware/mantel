//! The protocol between Core, the bar and the modules. `docs/PROTOCOL.md` describes it; this crate is
//! the one implementation all of them use.
//!
//! - [`message`]: what can be said. [`item`]: what a module shows in the bar.
//! - [`files`]: how a module offers the files it makes. [`look`]: how the bar looks. [`glyph`]: the names of the signs.
//! - [`page`]: a text as a page of HTML, in pieces. [`site`]: whether words name another website than their link.
//! - [`manifest`] and [`schema`]: what a module says about itself without being run.
//! - [`line`]: one JSON object per line, with a cap. [`hello`]: who is there and which version.
//! - [`connection`]: both ends of a conversation. [`events`]: topics with numbered changes.
//! - [`ends`]: what a conversation runs over. [`pipe`]: the named pipe of Windows.
//! - [`phone`]: "Send to phone", for modules that have a file at hand.
//! - [`names`]: the commands and topics of Core itself. [`launch`]: what Core hands a module at its start.

pub mod connection;
pub mod days;
pub mod ends;
pub mod events;
pub mod files;
pub mod glyph;
pub mod hello;
pub mod item;
pub mod launch;
pub mod line;
pub mod look;
pub mod manifest;
pub mod message;
pub mod names;
pub mod page;
pub mod phone;
pub mod pipe;
pub mod schema;
pub mod site;

pub use connection::{Connection, Ended, Handler, OpenError, Pending, Reply, Update};
pub use ends::Ends;
pub use events::Hub;
pub use launch::{Launch, Token};
pub use look::Look;
pub use manifest::Manifest;
pub use message::{Call, Hello, Message, Outcome, Protocol, Refused, Role};
pub use pipe::Server;

pub use serde_json::{json, Map, Value};

/// The version spoken here. The major one changes when an older program would misunderstand; the minor one when something is added.
pub const PROTOCOL: Protocol = Protocol { major: 1, minor: 3 };

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
