//! What is done to files, as the window asks for it. The window knows only this, so its tests do nothing to any file.
//!
//! All of it is done by Windows itself (`IFileOperation`), which asks before it replaces something, asks for the rights of an
//! administrator, and knows the Recycle Bin. Nothing here deletes, replaces or moves a file by other means. The one exception is a folder
//! that we made and that is still empty: Windows can take away a folder only if it is empty, in one step, so nothing can get lost with it.
//!
//! Each job is a process of its own: this program once more, with a word, see [`engine`]. The reasons:
//! - Copy hooks and other shell extensions run inside of whoever copies. One that hangs or crashes takes one job with it, and no window.
//! - A job is not cut in half when windows close, or when Core stops or updates the module. It lives outside of Core's job object, goes on
//!   to its end, and still asks its questions. Only its undo is lost then, because the list of those lives here.
//! - Starting one takes a fraction of a second, and there is nothing to keep alive, to share or to restart.
mod back;
pub mod bin;
mod deed;
pub mod engine;
pub mod exact;
mod real;
mod wire;

pub use deed::{Deed, Did};
pub use exact::wrong_name;
pub use real::Real;

use crate::seen::Told;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Copy {
        what: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        what: Vec<PathBuf>,
        to: PathBuf,
    },
    /// Into the Recycle Bin. What cannot go there is never deleted for good without a question.
    Recycle(Vec<PathBuf>),
    /// For good. The window has asked before.
    Erase(Vec<PathBuf>),
    Rename {
        what: PathBuf,
        name: OsString,
    },
    /// A new, empty folder. If there is one of this name, it gets a number.
    Folder {
        inside: PathBuf,
        name: OsString,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Done so far, of 1000. `None`: not known yet.
    Going(Option<u16>),
    /// What there is now that was not there before, in the order of the job: copies, the new name, the new folder. Also when only a part
    /// was done, because something was skipped.
    Done(Vec<PathBuf>),
    /// The person stopped it. What was done until then stays, and can be undone.
    Stopped(Vec<PathBuf>),
    /// What Windows says, in one line, for the person.
    Failed(String),
}

/// How much of a job was done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub done: u32,
    /// Of so many that were asked for.
    pub of: u32,
    /// After an undo: so many had replaced another one, and that one is not back.
    pub over: u32,
}

/// One job under way. Dropping it does not stop it: a window may close while a long copy goes on.
pub trait Task: Send {
    fn state(&self) -> State;
    fn stop(&self);
    /// Once it is over: the number by which [`Work::undo`] takes back this one and no other. `None`: there is nothing to take back.
    fn which(&self) -> Option<u64>;
    /// Once it is over, and if it is known.
    fn tally(&self) -> Option<Tally>;
    /// The flag is set as soon as it is over, also if no window looks at it.
    fn at_end(&self, flag: Arc<AtomicBool>);
}

/// One for the whole program, since what is undone may have been done in another window.
pub trait Work: Send + Sync {
    /// Comes back at once. `owner` is the window that questions of Windows belong to, or 0.
    fn begin(&self, job: Job, owner: isize, told: Told) -> Box<dyn Task>;
    /// The window asks the person about these now. If they are other files by the time of the job, nothing is done with them.
    fn remember(&self, _: &[PathBuf]) {}
    /// What Ctrl+Z would take back, in a few words, such as "Move of 3 items". `None` as well while something is being taken back: one
    /// after the other, or the second would not know what is left of the first.
    fn last(&self) -> Option<String>;
    /// The number of the thing that [`Work::last`] tells of. Each has another one, also those with the same words.
    fn which(&self) -> Option<u64>;
    /// Takes back the last one that was done here and is not taken back yet. With a number only if that is the one, since another window may
    /// have done something in the meantime. `None`: nothing is taken back. What could not be taken back now, but may be later, stays on the
    /// list.
    fn undo(&self, which: Option<u64>, owner: isize, told: Told) -> Option<Box<dyn Task>>;
}
