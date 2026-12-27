//! What is done to files, as the window asks for it. The window knows only this, so its tests do nothing to any file.
//!
//! All of it is done by Windows itself (`IFileOperation`), which asks before it replaces something, asks for the rights of an
//! administrator, and knows the Recycle Bin. Nothing here deletes, replaces or moves a file by other means.
use crate::seen::Told;
use std::ffi::OsString;
use std::path::PathBuf;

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

/// One job under way. Dropping it does not stop it: a window may close while a long copy goes on.
pub trait Task: Send {
    fn state(&self) -> State;
    fn stop(&self);
}

/// One for the whole program, since what is undone may have been done in another window.
pub trait Work: Send + Sync {
    /// Comes back at once. `owner` is the window that questions of Windows belong to, or 0.
    fn begin(&self, job: Job, owner: isize, told: Told) -> Box<dyn Task>;
    /// What Ctrl+Z would take back, in a few words, such as "Move of 3 items".
    fn last(&self) -> Option<String>;
    /// Another number for each thing that [`Work::last`] tells of, so that a button beside one never takes back another with the same words.
    /// `None`: only the words tell them apart.
    fn which(&self) -> Option<u64> {
        None
    }
    /// Takes back the last one that was done here and is not taken back yet. `None`: there is none.
    fn undo(&self, owner: isize, told: Told) -> Option<Box<dyn Task>>;
}
