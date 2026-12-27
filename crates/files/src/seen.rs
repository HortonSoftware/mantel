//! What the parts tell each other. The window knows only this, so tests hand it folders that are made up.
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

/// Something is new. Called from any thread, often and for little: it only asks for a repaint.
pub type Told = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Known folders and drives.
    Start,
    Folder(PathBuf),
}

/// One thing in a folder, as the folder lists it. No file is opened for this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// May be no valid Unicode. Only for showing it is made into text.
    pub name: OsString,
    pub folder: bool,
    /// A symbolic link or a junction.
    pub link: bool,
    /// Hidden or of the system.
    pub hidden: bool,
    /// Its content is not on this PC. Whatever reads it would download it, so nothing here does.
    pub away: bool,
    /// 0 for a folder.
    pub size: u64,
    /// 100 ns since 1601, UTC. 0: not known.
    pub changed: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Name,
    Changed,
    Kind,
    Size,
}
/// Folders are always first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub by: By,
    pub down: bool,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// The items so far, which may be none.
    Reading,
    Ready,
    /// Still shows what it had, if it had something.
    Failed(Why),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Gone,
    Denied,
    /// A drive without a disk, a server that does not answer.
    Away,
    /// What Windows says.
    Other(String),
}

/// A folder at one moment. A new one is made for every change, so whoever holds it can go on reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub items: Arc<Vec<Item>>,
    pub how: How,
    /// Higher with every change of `items`.
    pub version: u64,
    /// Hidden ones that are there and left out, as the order wants it.
    pub left: usize,
}

/// An open folder. It is read and watched away from the caller, until it is dropped. Dropping never waits, not even for a server that
/// does not answer.
pub trait Folder: Send {
    fn seen(&self) -> Arc<Seen>;
    fn order(&self, order: Order);
    /// Reads it again.
    fn again(&self);
}
pub trait Disk: Send + Sync {
    /// Comes back at once.
    fn open(&self, path: PathBuf, order: Order, told: Told) -> Box<dyn Folder>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Cloud,
    Drive,
    Removable,
    Network,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub name: String,
    pub path: PathBuf,
    pub sign: Sign,
    /// Free and all bytes, for a drive that says so.
    pub room: Option<(u64, u64)>,
}
/// Known folders, then drives. What takes long to answer comes later.
pub trait Places: Send + Sync {
    fn all(&self) -> Arc<Vec<Shortcut>>;
    /// Looks again: a drive may have come or gone.
    fn again(&self);
}

/// BGRA, premultiplied, without gaps between the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    /// It shows what is in the file, and is no icon.
    pub thumb: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    pub path: PathBuf,
    pub folder: bool,
    /// From [`Item::away`]: only the icon of its kind.
    pub away: bool,
    /// Of the file, so a picture of an older state is not taken for this one.
    pub changed: u64,
    /// Pixels of the longer side.
    pub size: u32,
    /// What is in the file, if it can be shown. Otherwise its icon.
    pub thumb: bool,
}
pub trait Pictures: Send + Sync {
    /// What is near the view now, the most important first. It replaces what was wanted before; what is no longer in it is not begun.
    fn want(&self, all: Vec<Want>);
    /// What there is, without waiting. For a thumbnail that is not there yet: its icon, if that is.
    fn get(&self, want: &Want) -> Option<Arc<Pixels>>;
}
