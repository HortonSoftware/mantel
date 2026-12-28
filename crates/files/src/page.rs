//! What happens in a window: where it is, what is chosen, and what a key or a click does. How it looks is in `view`.
use crate::keep::Kept;
use crate::lock;
use crate::order::find;
use crate::out::Paste;
use crate::path::{above, changed, name, no_share, same_path, typed, variable};
use crate::seen::*;
use crate::view::Faces;
use crate::window::{Shared, Slot};
use crate::words::{self, key, plain};
use mantel_kit::dropped::{Answer, Effect, Held};
use mantel_kit::window::{App, Handle};
use mantel_kit::*;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::hash::{BuildHasherDefault, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, PostQuitMessage, WINDOWPLACEMENT};

#[path = "deed.rs"]
mod deed;
pub(crate) use deed::{doing_share, doing_words, small, Ask, Deeds, QUICK};
pub use deed::{effect, NAME};

pub const SEARCH: &str = "search";
pub const PATH: &str = "path";
/// The old view stays this long, so that a folder that is read at once does not flash.
const HOLD: Duration = Duration::from_millis(100);
/// Longer while it is not known yet whether there is what somebody typed.
const SEEK: Duration = Duration::from_secs(2);
/// More than this at once is asked about.
const MANY: usize = 10;
/// Letters typed within this time are one word.
const WORD: Duration = Duration::from_millis(1000);
const TRAILS: usize = 100;

/// What the window has others do. None of it waits for another program.
pub trait Hands: Send + Sync {
    /// In the programs that Windows has for them. A link to a folder leads there instead.
    fn open(&self, window: Handle, files: Vec<PathBuf>, tell: Tell);
    fn copy(&self, window: Handle, paths: &[PathBuf]) -> Result<(), String>;
    /// For a move by whoever pastes them. Until then nothing happens to them.
    fn cut(&self, window: Handle, paths: &[PathBuf]) -> Result<(), String>;
    /// Whether there are files on the clipboard.
    fn pastes(&self) -> bool;
    fn pasted(&self) -> Option<Paste>;
    /// All of what was cut has been moved, so it is not to be pasted again.
    fn cut_done(&self, window: Handle, paste: &Paste);
    /// Empties the clipboard if it is still the one with this number.
    fn forget(&self, window: Handle, turn: u32);
    /// Another number for everything that comes onto the clipboard.
    fn turn(&self) -> u32;
    fn copy_text(&self, window: Handle, text: &OsStr) -> Result<(), String>;
    /// In Explorer: what is `inside` of it, or itself among its neighbours.
    fn show(&self, path: PathBuf, inside: bool, tell: Tell);
    fn terminal(&self, folder: PathBuf, tell: Tell);
    /// Whether a phone is there that takes so many files.
    fn phone_takes(&self, files: usize) -> bool;
    fn to_phone(&self, files: Vec<PathBuf>, tell: Tell);
    fn drag(&self, window: Handle, folder: &Path, items: &[Item]) -> Result<(), String>;
    /// Another window.
    fn window(&self, place: Place);
}

enum News {
    Trouble(String),
    /// With the visit from which it was asked for.
    Go(u64, PathBuf),
}
/// What becomes of something that takes longer goes back to its window through this.
#[derive(Clone)]
pub struct Tell {
    news: Arc<Mutex<Vec<News>>>,
    told: Told,
    visit: u64,
}
impl Tell {
    fn say(&self, n: News) {
        lock(&self.news).push(n);
        (self.told)();
    }
    pub fn trouble(&self, why: String) {
        self.say(News::Trouble(why))
    }
    pub fn go(&self, to: PathBuf) {
        self.say(News::Go(self.visit, to))
    }
}

/// Things are told apart by a number made from their names, which is as mixed as it gets.
#[derive(Default)]
pub struct AsIs(u64);
impl Hasher for AsIs {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {}
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}
pub type Keys = HashSet<u64, BuildHasherDefault<AsIs>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Open,
    /// In a window of its own.
    Window,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Phone,
    Rename,
    Delete,
    New,
    Undo,
    Show,
    Terminal,
    Hidden,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Back,
    Forward,
    Up,
    Path,
    /// A part of the path, by its place in it.
    Crumb(usize),
    /// The parts for which there is no room.
    Crumbs,
    Search,
    ClearSearch,
    View,
    Sort(By),
    /// One of the known folders and drives.
    Place(u64),
    /// Beside them.
    Beside,
    /// Beside the items, or a span of them.
    List,
    Item(u64),
    Again,
    Explorer,
    /// Show what is hidden.
    Hidden,
    Line(usize),
    Dismiss,
    Yes,
    /// The name that is being written.
    Name,
    /// Takes back what was just done.
    Undo,
    /// What is under way.
    Stop,
    /// A failure has been read.
    Read,
}

/// What a menu is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Chosen,
    Folder(PathBuf),
    /// The folder that is open.
    Here(PathBuf),
    Crumbs(Vec<(String, PathBuf)>),
}
pub struct Menu {
    pub at: (f32, f32),
    pub of: Of,
    pub verbs: Vec<Verb>,
    /// What would be taken back.
    pub undo: Option<(u64, String)>,
}

/// What is painted: one state of a folder, with what the search leaves of it.
pub struct Shown {
    /// Which visit it belongs to; every step to another folder is a new one.
    pub visit: u64,
    pub place: Place,
    version: u64,
    pub items: Arc<Vec<Item>>,
    keys: Vec<u64>,
    /// Without a search all of them.
    rows: Option<Vec<usize>>,
    words: String,
    pub how: How,
    /// Hidden ones that are not among the items.
    pub left: usize,
}
impl Shown {
    fn new(visit: u64, place: Place, seen: &Seen, words: &str) -> Shown {
        let rows = (!words.trim().is_empty()).then(|| find(&seen.items, words));
        Shown {
            visit,
            place,
            version: seen.version,
            keys: seen.items.iter().map(|i| key(&i.name)).collect(),
            items: seen.items.clone(),
            rows,
            words: words.into(),
            how: seen.how.clone(),
            left: seen.left,
        }
    }
    pub fn count(&self) -> usize {
        self.rows.as_ref().map_or(self.items.len(), Vec::len)
    }
    pub fn filtered(&self) -> bool {
        self.rows.is_some()
    }
    fn at(&self, row: usize) -> usize {
        self.rows.as_ref().map_or(row, |r| r[row])
    }
    pub fn item(&self, row: usize) -> &Item {
        &self.items[self.at(row)]
    }
    pub fn key(&self, row: usize) -> u64 {
        self.keys[self.at(row)]
    }
    /// A walk over plain numbers, for a press or a change and never for a painting.
    pub fn row(&self, key: u64) -> Option<usize> {
        let i = self.keys.iter().position(|k| *k == key)?;
        self.rows.as_ref().map_or(Some(i), |r| r.iter().position(|x| *x == i))
    }
    pub fn folder(&self) -> Option<&Path> {
        match &self.place {
            Place::Folder(p) => Some(p),
            Place::Start => None,
        }
    }
}

/// A place on the way back, and how it was left.
#[derive(Clone)]
pub(crate) struct Trail {
    place: Place,
    words: String,
    scroll: f32,
    /// The item at the upper edge, and how far it had gone over that.
    top: Option<(u64, f32)>,
    chosen: Keys,
    anchor: Option<u64>,
    cursor: Option<u64>,
    peek: bool,
}
/// What to do once the folder is there.
enum Jump {
    Top,
    Trail(Box<Trail>),
    /// Choose this one. If it is not there, go back where one came from and say so.
    Item(OsString, Option<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picked {
    pub count: usize,
    pub bytes: u64,
    pub folders: usize,
}
/// What the cells of the list depend on.
#[derive(Clone, Copy, PartialEq)]
pub struct Room {
    pub w: f32,
    pub tokens: Tokens,
    pub grid: bool,
    pub count: usize,
}

pub struct Page {
    pub(crate) shared: Arc<Shared>,
    slot: Arc<Slot>,
    hands: Arc<dyn Hands>,
    tell: Tell,
    window: Handle,
    pub(crate) kept: Kept,
    /// Where one is, also while the view is still the one before.
    pub(crate) at: Place,
    visit: u64,
    since: Instant,
    folder: Option<Box<dyn Folder>>,
    /// It was typed, so it may be a file or a mistake.
    typed: bool,
    /// A hidden file was asked for by its path, so hidden ones show for as long as one is here.
    peek: bool,
    pub(crate) shown: Shown,
    /// The next folder is being read, and the view waits for this much longer.
    pub(crate) waiting: Option<Duration>,
    jump: Option<Jump>,
    /// Where that has put the list. If it is elsewhere by now, the person has scrolled.
    leapt: f32,
    /// The one with the focus went, and another has it now that nobody has looked at yet.
    strayed: bool,
    /// The focus goes back into the list, whatever is in that by then.
    home: bool,
    pub(crate) back: Vec<Trail>,
    pub(crate) forward: Vec<Trail>,
    pub(crate) search: Line,
    pub(crate) path: Option<Line>,
    /// The click that opened the field is not to mark anything while the mouse is still down.
    path_new: bool,
    pub(crate) chosen: Keys,
    /// From where the Shift key marks.
    anchor: Option<u64>,
    /// The one that was gone to last.
    cursor: Option<u64>,
    pub(crate) picked: Picked,
    pub(crate) menu: Option<Menu>,
    pub(crate) asked: Option<Ask>,
    pub(crate) deeds: Deeds,
    pub(crate) trouble: Option<String>,
    click: Option<(u64, Instant)>,
    letters: (String, Option<Instant>),
    /// The last thing was done with the keyboard, so the focus is shown.
    keys: bool,
    pub(crate) cells: Option<(Room, Rc<Cells>)>,
    /// The latest one, also while there is no list.
    room: Option<Room>,
    /// The parts of the path for which there is no room, and where their menu goes.
    pub(crate) hidden_crumbs: Vec<(String, PathBuf)>,
    pub(crate) crumbs_at: (f32, f32),
    /// Where the list was when it was painted, and how high.
    pub(crate) area: shapes::Rect,
    pub(crate) height: f32,
    pub(crate) faces: Faces,
    /// Names that had to be cut, for the present width.
    pub(crate) cut: HashMap<u64, (String, String)>,
    /// In units of 100 ns since 1601. Pictures of the window need it to stand still.
    pub clock: fn() -> u64,
}
/// As many columns as fit, or one row for each.
pub(crate) fn lay(r: &Room) -> Cells {
    let t = &r.tokens;
    let parts = [r.count];
    if r.grid {
        Cells::new(r.w, 116.0 * t.text_scale.min(1.6), 0.66, 2.0 * t.line(Type::Caption) + 26.0, 6.0, 0.0, &parts)
    } else {
        Cells::new(r.w, r.w, 0.0, t.line(Type::Body) + 14.0, 2.0, 0.0, &parts)
    }
}

impl Page {
    pub fn new(shared: Arc<Shared>, slot: Arc<Slot>, hands: Arc<dyn Hands>, place: Place) -> Page {
        let s = slot.clone();
        let told: Told = Arc::new(move || s.repaint());
        let kept = shared.kept();
        let nothing = Seen { items: Arc::default(), how: How::Reading, version: 0, left: 0 };
        let mut p = Page {
            faces: Faces::new((shared.parts.pictures)(told.clone())),
            tell: Tell { news: Arc::default(), told, visit: 0 },
            shared,
            slot,
            hands,
            window: Handle::default(),
            kept,
            at: Place::Start,
            visit: 0,
            since: Instant::now(),
            folder: None,
            typed: false,
            peek: false,
            shown: Shown::new(0, place.clone(), &nothing, ""),
            waiting: None,
            jump: None,
            leapt: 0.0,
            strayed: false,
            home: false,
            back: vec![],
            forward: vec![],
            search: Line::default(),
            path: None,
            path_new: false,
            chosen: Keys::default(),
            anchor: None,
            cursor: None,
            picked: Picked::default(),
            menu: None,
            asked: None,
            deeds: Deeds::default(),
            trouble: None,
            click: None,
            letters: Default::default(),
            keys: false,
            cells: None,
            room: None,
            hidden_crumbs: vec![],
            crumbs_at: (0.0, 0.0),
            area: shapes::rect(0.0, 0.0, 400.0, 400.0),
            height: 400.0,
            cut: HashMap::new(),
            clock: words::now,
        };
        p.enter(place, Jump::Top);
        // Whoever names a file means the folder with it.
        p.typed = true;
        p
    }
    /// What can be seen now. While the next folder is read that is the one before, for a moment.
    pub fn on_view(&self) -> &Shown {
        &self.shown
    }
    /// What the list is called on the record.
    pub fn list(&self) -> Id {
        Id::from("files").with(self.shown.visit)
    }
    pub(crate) fn known(&self) -> Arc<Vec<Shortcut>> {
        self.shared.parts.places.all()
    }
    pub(crate) fn since(&self) -> Duration {
        self.since.elapsed()
    }
    /// What can be seen is where one is, and not still the folder before.
    pub(crate) fn settled(&self) -> bool {
        self.shown.visit == self.visit
    }
    pub(crate) fn called(&self) -> String {
        name(&self.at, &self.known())
    }

    // Going somewhere.

    fn trail(&self, st: &State) -> Trail {
        let here = self.shown.visit == self.visit;
        Trail {
            place: self.at.clone(),
            words: if here { self.shown.words.clone() } else { String::new() },
            scroll: if here { st.scroll(self.list()) } else { 0.0 },
            top: if here { self.top(st) } else { None },
            chosen: if here { self.chosen.clone() } else { Keys::default() },
            anchor: self.anchor.filter(|_| here),
            cursor: self.cursor.filter(|_| here),
            peek: self.peek,
        }
    }
    /// The first item of which something can be seen.
    fn first(&self, st: &State) -> Option<usize> {
        let (_, cells) = self.cells.as_ref()?;
        let y = st.scroll(self.list());
        cells.near(y, y + 1.0).find(|i| *i < self.shown.count() && cells.place(*i).bottom() > y)
    }
    fn top(&self, st: &State) -> Option<(u64, f32)> {
        let i = self.first(st)?;
        Some((self.shown.key(i), st.scroll(self.list()) - self.cells.as_ref()?.1.place(i).y))
    }
    fn go(&mut self, to: Place, jump: Jump, st: &State) {
        self.trouble = None;
        if self.is_at(&to) {
            self.path = None;
            return self.again();
        }
        self.back.push(self.trail(st));
        if self.back.len() > TRAILS {
            self.back.remove(0);
        }
        self.forward.clear();
        self.enter(to, jump);
    }
    fn is_at(&self, to: &Place) -> bool {
        same_place(&self.at, to)
    }
    /// With the hidden ones, if they show here.
    fn order(&self) -> Order {
        Order { hidden: self.kept.order.hidden || self.peek, ..self.kept.order }
    }
    pub(crate) fn shows_hidden(&self) -> bool {
        self.order().hidden
    }
    fn enter(&mut self, to: Place, jump: Jump) {
        self.peek = matches!(&jump, Jump::Trail(t) if t.peek);
        self.home = false;
        self.visit += 1;
        self.tell.visit = self.visit;
        self.since = Instant::now();
        self.folder = match &to {
            Place::Start => None,
            Place::Folder(p) => Some(self.shared.parts.disk.open(p.clone(), self.order(), self.tell.told.clone())),
        };
        if to == Place::Start {
            self.shared.parts.places.again();
        }
        self.at = to;
        self.search = match &jump {
            Jump::Trail(t) => Line::new(&t.words),
            _ => Line::default(),
        };
        self.jump = Some(jump);
        self.typed = false;
        (self.path, self.menu, self.asked, self.click) = (None, None, None, None);
        self.letters.0.clear();
        self.deeds.failed.clear();
        self.deeds.early.clear();
    }
    fn again(&mut self) {
        match &self.folder {
            Some(f) => f.again(),
            None => self.shared.parts.places.again(),
        }
    }
    fn up(&mut self, st: &State) {
        let Some(to) = above(&self.at) else { return };
        let from = match &self.at {
            Place::Folder(p) => p.file_name().map(OsStr::to_owned),
            Place::Start => None,
        };
        // The one that one comes from is chosen there.
        self.go(to, from.map_or(Jump::Top, |n| Jump::Item(n, None)), st);
    }
    fn step(&mut self, back: bool, st: &State) {
        let here = self.trail(st);
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        let Some(t) = from.pop() else { return };
        to.push(here);
        self.trouble = None;
        self.enter(t.place.clone(), Jump::Trail(Box::new(t)));
    }
    fn go_typed(&mut self, st: &mut State) {
        let Some(line) = &self.path else { return };
        let text = line.text();
        let base = match &self.at {
            Place::Folder(p) => Some(p.as_path()),
            Place::Start => None,
        };
        let start = text.trim().eq_ignore_ascii_case(crate::path::START);
        match if start { Some(Place::Start) } else { typed(&text, base, &variable).map(Place::Folder) } {
            Some(to) => {
                if self.is_at(&to) {
                    self.leave_field(st);
                }
                self.go(to, Jump::Top, st);
                self.typed = !start && self.shown.visit != self.visit;
            }
            None if text.trim().is_empty() => self.leave_field(st),
            None if no_share(&text) => self.trouble = Some(r"A computer is not a folder. Add the name of a share: \\computer\share".into()),
            None => self.trouble = Some("That is not the path of a folder.".into()),
        }
    }
    /// The folder is not there. Goes to the nearest one above that is, or back if it was only typed. True if it went anywhere.
    fn fall(&mut self, why: &Why) -> bool {
        let Place::Folder(p) = &self.at else { return false };
        // What Windows says when a file is read as if it were a folder is in none of the other words.
        if *why != Why::Gone && !(self.typed && matches!(why, Why::Other(_))) {
            return false;
        }
        let child = p.file_name().map(OsStr::to_owned);
        let called = self.called();
        let there = self.shown.visit == self.visit;
        let say = if there { format!("\u{201c}{called}\u{201d} is not there any more.") } else { format!("There is no \u{201c}{called}\u{201d}.") };
        let up = above(&self.at).unwrap_or(Place::Start);
        if self.typed {
            match child {
                Some(c) if up != Place::Start => self.enter(up, Jump::Item(c, Some(say))),
                _ => self.turn_back(say, up),
            }
            return true;
        }
        if let Some(Jump::Item(_, Some(say))) = self.jump.take() {
            // The folder that a typed file would be in.
            self.turn_back(say, up);
            return true;
        }
        let say = self.trouble.take().filter(|_| !there).unwrap_or(say);
        // Not twice the same on the way back.
        let jump = match self.back.pop_if(|t| same_place(&t.place, &up)) {
            Some(t) => Jump::Trail(Box::new(t)),
            None => Jump::Top,
        };
        self.enter(up, jump);
        self.trouble = Some(say);
        true
    }
    fn turn_back(&mut self, say: String, or: Place) {
        match self.back.pop() {
            Some(t) => self.enter(t.place.clone(), Jump::Trail(Box::new(t))),
            None => self.enter(or, Jump::Top),
        }
        self.trouble = Some(say);
    }

    // Taking in what is new.

    fn adopt(&mut self, st: &mut State) {
        self.waiting = None;
        loop {
            let new = self.shown.visit != self.visit;
            let Some(folder) = &self.folder else {
                if new {
                    self.shown = Shown::new(self.visit, Place::Start, &Seen { items: Arc::default(), how: How::Ready, version: 0, left: 0 }, "");
                    (self.cells, self.jump) = (None, None);
                    self.unpick();
                    st.go_to("start", 0, self.keys);
                }
                return;
            };
            let seen = folder.seen();
            match &seen.how {
                How::Failed(why) => {
                    if self.fall(why) {
                        continue;
                    }
                }
                How::Reading if new => {
                    let hold = if matches!(self.jump, Some(Jump::Item(_, Some(_)))) { SEEK } else { HOLD };
                    self.waiting = hold.checked_sub(self.since.elapsed()).filter(|d| !d.is_zero());
                    if self.waiting.is_some() {
                        return;
                    }
                }
                How::Reading => {}
                How::Ready => {
                    if let Some(Jump::Item(n, Some(say))) = &self.jump {
                        if !seen.items.iter().any(|i| same(&i.name, n)) {
                            if seen.left > 0 {
                                // It may be one of the hidden ones.
                                if !std::mem::replace(&mut self.peek, true) {
                                    folder.order(Order { hidden: true, ..self.kept.order });
                                    continue;
                                }
                                self.waiting = SEEK.checked_sub(self.since.elapsed()).filter(|d| !d.is_zero());
                                if self.waiting.is_some() {
                                    return;
                                }
                            }
                            let (say, here) = (say.clone(), self.at.clone());
                            self.turn_back(say, here);
                            continue;
                        }
                    }
                }
            }
            if new || seen.version != self.shown.version || seen.how != self.shown.how || seen.left != self.shown.left || self.search.text() != self.shown.words {
                self.show(&seen, st);
            }
            if std::mem::take(&mut self.home) {
                self.go_home(st);
            }
            return;
        }
    }
    fn show(&mut self, seen: &Seen, st: &mut State) {
        let new = self.shown.visit != self.visit;
        let words = self.search.text();
        let searched = !new && words != self.shown.words;
        let was = st.scroll(self.list());
        let most = self.cells.as_ref().map_or(0.0, |c| (c.1.total - self.height).max(0.0));
        if searched || (!new && (was - self.leapt.min(most)).abs() > 1.0) {
            self.jump = None;
        }
        let held = self.focused(st).map(|i| self.shown.key(i)).filter(|_| !new);
        let first = self.first(st).filter(|_| was > 0.0 && !new && !searched && self.jump.is_none());
        let old = std::mem::replace(&mut self.shown, Shown::new(self.visit, self.at.clone(), seen, &words));
        let before = self.cells.take();
        if let Some(room) = self.room {
            self.lay(Room { count: self.shown.count(), ..room });
        }
        let list = self.list();
        if new {
            (self.anchor, self.cursor) = (None, None);
            self.chosen.clear();
            self.strayed = false;
        } else if let Some(k) = held.filter(|k| self.shown.row(*k).is_none()) {
            self.strayed = !searched;
            // The next one that is still there gets the focus, or else the one before. Without this many that go at once would lead far off.
            if let Some(from) = old.row(k).filter(|_| !searched) {
                let there: Keys = (0..self.shown.count()).map(|i| self.shown.key(i)).collect();
                let near = (from + 1..old.count()).chain((0..from).rev()).map(|i| old.key(i)).find(|k| there.contains(k));
                if let Some(i) = near.and_then(|k| self.shown.row(k)) {
                    st.go_to(list, i, self.keys);
                }
            }
        }
        self.cut.clear();
        // What was at the upper edge stays there, or the next one that is still there.
        if let (Some(first), Some((_, cells))) = (first, &before) {
            let end = old.count().min(first + 300);
            let stays = (first..end).find_map(|i| Some((i, self.shown.row(old.key(i))?)));
            if let (Some((i, to)), Some((_, now))) = (stays, &self.cells) {
                // One that comes into its place starts at the edge.
                let over = if i == first { was - cells.place(i).y } else { 0.0 };
                st.scroll_to(list, now.place(to).y + over);
            }
        } else if searched {
            // Back among all the others one still sees what one was at.
            let at = held.or(self.cursor).filter(|_| words.trim().is_empty()).and_then(|k| self.shown.row(k));
            let y = at.zip(self.cells.as_ref()).map_or(0.0, |(i, (_, cells))| {
                let r = cells.place(i);
                if r.bottom() + 18.0 <= self.height {
                    0.0
                } else {
                    (r.cy() - self.height / 2.0).min(cells.total - self.height).max(0.0)
                }
            });
            st.scroll_to(list, y);
        }
        let done = seen.how != How::Reading;
        self.leap(new, done, st);
        self.pick(seen.how == How::Ready);
    }
    pub(crate) fn lay(&mut self, room: Room) {
        self.room = Some(room);
        self.cells = Some((room, Rc::new(lay(&room))));
    }
    /// What was to be done once the folder is there. Until all of it is, it may have to be done again.
    fn leap(&mut self, new: bool, done: bool, st: &mut State) {
        let (list, some) = (self.list(), self.shown.count() > 0);
        let Some(jump) = self.jump.take() else { return };
        let mut stays = !done;
        match &jump {
            Jump::Top => {
                st.scroll_to(list, 0.0);
                st.go_to(list, 0, self.keys);
                stays &= !some;
            }
            Jump::Trail(t) => {
                let cells = self.cells.as_ref().map(|c| c.1.clone());
                let top = t.top.and_then(|(k, over)| Some(cells.as_ref()?.place(self.shown.row(k)?).y + over));
                let y = top.unwrap_or(t.scroll);
                st.scroll_to(list, y);
                (self.chosen, self.anchor, self.cursor) = (t.chosen.clone(), t.anchor, t.cursor);
                if let Some(cells) = cells.filter(|_| some) {
                    // The focus must not take the view away from where it was, so it goes to something that can be seen.
                    let clear = |i: &usize| {
                        let r = cells.place(*i);
                        (r.y >= y + 18.0 || y == 0.0) && r.bottom() + 18.0 <= y + self.height.max(r.h + 40.0)
                    };
                    let last = t.cursor.and_then(|k| self.shown.row(k)).filter(clear);
                    match last.or_else(|| cells.near(y, y + self.height).find(clear)) {
                        Some(i) => st.go_to(list, i, self.keys),
                        None if y == 0.0 => st.go_to(list, 0, self.keys),
                        None => {}
                    }
                }
            }
            Jump::Item(n, _) => {
                let row = self.shown.row(key(n)).or_else(|| (0..self.shown.count()).find(|i| same(&self.shown.item(*i).name, n)));
                match row {
                    Some(i) => {
                        self.choose(i, st, self.keys);
                        stays = false;
                    }
                    None if new => {
                        st.scroll_to(list, 0.0);
                        st.go_to(list, 0, self.keys);
                    }
                    None => {}
                }
            }
        }
        if stays {
            self.jump = Some(jump);
        }
        self.leapt = st.scroll(list);
    }

    // Choosing.

    /// The person has chosen something: whatever was still to be done here is not wanted any more.
    fn mine(&mut self) {
        self.strayed = false;
        self.deeds.touched += 1;
        self.deeds.early.clear();
        if self.shown.visit == self.visit {
            self.jump = None;
        }
    }
    fn unpick(&mut self) {
        self.chosen.clear();
        self.picked = Picked::default();
    }
    /// Counts what is chosen. With `prune` what is not there any more is let go.
    fn pick(&mut self, prune: bool) {
        let mut p = Picked::default();
        if self.chosen.is_empty() {
            self.picked = p;
            return;
        }
        let mut there = Keys::default();
        for i in 0..self.shown.count() {
            let k = self.shown.key(i);
            if self.chosen.contains(&k) {
                let item = self.shown.item(i);
                (p.count, p.bytes, p.folders) = (p.count + 1, p.bytes + item.size, p.folders + item.folder as usize);
                if prune {
                    there.insert(k);
                }
            }
        }
        self.picked = p;
        if prune {
            self.chosen = there;
        }
    }
    /// Only this one.
    fn only(&mut self, row: usize) {
        self.mine();
        let k = self.shown.key(row);
        self.chosen.clear();
        self.chosen.insert(k);
        (self.anchor, self.cursor) = (Some(k), Some(k));
        let i = self.shown.item(row);
        self.picked = Picked { count: 1, bytes: i.size, folders: i.folder as usize };
    }
    /// And go there.
    fn choose(&mut self, row: usize, st: &mut State, keys: bool) {
        self.only(row);
        st.go_to(self.list(), row, keys);
    }
    fn toggle(&mut self, k: u64) {
        self.mine();
        if !self.chosen.remove(&k) {
            self.chosen.insert(k);
        }
        (self.anchor, self.cursor) = (Some(k), Some(k));
        self.pick(false);
    }
    fn span(&mut self, to: usize, add: bool) {
        self.mine();
        // Before anything was chosen it is the first one that has the focus.
        let from = self.anchor.or(self.cursor).map_or(0, |a| self.shown.row(a).unwrap_or(to));
        if !add {
            self.chosen.clear();
        }
        for i in from.min(to)..=from.max(to) {
            self.chosen.insert(self.shown.key(i));
        }
        (self.anchor, self.cursor) = (Some(self.shown.key(from)), Some(self.shown.key(to)));
        self.pick(false);
    }
    fn picked_rows(&self) -> Vec<usize> {
        if self.chosen.is_empty() {
            return vec![];
        }
        (0..self.shown.count()).filter(|i| self.chosen.contains(&self.shown.key(*i))).collect()
    }
    /// Scrolls just far enough for this one to be seen.
    fn reveal(&self, row: usize, st: &mut State) {
        let (list, Some((_, cells))) = (self.list(), &self.cells) else { return };
        let (r, was) = (cells.place(row), st.scroll(list));
        st.scroll_to(list, was.max(r.bottom() + 18.0 - self.height).min((r.y - 18.0).max(0.0)));
    }
    /// The one with the focus.
    fn focused(&self, st: &State) -> Option<usize> {
        let (f, list) = (st.focus()?, self.list());
        let last = self.cursor.filter(|k| list.with(*k) == f).and_then(|k| self.shown.row(k));
        last.or_else(|| (0..self.shown.count()).find(|i| list.with(self.shown.key(*i)) == f))
    }
    /// What a command is for: what is chosen, or the one with the focus.
    fn targets(&self, st: &State) -> Vec<usize> {
        let all = self.picked_rows();
        if all.is_empty() {
            self.focused(st).into_iter().collect()
        } else {
            all
        }
    }
    fn paths(&self, rows: &[usize]) -> Vec<PathBuf> {
        let Some(f) = self.shown.folder() else { return vec![] };
        rows.iter().map(|i| f.join(&self.shown.item(*i).name)).collect()
    }
    fn pressed(&mut self, k: u64, st: &mut State) {
        let Some(row) = self.shown.row(k) else { return };
        match st.way() {
            Way::Key(k, m) if self.early(k, m, st) => {}
            Way::Pointer(m) if m.shift => self.span(row, m.ctrl),
            Way::Pointer(m) if m.ctrl => self.toggle(k),
            Way::Pointer(_) => {
                // SAFETY: only gives back a setting of Windows.
                let quick = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                let twice = self.click.take().is_some_and(|(was, t)| was == k && t.elapsed() <= quick);
                self.only(row);
                if twice {
                    return self.open(vec![row], st);
                }
                self.click = Some((k, Instant::now()));
            }
            // A name may have a gap in it.
            Way::Key(Key::Space, _) if self.typing() => self.letter(' ', st),
            Way::Key(Key::Space, _) => {
                if !self.chosen.contains(&k) {
                    self.toggle(k);
                }
            }
            // A program that reads the screen chooses in another way, so this is meant.
            Way::Other => self.open(vec![row], st),
            Way::Key(..) => self.enter_on(row, st),
        }
    }
    fn enter_on(&mut self, row: usize, st: &State) {
        // Nobody has asked for the neighbour of a file that has just gone.
        if self.strayed {
            return self.only(row);
        }
        let rows = if self.chosen.contains(&self.shown.key(row)) { self.picked_rows() } else { vec![row] };
        self.open(rows, st);
    }
    /// What a program that reads the screen wants to be chosen.
    fn choose_so(&mut self, k: u64, how: Choose) {
        let Some(row) = self.shown.row(k) else { return };
        match how {
            Choose::Only => self.only(row),
            Choose::Add | Choose::Remove => {
                if self.chosen.contains(&k) != (how == Choose::Add) {
                    self.toggle(k);
                }
            }
        }
    }
    fn typing(&self) -> bool {
        !self.letters.0.is_empty() && self.letters.1.is_some_and(|t| t.elapsed() < WORD)
    }
    /// Goes to the next name that begins so.
    fn letter(&mut self, c: char, st: &mut State) {
        let n = self.shown.count();
        if !self.typing() {
            self.letters.0.clear();
        }
        self.letters.0.extend(c.to_lowercase());
        self.letters.1 = Some(Instant::now());
        if n == 0 {
            return;
        }
        let at = self.focused(st).or_else(|| self.cursor.and_then(|k| self.shown.row(k)));
        let find = |from: usize, word: &str| (0..n).map(|i| (from + i) % n).find(|i| begins(&self.shown.item(*i).name, word));
        let word = &self.letters.0;
        let one = c.to_lowercase().collect::<String>();
        let next = at.map_or(0, |i| i + 1);
        // The first letter goes on from here, and so does the same one again and again. More of a word may still fit where one is.
        let mut to = if *word == one { find(next, &one) } else { find(at.unwrap_or(0), word) };
        if to.is_none() && word.replace(&one, "").is_empty() {
            to = find(next, &one);
        }
        if let Some(i) = to {
            self.choose(i, st, true);
        }
    }

    // Doing something.

    fn open(&mut self, rows: Vec<usize>, st: &State) {
        self.trouble = None;
        let Some(base) = self.shown.folder() else { return };
        let all: Vec<(PathBuf, bool)> = rows.iter().map(|i| self.shown.item(*i)).map(|i| (base.join(&i.name), i.folder)).collect();
        match &all[..] {
            [] => {}
            [(p, true)] => self.go(Place::Folder(p.clone()), Jump::Top, st),
            _ if all.len() > MANY => self.asked = Some(Ask::Open(all)),
            _ => self.run(all),
        }
    }
    fn run(&mut self, all: Vec<(PathBuf, bool)>) {
        let (folders, files): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| a.1);
        for (p, _) in folders {
            self.hands.window(Place::Folder(p));
        }
        if !files.is_empty() && self.can_leave(files.iter().map(|f| &f.0)) {
            self.hands.open(self.window, files.into_iter().map(|f| f.0).collect(), self.tell.clone());
        }
    }
    /// Other programs get a path as text, and Windows would make that of another file of some. Says so then.
    fn can_leave<'a>(&mut self, mut all: impl Iterator<Item = &'a PathBuf>) -> bool {
        let Some(name) = all.find_map(|p| changed(p)) else { return true };
        self.trouble = Some(format!("For other programs Windows makes another name of \u{201c}{}\u{201d}, so nothing was handed over.", plain(&name)));
        false
    }
    fn verbs(&self, of: &Of) -> Vec<Verb> {
        let (change, pastes) = (self.can_change(), self.hands.pastes());
        match of {
            Of::Chosen => {
                let rows = self.picked_rows();
                let one = if let [i] = rows[..] { Some(self.shown.item(i)) } else { None };
                let files = rows.iter().all(|i| !self.shown.item(*i).folder);
                let (one, folder) = (one.is_some(), one.is_some_and(|i| i.folder));
                let all = [
                    (Verb::Open, true),
                    (Verb::Window, folder),
                    (Verb::Cut, change),
                    (Verb::Copy, true),
                    (Verb::Paste, folder && change && pastes),
                    (Verb::CopyPath, true),
                    (Verb::Phone, files && self.hands.phone_takes(rows.len())),
                    (Verb::Rename, one && change),
                    (Verb::Delete, change),
                    (Verb::Show, one),
                    (Verb::Terminal, folder),
                ];
                all.into_iter().filter(|v| v.1).map(|v| v.0).collect()
            }
            Of::Folder(_) => {
                let mut v = vec![Verb::Open, Verb::Window, Verb::CopyPath, Verb::Show, Verb::Terminal];
                if pastes {
                    v.insert(2, Verb::Paste);
                }
                v
            }
            Of::Here(_) => {
                let all = [
                    (Verb::New, change),
                    (Verb::Paste, change && pastes),
                    (Verb::Undo, change && self.can_undo().is_some()),
                    (Verb::CopyPath, true),
                    (Verb::Show, true),
                    (Verb::Terminal, true),
                    (Verb::Hidden, true),
                ];
                all.into_iter().filter(|v| v.1).map(|v| v.0).collect()
            }
            Of::Crumbs(_) => vec![],
        }
    }
    fn verb(&mut self, v: Verb, of: Of, st: &mut State) {
        self.trouble = None;
        let (paths, rows) = match &of {
            Of::Chosen => {
                // Never the one that only has the focus: what was chosen may have gone by now.
                let rows = self.picked_rows();
                (self.paths(&rows), rows)
            }
            Of::Folder(p) | Of::Here(p) => (vec![p.clone()], vec![]),
            Of::Crumbs(_) => return,
        };
        let Some(first) = paths.first().cloned() else {
            if v == Verb::Hidden {
                self.hidden();
            }
            return;
        };
        if matches!(v, Verb::Cut | Verb::Copy | Verb::CopyPath | Verb::Phone | Verb::Show | Verb::Terminal) && !self.can_leave(paths.iter()) {
            return;
        }
        match v {
            Verb::Window => self.hands.window(Place::Folder(first)),
            Verb::Open if of == Of::Chosen => self.open(rows, st),
            Verb::Open => self.go(Place::Folder(first), Jump::Top, st),
            Verb::Copy => self.said(self.hands.copy(self.window, &paths)),
            Verb::Cut => self.cut(paths),
            Verb::Paste => {
                self.paste(first);
            }
            Verb::Rename => {
                self.name_it(st);
            }
            Verb::Delete => {
                self.delete(false, st);
            }
            Verb::New => {
                self.new_folder(st);
            }
            Verb::Undo => {
                self.undo(None);
            }
            Verb::CopyPath => {
                let mut text = OsString::new();
                for (i, p) in paths.iter().enumerate() {
                    if i > 0 {
                        text.push("\r\n");
                    }
                    text.push(p);
                }
                self.said(self.hands.copy_text(self.window, &text));
            }
            Verb::Phone => self.hands.to_phone(paths, self.tell.clone()),
            Verb::Show => self.hands.show(first, of != Of::Chosen, self.tell.clone()),
            Verb::Terminal => self.hands.terminal(first, self.tell.clone()),
            Verb::Hidden => self.hidden(),
        }
    }
    fn said(&mut self, copied: Result<(), String>) {
        self.trouble = copied.err().map(|e| format!("Not copied: {e}"));
    }
    fn hidden(&mut self) {
        let hidden = !self.shows_hidden();
        self.peek = false;
        self.reorder(Order { hidden, ..self.kept.order });
    }
    fn reorder(&mut self, o: Order) {
        self.kept.order = o;
        self.shared.keep(|k| k.order = o);
        if let Some(f) = &self.folder {
            f.order(Order { hidden: o.hidden || self.peek, ..o });
        }
    }
    fn turn(&mut self, st: &mut State) {
        let top = self.top(st).filter(|_| st.scroll(self.list()) > 0.0);
        self.kept.grid = !self.kept.grid;
        let grid = self.kept.grid;
        self.shared.keep(|k| k.grid = grid);
        self.cut.clear();
        let Some(room) = self.room else { return };
        self.room = Some(Room { grid, ..room });
        if self.cells.is_none() {
            return;
        }
        self.lay(Room { grid, ..room });
        let row = top.and_then(|(k, _)| self.shown.row(k));
        if let (Some(i), Some((_, cells))) = (row, &self.cells) {
            st.scroll_to(self.list(), cells.place(i).y);
        }
    }
    fn write_path(&mut self) {
        let text = match &self.at {
            Place::Folder(p) => p.to_string_lossy().into_owned(),
            Place::Start => String::new(),
        };
        // One that is longer than a line can be would lead elsewhere once its end is cut off.
        let mut l = Line::new(&text);
        if l.text() != text {
            l = Line::default();
        }
        l.key(Key::Char('a'), Mods { ctrl: true, ..Mods::default() });
        self.path = Some(l);
    }
    fn leave_field(&mut self, st: &mut State) {
        self.path = None;
        self.go_home(st);
        // The list may be another one once the search is.
        self.home = true;
    }
    fn go_home(&mut self, st: &mut State) {
        if self.shown.place == Place::Start {
            return st.go_to("start", 0, true);
        }
        let at = self.cursor.and_then(|k| self.shown.row(k)).unwrap_or(0);
        st.go_to(self.list(), at, true);
    }
    fn place(&self, k: u64) -> Option<PathBuf> {
        self.known().iter().find(|s| key(s.path.as_os_str()) == k).map(|s| s.path.clone())
    }
    fn crumb(&self, i: usize) -> Option<Place> {
        let Place::Folder(p) = &self.at else { return None };
        if i == 0 {
            return Some(Place::Start);
        }
        crate::path::crumbs(p, &[]).into_iter().nth(i - 1).map(|c| Place::Folder(c.1))
    }
    /// To a part of the path, with the one below it chosen there.
    fn go_crumb(&mut self, i: usize, st: &State) {
        let Some(to) = self.crumb(i) else { return };
        let below = match self.crumb(i + 1) {
            Some(Place::Folder(p)) => p.file_name().map(OsStr::to_owned),
            _ => None,
        };
        self.go(to, below.map_or(Jump::Top, |n| Jump::Item(n, None)), st);
    }
    fn more_crumbs(&mut self) {
        let all = std::mem::take(&mut self.hidden_crumbs);
        self.menu = (!all.is_empty()).then(|| Menu { at: self.crumbs_at, of: Of::Crumbs(all), verbs: vec![], undo: None });
    }
    /// The field that one writes in.
    fn written(&mut self, st: &State) -> Option<&mut Line> {
        match st.focus()? {
            f if f == PATH.into() => self.path.as_mut(),
            f if f == NAME.into() => self.deeds.naming.as_mut().map(|n| {
                n.wrong = None;
                &mut n.line
            }),
            f if f == SEARCH.into() => Some(&mut self.search),
            _ => None,
        }
    }
    /// A key while one writes in a field.
    fn write(&mut self, k: Key, m: Mods, path: bool, st: &mut State) -> bool {
        let name = st.focus() == Some(NAME.into());
        match k {
            Key::Char('c' | 'x') if m.ctrl => {
                let Some(l) = self.written(st) else { return false };
                let (from, to) = l.marked();
                let text: String = l.text().chars().skip(from).take(to - from).collect();
                if !text.is_empty() && self.hands.copy_text(self.window, OsStr::new(&text)).is_ok() && k == Key::Char('x') {
                    if let Some(l) = self.written(st) {
                        l.insert("");
                    }
                }
            }
            Key::Char('v') if m.ctrl => {
                let Some(s) = self.window.copied() else { return false };
                let Some(l) = self.written(st) else { return false };
                l.insert(s.trim());
            }
            _ if name => self.name_key(k, m, st),
            Key::Enter if path => self.go_typed(st),
            Key::Escape if path => self.leave_field(st),
            Key::Escape | Key::Enter | Key::Down => {
                if k == Key::Escape {
                    self.search = Line::default();
                }
                self.leave_field(st);
            }
            _ => {
                let line = if path { self.path.as_mut() } else { Some(&mut self.search) };
                return line.is_some_and(|l| l.key(k, m));
            }
        }
        true
    }
}
/// Names in Windows are the same in capitals.
fn same(a: &OsStr, b: &OsStr) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
fn same_place(a: &Place, b: &Place) -> bool {
    match (a, b) {
        (Place::Folder(a), Place::Folder(b)) => same_path(a, b),
        _ => a == b,
    }
}
/// `word` is in small letters.
fn begins(name: &OsStr, word: &str) -> bool {
    let name = name.to_string_lossy();
    let mut n = name.chars().flat_map(char::to_lowercase);
    word.chars().all(|c| n.next() == Some(c))
}

impl App for Page {
    type Action = Do;
    fn before(&mut self, st: &mut State, window: Handle) {
        self.window = window;
        self.slot.painting();
        let news = std::mem::take(&mut *lock(&self.tell.news));
        for n in news {
            match n {
                News::Trouble(why) => self.trouble = Some(why),
                News::Go(from, to) if from == self.visit => self.go(Place::Folder(to), Jump::Top, st),
                // Somebody has gone elsewhere in the meantime.
                News::Go(..) => {}
            }
        }
        // First the name, which belongs to where one was.
        self.mind_name(st);
        self.adopt(st);
        self.watch(st);
        self.roll(st);
        // By the Tab key one gets into the path as well, and whoever goes elsewhere is done with it.
        let there = st.focus() == Some(PATH.into());
        if there && self.path.is_none() {
            self.write_path();
        } else if !there {
            self.path = None;
        }
        self.faces.begin();
        // The names of a very large folder are not kept once they have gone by.
        if self.cut.len() > 4000 {
            self.cut.clear();
        }
    }
    fn devices(&mut self) {
        self.shared.parts.places.again();
    }
    fn title(&self) -> Option<String> {
        Some(self.called())
    }
    fn view(&mut self, ui: &mut Ui<Do>, area: shapes::Rect) {
        self.draw(ui, area);
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, _: Handle) {
        self.keys = matches!(st.way(), Way::Key(..));
        match (act.action, act.value) {
            (Do::Back, _) => self.step(true, st),
            (Do::Forward, _) => self.step(false, st),
            (Do::Up, _) => self.up(st),
            (Do::Path, Some(Value::Text(s))) => {
                self.path = Some(Line::new(&s));
                self.go_typed(st);
            }
            (Do::Path, Some(Value::Letter(i, mark))) => match &mut self.path {
                None => {
                    self.write_path();
                    self.path_new = true;
                }
                Some(_) if mark && self.path_new => {}
                Some(l) => {
                    self.path_new = false;
                    l.go(i, mark);
                }
            },
            (Do::Path, _) => {}
            (Do::Crumb(i), _) => self.go_crumb(i, st),
            (Do::Crumbs, _) => self.more_crumbs(),
            (Do::Search, Some(Value::Letter(i, mark))) => self.search.go(i, mark),
            (Do::Search, Some(Value::Text(s))) => self.search = Line::new(&s),
            (Do::Search, _) => {}
            (Do::ClearSearch, _) => {
                self.search = Line::default();
                st.set_focus(SEARCH, false);
            }
            (Do::View, _) => self.turn(st),
            (Do::Sort(by), _) => {
                let o = self.kept.order;
                // The newest and the largest are what one looks for.
                let down = if o.by == by { !o.down } else { matches!(by, By::Changed | By::Size) };
                self.reorder(Order { by, down, ..o });
                // Not left for when the new order comes: if it is the same as the old one, nothing comes.
                if self.jump.is_none() {
                    st.scroll_to(self.list(), 0.0);
                }
            }
            (Do::Place(k), _) => {
                if let Some(p) = self.place(k) {
                    self.go(Place::Folder(p), Jump::Top, st);
                }
            }
            (Do::Beside, _) => {}
            (Do::List, Some(Value::Span(from, to))) if to < self.shown.count() => {
                if matches!(st.way(), Way::Key(_, m) if m.shift) {
                    if self.anchor.is_none() {
                        self.anchor = Some(self.shown.key(from.min(self.shown.count() - 1)));
                    }
                    self.span(to, false);
                } else {
                    self.only(to);
                }
            }
            (Do::List, Some(Value::Frame(r, more))) => self.frame(r, more, st),
            (Do::List, _) => {
                self.mine();
                self.unpick();
            }
            (Do::Item(k), Some(Value::Choose(how))) => self.choose_so(k, how),
            (Do::Item(k), _) => self.pressed(k, st),
            (Do::Again, _) => {
                self.trouble = None;
                self.again();
            }
            (Do::Explorer, _) => {
                if let Place::Folder(p) = self.at.clone() {
                    if self.can_leave([&p].into_iter()) {
                        self.hands.show(p, true, self.tell.clone());
                    }
                }
            }
            (Do::Hidden, _) => self.hidden(),
            (Do::Line(i), _) => {
                let Some(m) = self.menu.take() else { return };
                match (&m.of, m.verbs.get(i)) {
                    (Of::Crumbs(all), _) => {
                        if let Some((_, p)) = all.get(i) {
                            self.go(Place::Folder(p.clone()), Jump::Top, st);
                        }
                    }
                    // The one that the line names, and no newer one.
                    (_, Some(Verb::Undo)) => {
                        self.undo(m.undo.as_ref().map(|u| u.0));
                    }
                    (_, Some(v)) => self.verb(*v, m.of.clone(), st),
                    _ => {}
                }
            }
            (Do::Dismiss, _) => {
                self.menu = None;
                if let Some(Ask::Ending(..)) = self.asked.take() {
                    if self.deeds.naming.as_ref().is_some_and(|n| n.visit == self.visit) {
                        st.set_focus(NAME, true);
                    } else {
                        // It was asked on the way to another folder. The old name stays, and there is no field for it here.
                        self.deeds.naming = None;
                        self.leave_field(st);
                    }
                }
            }
            (Do::Yes, _) => self.yes(st),
            (Do::Name, v) => {
                if let Some(n) = &mut self.deeds.naming {
                    match v {
                        Some(Value::Letter(i, mark)) => n.line.go(i, mark),
                        Some(Value::Text(s)) => n.line = Line::new(&s),
                        _ => {}
                    }
                }
            }
            (Do::Undo, _) => self.undo_that(),
            (Do::Stop, _) => self.stop(),
            (Do::Read, _) => {
                if !self.deeds.failed.is_empty() {
                    self.deeds.failed.remove(0);
                }
            }
        }
    }
    fn key(&mut self, k: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        if self.menu.is_some() || self.asked.is_some() {
            return false;
        }
        let list = self.list();
        let path = st.focus() == Some(PATH.into()) && self.path.is_some();
        let search = st.focus() == Some(SEARCH.into());
        let name = st.focus() == Some(NAME.into()) && self.deeds.naming.is_some();
        self.keys = !matches!(k, Key::Back | Key::Forward);
        match k {
            Key::Back => self.step(true, st),
            Key::Forward => self.step(false, st),
            Key::Left if m.alt => self.step(true, st),
            Key::Right if m.alt => self.step(false, st),
            Key::Up if m.alt => self.up(st),
            Key::Char('d') if m.alt => self.to_path(st),
            _ if m.alt => return false,
            Key::Char('l') if m.ctrl => self.to_path(st),
            Key::Char('f') if m.ctrl => {
                if self.at == Place::Start {
                    return false;
                }
                self.search.key(Key::Char('a'), m);
                st.set_focus(SEARCH, true);
            }
            Key::F(5) => {
                self.trouble = None;
                self.again();
            }
            Key::Char('h') if m.ctrl => self.hidden(),
            Key::Char('n') if m.ctrl && m.shift => return !m.repeat && self.new_folder(st),
            Key::Char('n') if m.ctrl => self.hands.window(self.at.clone()),
            Key::Char('w') if m.ctrl => window.close(),
            _ if path || search || name => return self.write(k, m, path, st),
            _ if self.early(k, m, st) => {}
            Key::Char('a') if m.ctrl => {
                self.mine();
                if self.on_place(st) {
                    self.go_home(st);
                }
                self.chosen = (0..self.shown.count()).map(|i| self.shown.key(i)).collect();
                self.pick(false);
            }
            Key::Char('c') if m.ctrl => {
                // Only what was chosen, or it would replace what was copied before by something nobody meant.
                if self.picked_rows().is_empty() {
                    return false;
                }
                self.verb(if m.shift { Verb::CopyPath } else { Verb::Copy }, Of::Chosen, st);
            }
            Key::Char('x') if m.ctrl => {
                let rows = self.picked_rows();
                if rows.is_empty() || !self.can_change() || self.on_place(st) {
                    return false;
                }
                self.verb(Verb::Cut, Of::Chosen, st);
            }
            // One that is held down does all of these once.
            Key::Char('v' | 'z') | Key::Delete | Key::F(2) if m.repeat && (m.ctrl || !matches!(k, Key::Char(_))) => {}
            Key::Char('v') if m.ctrl => {
                let Some(to) = self.shown.folder().filter(|_| self.can_change()).map(Path::to_path_buf) else { return false };
                self.trouble = None;
                return self.paste(to);
            }
            Key::Char('z') if m.ctrl => return self.undo(None),
            Key::Delete => return self.delete(m.shift, st),
            Key::F(2) => return !self.on_place(st) && self.name_it(st),
            // Of an item that is painted the kit has told already.
            Key::Enter if m.repeat => {}
            Key::Enter if m.ctrl => {
                let folders: Vec<PathBuf> = self.paths(&self.targets(st).into_iter().filter(|i| self.shown.item(*i).folder).collect::<Vec<_>>());
                if folders.is_empty() || self.strayed {
                    return false;
                }
                if folders.len() > MANY {
                    self.asked = Some(Ask::Open(folders.into_iter().map(|p| (p, true)).collect()));
                } else {
                    self.run(folders.into_iter().map(|p| (p, true)).collect());
                }
            }
            Key::Enter => match self.focused(st) {
                Some(row) => self.enter_on(row, st),
                None => {
                    let rows = self.picked_rows();
                    if rows.is_empty() {
                        return false;
                    }
                    self.open(rows, st);
                }
            },
            Key::Menu => {
                if self.shown.folder().is_none() {
                    return false;
                }
                let at = self.focused(st).zip(self.cells.as_ref().map(|c| c.1.clone()));
                let Some((row, cells)) = at else {
                    self.menu(list, Do::List, self.area.x + 12.0, self.area.y + 8.0);
                    return true;
                };
                let r = cells.place(row);
                self.reveal(row, st);
                let y = st.scroll(list);
                // It has the focus already. This has the menu take the next key.
                st.set_focus(list.with(self.shown.key(row)), true);
                self.menu(list, Do::Item(self.shown.key(row)), self.area.x + r.x + 12.0, self.area.y + r.bottom() - y);
            }
            Key::Backspace => self.up(st),
            Key::Escape if self.uncut() => {}
            Key::Escape if self.shown.filtered() => self.search = Line::default(),
            Key::Escape => {
                self.mine();
                let some = !self.chosen.is_empty() || self.trouble.is_some() || !self.deeds.failed.is_empty();
                self.unpick();
                self.deeds.failed.clear();
                self.trouble = None;
                return some;
            }
            Key::Space if m.ctrl => {
                let Some(i) = self.focused(st) else { return false };
                self.toggle(self.shown.key(i));
            }
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown => {
                if self.shown.count() == 0 {
                    return false;
                }
                // After a click on a button the arrows go on from where one was.
                let last = self.focused(st).or_else(|| self.cursor.and_then(|k| self.shown.row(k)));
                let Some(at) = last else {
                    self.choose(0, st, true);
                    return true;
                };
                let Some(to) = self.cells.as_ref().and_then(|c| c.1.step(at, k, self.height)) else { return false };
                if m.shift {
                    self.span(to, m.ctrl);
                } else if !m.ctrl {
                    self.only(to);
                }
                self.mine();
                self.cursor = Some(self.shown.key(to));
                st.go_to(list, to, true);
            }
            Key::Char(c) if !m.ctrl => self.letter(c, st),
            _ => return false,
        }
        true
    }
    fn menu(&mut self, _: Id, action: Do, x: f32, y: f32) {
        let of = match action {
            Do::Item(k) => {
                let Some(row) = self.shown.row(k).filter(|_| self.shown.folder().is_some()) else { return };
                if self.chosen.contains(&k) {
                    // Nothing that comes later changes what it is for.
                    self.mine();
                } else {
                    self.only(row);
                }
                Of::Chosen
            }
            Do::List => match self.shown.folder() {
                Some(p) => Of::Here(p.into()),
                None => return,
            },
            Do::Place(k) => match self.place(k) {
                Some(p) => Of::Folder(p),
                None => return,
            },
            Do::Crumb(i) => match self.crumb(i) {
                Some(Place::Folder(p)) => Of::Folder(p),
                _ => return,
            },
            _ => return,
        };
        let verbs = self.verbs(&of);
        let undo = self.can_undo();
        self.menu = Some(Menu { at: (x, y), of, verbs, undo });
    }
    fn drag(&mut self, _: Id, action: Do, _: &mut State, _: Handle) {
        let Do::Item(k) = action else { return };
        let Some(row) = self.shown.row(k) else { return };
        // One that is not chosen goes alone.
        if !self.chosen.contains(&k) {
            self.only(row);
        }
        let rows = self.picked_rows();
        if !self.can_leave(self.paths(&rows).iter()) {
            return;
        }
        let items: Vec<Item> = rows.iter().map(|i| self.shown.item(*i).clone()).collect();
        let Some(folder) = self.shown.folder() else { return };
        self.pull(folder.into(), items);
    }
    fn late(&mut self) -> Option<Box<dyn FnOnce()>> {
        self.pulled()
    }
    fn middle(&mut self, action: Do, _: &mut State, _: Handle) {
        self.in_new_window(action);
    }
    fn held(&mut self, files: &Held, over: Option<Do>, st: &mut State) -> Answer {
        self.held_over(files, over, st)
    }
    fn unheld(&mut self, _: &mut State) {
        self.held_away();
    }
    fn let_go(&mut self, files: &Held, over: Option<Do>, _: &mut State, _: Handle) -> Option<Arc<AtomicBool>> {
        self.let_go_over(files, over)
    }
    fn close(&mut self) -> bool {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // SAFETY: the structure has the length that it says. How large it is when it is neither large nor away is in there.
        let scale = unsafe {
            match GetWindowPlacement(self.window.hwnd(), &mut p) {
                Ok(()) => GetDpiForWindow(self.window.hwnd()).max(96) as f32 / 96.0,
                Err(_) => return true,
            }
        };
        let r = p.rcNormalPosition;
        let size = ((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale);
        self.shared.keep(|k| k.size = size);
        true
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}
impl Page {
    fn to_path(&mut self, st: &mut State) {
        self.write_path();
        self.path_new = false;
        st.set_focus(PATH, true);
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
