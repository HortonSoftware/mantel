//! What a window has done to files: names, new folders, the clipboard, the bin, and files that are pulled in and out. It only asks for it,
//! see [`crate::work`], and shows what becomes of that.
//!
//! Every job is made from the folder and the exact names that the person saw at the press. A name is never looked up again later, so a
//! folder that changes in the meantime leads to a job that fails and not to one with another file. While the next folder is still on its
//! way, nothing is done to what can be seen of the last one.
use super::*;
use crate::path::ending;
use crate::window::Cut;
use crate::words::{called, items};
use crate::work::{self, wrong_name, Job, Tally, Task};
use mantel_kit::dropped::May;
use std::path::{Component, Prefix};
use std::sync::atomic::Ordering::SeqCst;

pub const NAME: &str = "name";
const NEW: &str = "New folder";
/// How long one can take something back by the button.
const NOTICE: Duration = Duration::from_secs(8);
/// What is over by then needs no line of its own.
pub(crate) const QUICK: Duration = Duration::from_millis(400);
/// A folder may tell late that something is in it.
const LATE: Duration = Duration::from_secs(5);
/// Files that are held over a folder this long open it.
const SPRING: Duration = Duration::from_millis(900);
/// So near to an edge they make the list scroll.
const EDGE: f32 = 36.0;
/// So far the pointer has to move after a folder has opened under it before what lies there now is meant.
const STILL: f32 = 6.0;
/// More than a name can have.
const EARLY: usize = 255;

/// A question in the window. Until it is answered nothing has happened.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Open(Vec<(PathBuf, bool)>),
    Erase(Vec<PathBuf>),
    /// The ending of a name, from one to another.
    Ending(String, String),
}
/// A name that is being written. It belongs to this file, wherever its row is by now.
pub(crate) struct Naming {
    pub visit: u64,
    folder: PathBuf,
    old: OsString,
    pub key: u64,
    is_folder: bool,
    pub line: Line,
    began: String,
    /// Why it cannot be called so.
    pub wrong: Option<String>,
    sure: bool,
    /// It ends by a key, so the focus goes back into the list.
    by_key: bool,
}
enum After {
    /// What is new is chosen.
    Show,
    /// And its name is to be written.
    Name,
    /// This was taken back.
    Undone(String),
}
pub(crate) struct Doing {
    task: Box<dyn Task>,
    /// Nothing: something is taken back.
    job: Option<Job>,
    pub so_far: Option<u16>,
    pub since: Instant,
    visit: u64,
    touched: u64,
    after: After,
    paste: Option<Paste>,
    /// What was chosen for it. If it does not come to that, it is chosen again.
    kept: Keys,
}
pub(crate) struct Notice {
    pub words: String,
    since: Instant,
    /// The number of what it tells of, if that can be taken back.
    undo: Option<u64>,
}
impl Notice {
    pub fn left(&self) -> Option<Duration> {
        NOTICE.checked_sub(self.since.elapsed()).filter(|d| !d.is_zero())
    }
}
/// Things that are new and will be chosen once the folder tells of them.
struct Fresh {
    visit: u64,
    touched: u64,
    names: Vec<OsString>,
    since: Instant,
    name: bool,
}
struct Hover {
    over: Option<Do>,
    effect: Effect,
    at: (f32, f32),
    since: Instant,
    sprung: bool,
}
#[derive(Default)]
pub(crate) struct Deeds {
    pub naming: Option<Naming>,
    pub doing: Vec<Doing>,
    pub failed: Vec<String>,
    pub notice: Option<Notice>,
    fresh: Option<Fresh>,
    hover: Option<Hover>,
    /// Where the pointer was when a folder opened under it. Until it moves, nothing in there is meant.
    landed: Option<(f32, f32)>,
    /// Keys that came before the field for the name of a new folder. They were meant for it.
    pub early: Vec<(Key, Mods)>,
    pull: Option<(PathBuf, Vec<Item>)>,
    /// What was chosen before the frame, if that adds to it.
    band: Option<Keys>,
    rolled: Option<Instant>,
    /// Goes up with everything that the person chooses, so nothing takes that away later.
    pub touched: u64,
    /// Names in this folder that are cut, and those with which something is being done.
    pub cut: Keys,
    pub busy: Keys,
    /// How many were begun and how many are over, and what the two above are made of.
    changes: u64,
    of: (u32, u64, u64),
}
impl Deeds {
    pub fn pale(&self, k: u64) -> bool {
        self.cut.contains(&k) || self.busy.contains(&k)
    }
    /// Files are held over this and would go there.
    pub fn marked(&self, d: Do) -> bool {
        self.hover.as_ref().is_some_and(|h| h.over == Some(d) && h.effect != Effect::None)
    }
    /// The view has to move by itself.
    pub fn rolls(&self) -> bool {
        self.rolled.is_some()
    }
    /// As if it had been held there for longer.
    #[cfg(test)]
    pub fn rested(&mut self, by: Duration) {
        if let Some(h) = &mut self.hover {
            h.since = h.since.checked_sub(by).unwrap();
        }
    }
    pub fn expects(&self) -> bool {
        self.fresh.is_some()
    }
}

fn one_or(what: &[PathBuf]) -> String {
    match what {
        [p] => called(p.file_name().unwrap_or(p.as_os_str())),
        _ => items(what.len()),
    }
}
/// What was done, if it was less than what was asked for. `some`: something was done all the same, such as a part of a folder.
fn part(verb: &str, what: &[PathBuf], t: Tally, some: bool) -> String {
    match t.done {
        0 if some => format!("{verb} a part of {}", one_or(what)),
        0 => format!("Nothing was {}", small(verb)),
        n => format!("{verb} {n} of {}", items(t.of as usize)),
    }
}
/// What is under way, in a few words.
pub(crate) fn doing_words(all: &[Doing]) -> String {
    let verb = |d: &Doing| match &d.job {
        Some(Job::Copy { .. }) => "Copying",
        Some(Job::Move { .. }) => "Moving",
        Some(Job::Recycle(_) | Job::Erase(_)) => "Deleting",
        Some(Job::Rename { .. }) => "Renaming",
        Some(Job::Folder { .. }) => "Making a folder",
        None => "Undoing",
    };
    let what = |d: &Doing| match &d.job {
        Some(Job::Copy { what, .. } | Job::Move { what, .. } | Job::Recycle(what) | Job::Erase(what)) => what.clone(),
        Some(Job::Rename { what, .. }) => vec![what.clone()],
        _ => vec![],
    };
    let Some(first) = all.first() else { return String::new() };
    let whats: Vec<PathBuf> = all.iter().flat_map(what).collect();
    if whats.is_empty() || all.iter().any(|d| verb(d) != verb(first)) {
        return if all.len() == 1 { verb(first).into() } else { format!("{} jobs under way", all.len()) };
    }
    format!("{} {}", verb(first), one_or(&whats))
}
/// How far all of them are together, if each says it.
pub(crate) fn doing_share(all: &[Doing]) -> Option<f32> {
    let sum = all.iter().map(|d| d.so_far.map(|n| n.min(1000) as f32)).sum::<Option<f32>>()?;
    Some(sum / 1000.0 / all.len().max(1) as f32)
}
/// "Move of 3 items" behind another word.
pub(crate) fn small(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// The drive or the share, as it stands in the path.
fn drive(p: &Path) -> String {
    match p.components().next() {
        Some(Component::Prefix(x)) => match x.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => (d as char).to_ascii_lowercase().to_string(),
            Prefix::UNC(a, b) | Prefix::VerbatimUNC(a, b) => format!("{}\\{}", a.to_string_lossy(), b.to_string_lossy()).to_lowercase(),
            _ => x.as_os_str().to_string_lossy().to_lowercase(),
        },
        _ => String::new(),
    }
}
/// Whether one of these is the folder, or has it in it.
fn has_inside(files: &[PathBuf], to: &Path) -> bool {
    files.iter().any(|f| to.ancestors().any(|a| same_path(a, f)))
}
fn is_in(file: &Path, folder: &Path) -> bool {
    file.parent().is_some_and(|p| same_path(p, folder))
}
/// What letting go would do: move on the same drive and copy to another one, unless a key says something else.
pub fn effect(files: &[PathBuf], to: &Path, m: Mods, may: May) -> Effect {
    // With Alt other programs make links, which we do not.
    if files.is_empty() || m.alt || has_inside(files, to) {
        return Effect::None;
    }
    let home = files.iter().all(|f| is_in(f, to));
    let want = match (m.ctrl, m.shift) {
        (true, false) => Effect::Copy,
        (true, true) => return Effect::None,
        // They are there already.
        _ if home => return Effect::None,
        (false, true) => Effect::Move,
        _ if files.iter().all(|f| drive(f) == drive(to)) => Effect::Move,
        _ => Effect::Copy,
    };
    match want {
        Effect::Copy if may.copy => Effect::Copy,
        Effect::Move if may.moves => Effect::Move,
        // Whoever only lends them, such as a program that has unpacked them for a moment.
        Effect::Move if may.copy && !m.shift => Effect::Copy,
        _ => Effect::None,
    }
}

impl Page {
    /// Something can be done to what is seen: it is a folder that can be read, and the one where one is.
    pub(crate) fn can_change(&self) -> bool {
        self.shown.folder().is_some() && self.settled() && !matches!(self.shown.how, How::Failed(_))
    }
    fn told(&self) -> Told {
        self.tell.told.clone()
    }
    fn owner(&self) -> isize {
        self.window.hwnd().0 as isize
    }
    fn begin(&mut self, job: Job, after: After, paste: Option<Paste>) {
        let task = self.shared.parts.work.begin(job.clone(), self.owner(), self.told());
        self.follow(task, Some(job), after, paste);
    }
    fn follow(&mut self, task: Box<dyn Task>, job: Option<Job>, after: After, paste: Option<Paste>) {
        self.deeds.notice = None;
        self.deeds.changes += 1;
        let (visit, touched) = (self.visit, self.deeds.touched);
        self.deeds.doing.push(Doing { task, job, so_far: None, since: Instant::now(), visit, touched, after, paste, kept: Keys::default() });
    }
    /// What has become of all that was begun.
    fn take_ended(&mut self) {
        let mut i = 0;
        while i < self.deeds.doing.len() {
            match self.deeds.doing[i].task.state() {
                work::State::Going(n) => {
                    self.deeds.doing[i].so_far = n;
                    i += 1;
                }
                end => {
                    let d = self.deeds.doing.remove(i);
                    self.deeds.changes += 1;
                    self.ended(d, end);
                }
            }
        }
    }
    /// Once before each painting.
    pub(crate) fn watch(&mut self, st: &mut State) {
        self.take_ended();
        if self.deeds.notice.as_ref().is_some_and(|n| n.left().is_none() || n.undo.is_some_and(|u| self.shared.parts.work.which() != Some(u))) {
            self.deeds.notice = None;
        }
        self.freshen(st);
        self.fade();
    }
    fn ended(&mut self, d: Doing, end: work::State) {
        let tally = d.task.tally();
        let less = tally.filter(|t| t.done < t.of);
        let still = d.visit == self.visit && d.touched == self.deeds.touched;
        if still && !d.kept.is_empty() && (less.is_some() || !matches!(end, work::State::Done(_))) {
            // What it was for is mostly still there, and the next key is about that.
            self.chosen = d.kept.clone();
            self.pick(true);
            self.strayed &= self.chosen.is_empty();
        }
        if let Some(n) = tally.map(|t| t.over).filter(|n| *n > 0) {
            self.trouble = Some(if n == 1 { "The file it had replaced is not back.".into() } else { format!("The {n} files they had replaced are not back.") });
        }
        if matches!(d.after, After::Name) && !matches!(end, work::State::Done(_)) {
            self.deeds.early.clear();
        }
        let (new, whole) = match end {
            work::State::Done(p) => (p, true),
            work::State::Stopped(p) => (p, false),
            work::State::Failed(why) => return self.deeds.failed.push(why),
            work::State::Going(_) => return,
        };
        if let Some(p) = d.paste.as_ref().filter(|p| whole && less.is_none() && p.cut) {
            self.hands.cut_done(self.window, p);
        }
        // Only what is in the folder that is still open, and only if the person has chosen nothing else since.
        if let (true, Place::Folder(at)) = (still, &self.at) {
            let names: Vec<OsString> = new.iter().filter(|p| is_in(p, at)).filter_map(|p| p.file_name().map(OsStr::to_owned)).collect();
            if !names.is_empty() {
                self.deeds.fresh = Some(Fresh { visit: d.visit, touched: d.touched, names, since: Instant::now(), name: matches!(d.after, After::Name) });
            }
        }
        let some = d.task.which().is_some();
        let words = match (&d.job, &d.after) {
            _ if !whole => "Stopped".into(),
            (Some(Job::Copy { what, .. }), _) if less.is_some() => part("Copied", what, less.unwrap_or_default(), some),
            (Some(Job::Move { what, .. }), _) if less.is_some() => part("Moved", what, less.unwrap_or_default(), some),
            (Some(Job::Recycle(what) | Job::Erase(what)), _) if less.is_some() => part("Deleted", what, less.unwrap_or_default(), some),
            (_, After::Undone(what)) => format!("Undone: {}", small(what)),
            (Some(Job::Copy { what, to }), _) => format!("Copied {}{}", one_or(what), self.whither(to)),
            (Some(Job::Move { what, to }), _) => format!("Moved {}{}", one_or(what), self.whither(to)),
            (Some(Job::Recycle(what)), _) => format!("Deleted {}", one_or(what)),
            (Some(Job::Erase(what)), _) => format!("Deleted {} for good", one_or(what)),
            // One sees that.
            (Some(Job::Rename { .. } | Job::Folder { .. }) | None, _) => return,
        };
        let undo = d.task.which().filter(|_| !matches!(d.after, After::Undone(_)));
        self.deeds.notice = Some(Notice { words, since: Instant::now(), undo });
    }
    fn whither(&self, to: &Path) -> String {
        if matches!(&self.at, Place::Folder(p) if same_path(p, to)) {
            String::new()
        } else {
            format!(" to {}", called(self.place_name(to).as_ref()))
        }
    }
    fn place_name(&self, to: &Path) -> String {
        crate::path::name(&Place::Folder(to.into()), &self.known())
    }
    /// Chooses what is new, once all of it is there.
    fn freshen(&mut self, st: &mut State) {
        let Some(f) = self.deeds.fresh.take() else { return };
        let early = std::mem::take(&mut self.deeds.early);
        // Somebody writes in another field by now, and that stays as it is.
        if self.in_field(st) {
            return;
        }
        // Never under a menu or a question: what those are for must not change.
        if f.visit != self.visit || f.touched != self.deeds.touched || self.menu.is_some() || self.asked.is_some() || self.deeds.naming.is_some() {
            return;
        }
        if !self.settled() {
            (self.deeds.fresh, self.deeds.early) = (Some(f), early);
            return;
        }
        let keys: Keys = f.names.iter().map(|n| key(n)).collect();
        let find = |p: &Page| (0..p.shown.count()).filter(|i| keys.contains(&p.shown.key(*i))).collect::<Vec<usize>>();
        let mut rows = find(self);
        if rows.len() < keys.len() && self.shown.filtered() && self.shown.items.iter().filter(|i| keys.contains(&key(&i.name))).count() == keys.len() {
            // The search would keep them from being seen.
            self.search = Line::default();
            self.adopt(st);
            rows = find(self);
        }
        if rows.len() < keys.len() && f.since.elapsed() < LATE {
            (self.deeds.fresh, self.deeds.early) = (Some(f), early);
            return;
        }
        let Some(&first) = rows.first() else { return };
        self.choose(first, st, self.keys);
        // That was not the person, so what comes out of the next job may still be chosen after this.
        self.deeds.touched = f.touched;
        if rows.len() > 1 {
            self.chosen = rows.iter().map(|i| self.shown.key(*i)).collect();
            self.pick(false);
        }
        if f.name && self.name_it(st) {
            for (k, m) in early {
                if self.deeds.naming.is_some() && self.asked.is_none() {
                    self.name_key(k, m, st);
                }
            }
        }
    }
    /// One writes a path, or what is searched for.
    fn in_field(&self, st: &State) -> bool {
        [PATH, SEARCH].iter().any(|f| st.focus() == Some((*f).into()))
    }
    /// One of the places at the left has the focus, so the keys are not about the list.
    pub(crate) fn on_place(&self, st: &State) -> bool {
        let of = |s: &Shortcut| Id::from("places").with(key(s.path.as_os_str()));
        self.known().iter().any(|s| st.focus() == Some(of(s)))
    }
    /// A key that comes while a new folder is on its way, whose name one will write next. True: it is kept for that.
    pub(crate) fn early(&mut self, k: Key, m: Mods, st: &State) -> bool {
        let now = (self.visit, self.deeds.touched);
        let job = |d: &Doing| (d.visit, d.touched) == now && matches!(d.after, After::Name);
        let soon = self.deeds.doing.iter().any(job) || self.deeds.fresh.as_ref().is_some_and(|f| f.name && (f.visit, f.touched) == now);
        if !soon || self.deeds.naming.is_some() || self.in_field(st) || m.ctrl || m.alt {
            return false;
        }
        match k {
            Key::Escape => {
                // The folder comes, but nobody wants to write its name.
                self.deeds.early.clear();
                self.deeds.doing.iter_mut().filter(|d| job(d)).for_each(|d| d.after = After::Show);
                self.deeds.fresh.iter_mut().for_each(|f| f.name = false);
            }
            Key::Char(_) | Key::Space | Key::Backspace | Key::Delete | Key::Enter => {
                if self.deeds.early.len() < EARLY {
                    self.deeds.early.push((if k == Key::Space { Key::Char(' ') } else { k }, m));
                }
            }
            _ => return false,
        }
        true
    }
    /// Which names are paler than the others.
    fn fade(&mut self) {
        let mut cut = self.shared.cut();
        if cut.as_ref().is_some_and(|c| c.turn != self.hands.turn()) {
            cut = None;
        }
        let of = (cut.as_ref().map_or(0, |c| c.turn), self.shown.visit, self.deeds.changes);
        if of == self.deeds.of {
            return;
        }
        self.deeds.of = of;
        let Some(at) = self.shown.folder() else { return };
        let here = |all: &[PathBuf]| all.iter().filter(|p| is_in(p, at)).filter_map(|p| p.file_name().map(key)).collect::<Vec<_>>();
        self.deeds.cut = cut.iter().flat_map(|c| here(&c.paths)).collect();
        let gone = self.deeds.doing.iter().filter_map(|d| match &d.job {
            Some(Job::Move { what, .. } | Job::Recycle(what) | Job::Erase(what)) => Some(here(what)),
            _ => None,
        });
        self.deeds.busy = gone.flatten().collect();
    }

    // Names.

    /// Writes the name of the one that is chosen.
    pub(crate) fn name_it(&mut self, st: &mut State) -> bool {
        let rows = self.picked_rows();
        let ([row], true, Some(folder)) = (&rows[..], self.can_change(), self.shown.folder()) else { return false };
        let i = self.shown.item(*row);
        let text = i.name.to_string_lossy();
        let mut line = Line::new(&text);
        let began = line.text();
        // The ending mostly stays, so it is not marked.
        let end = if i.folder { None } else { Path::new(&began).extension().map(|e| e.to_string_lossy().chars().count() + 1) };
        let n = began.chars().count() - end.unwrap_or(0);
        // From behind, so that of a long one the beginning is seen.
        line.go(n, false);
        line.go(0, true);
        self.deeds.naming =
            Some(Naming { visit: self.visit, folder: folder.into(), old: i.name.clone(), key: self.shown.key(*row), is_folder: i.folder, line, began, wrong: None, sure: false, by_key: false });
        self.mine();
        self.reveal(*row, st);
        st.pin(Some(NAME.into()));
        st.set_focus(NAME, true);
        true
    }
    /// Before each painting: whoever goes elsewhere is done with the name.
    pub(crate) fn mind_name(&mut self, st: &mut State) {
        let away = self.deeds.naming.as_ref().is_some_and(|n| n.visit != self.visit || st.focus() != Some(NAME.into()));
        if away && self.asked.is_none() {
            let menu = self.menu.take();
            self.name_done(st);
            if self.deeds.naming.is_none() {
                self.menu = menu;
            }
        }
        st.pin(self.deeds.naming.is_some().then(|| NAME.into()));
    }
    /// The name is written. If it cannot be had, the field stays and it is said why.
    fn name_done(&mut self, st: &mut State) {
        let Some(mut n) = self.deeds.naming.take() else { return };
        let text = n.line.text();
        let here = n.visit == self.visit;
        if text == n.began {
            if n.by_key && here {
                self.go_home(st);
            }
            return;
        }
        let there = here && self.shown.visit == self.visit;
        n.wrong = wrong_name(text.as_ref()).or_else(|| {
            if !there {
                None
            } else if self.shown.how == How::Ready && !self.shown.items.iter().any(|i| i.name == n.old) {
                Some(format!("{} is not here any more.", called(&n.old)))
            } else {
                // Its own name in other letters is a new one, too.
                self.shown.items.iter().find(|i| i.name != n.old && same(&i.name, text.as_ref())).map(|i| format!("There is already {} here.", called(&i.name)))
            }
        });
        if n.wrong.is_some() {
            // Somebody who has left the folder has left this as well.
            if here {
                n.by_key = false;
                self.deeds.naming = Some(n);
                st.set_focus(NAME, true);
            }
            return;
        }
        let (was, new) = (ending(&n.old), ending(text.as_ref()));
        if !n.is_folder && !n.sure && !was.is_empty() && was != new {
            self.asked = Some(Ask::Ending(was, new));
            self.deeds.naming = Some(n);
            st.set_focus(NAME, true);
            return;
        }
        if (n.by_key || n.sure) && here {
            self.go_home(st);
        }
        self.begin(Job::Rename { what: n.folder.join(&n.old), name: text.into() }, After::Show, None);
        // By a click elsewhere something else is chosen now, and that stays.
        if !n.by_key {
            if let Some(d) = self.deeds.doing.last_mut() {
                d.touched = u64::MAX;
            }
        }
    }
    /// A key while a name is written.
    pub(crate) fn name_key(&mut self, k: Key, m: Mods, st: &mut State) {
        match k {
            Key::Enter if m.repeat => return,
            Key::Enter => {
                if let Some(n) = &mut self.deeds.naming {
                    n.by_key = true;
                }
                self.name_done(st);
            }
            Key::Escape => {
                self.deeds.naming = None;
                self.go_home(st);
            }
            _ => {
                let Some(n) = &mut self.deeds.naming else { return };
                if n.line.key(k, m) {
                    n.wrong = None;
                }
            }
        }
        // One sees what one writes.
        if let Some(row) = self.deeds.naming.as_ref().and_then(|n| self.shown.row(n.key)) {
            self.reveal(row, st);
        }
        st.pin(self.deeds.naming.is_some().then(|| NAME.into()));
    }
    pub(crate) fn new_folder(&mut self, st: &mut State) -> bool {
        let made = self.deeds.doing.iter().any(|d| d.visit == self.visit && matches!(d.job, Some(Job::Folder { .. })));
        let (true, false, Some(inside)) = (self.can_change(), made, self.shown.folder().map(Path::to_path_buf)) else { return false };
        // First the name that is being written, as after a click elsewhere.
        if let Some(n) = &mut self.deeds.naming {
            n.by_key = false;
            self.name_done(st);
            if self.deeds.naming.is_some() || self.asked.is_some() {
                return true;
            }
            self.go_home(st);
        }
        // It would not be found by what is searched for, and its name could not be written in a field that keeps the focus.
        if self.shown.filtered() || self.in_field(st) {
            if self.shown.filtered() {
                self.search = Line::default();
            }
            self.leave_field(st);
        }
        self.deeds.early.clear();
        self.begin(Job::Folder { inside, name: NEW.into() }, After::Name, None);
        true
    }

    // The clipboard.

    pub(crate) fn cut(&mut self, paths: Vec<PathBuf>) {
        match self.hands.cut(self.window, &paths) {
            Ok(()) => self.shared.set_cut(Some(Cut { paths, turn: self.hands.turn() })),
            Err(e) => self.trouble = Some(format!("Not cut: {e}")),
        }
    }
    /// Takes back a cut of something in this folder.
    pub(crate) fn uncut(&mut self) -> bool {
        if self.deeds.cut.is_empty() {
            return false;
        }
        let Some(c) = self.shared.cut() else { return false };
        self.hands.forget(self.window, c.turn);
        self.shared.set_cut(None);
        true
    }
    pub(crate) fn paste(&mut self, to: PathBuf) -> bool {
        let Some(p) = self.hands.pasted() else { return false };
        // The same thing once more before it is done.
        if p.cut && self.deeds.doing.iter().any(|d| d.paste.as_ref() == Some(&p)) {
            return true;
        }
        if has_inside(&p.paths, &to) {
            self.trouble = Some("A folder cannot go into itself.".into());
            return true;
        }
        if !p.cut {
            self.begin(Job::Copy { what: p.paths, to }, After::Show, None);
            return true;
        }
        let what: Vec<PathBuf> = p.paths.iter().filter(|f| !is_in(f, &to)).cloned().collect();
        if !what.is_empty() {
            self.begin(Job::Move { what, to }, After::Show, Some(p));
        }
        true
    }

    // Away with it.

    /// What is chosen, and only that. The key that is still down, or pressed once more, finds nothing chosen.
    pub(crate) fn delete(&mut self, for_good: bool, st: &mut State) -> bool {
        let rows = self.picked_rows();
        if rows.is_empty() || !self.can_change() || self.on_place(st) {
            return false;
        }
        let paths = self.paths(&rows);
        if for_good {
            // The answer is about these, also if there are others of the same names by then.
            self.shared.parts.work.remember(&paths);
            self.asked = Some(Ask::Erase(paths));
            // So the first button has the focus, which is the safe one.
            st.set_focus(st.focus().unwrap_or(self.list()), true);
        } else {
            self.away(Job::Recycle(paths));
        }
        true
    }
    fn away(&mut self, job: Job) {
        self.begin(job, After::Show, None);
        if let Some(d) = self.deeds.doing.last_mut() {
            d.kept = self.chosen.clone();
        }
        self.unpick();
        self.strayed = true;
    }
    /// The last thing, whatever it is, or only the one with this number.
    pub(crate) fn undo(&mut self, which: Option<u64>) -> bool {
        // It may have ended since the last painting, and the key would be lost.
        self.take_ended();
        // The last thing is still under way, and before it was another one.
        if !self.deeds.doing.is_empty() || !self.settled() {
            return false;
        }
        let work = self.shared.parts.work.clone();
        let Some((now, words)) = self.can_undo() else { return false };
        // What is said about it has to be about the same one.
        let Some(task) = work.undo(Some(which.unwrap_or(now)), self.owner(), self.told()) else { return false };
        self.follow(task, None, After::Undone(words), None);
        true
    }
    /// The number and the words of what would be taken back.
    pub(crate) fn can_undo(&self) -> Option<(u64, String)> {
        let w = &self.shared.parts.work;
        let (now, words) = (w.which().filter(|_| self.deeds.doing.is_empty())?, w.last()?);
        // Another window may be faster than two questions.
        (w.which() == Some(now)).then_some((now, words))
    }
    /// The button beside what was just done, for that alone.
    pub(crate) fn undo_that(&mut self) {
        let Some(n) = self.deeds.notice.take() else { return };
        if n.undo.is_some() {
            self.undo(n.undo);
        }
    }
    pub(crate) fn undoable(&self) -> bool {
        self.deeds.notice.as_ref().is_some_and(|n| n.undo.is_some()) && self.settled() && self.deeds.doing.is_empty()
    }
    pub(crate) fn stop(&mut self) {
        self.deeds.doing.iter().for_each(|d| d.task.stop());
    }
    pub(crate) fn yes(&mut self, st: &mut State) {
        match self.asked.take() {
            Some(Ask::Open(all)) => self.run(all),
            Some(Ask::Erase(all)) => self.away(Job::Erase(all)),
            Some(Ask::Ending(..)) => {
                if let Some(n) = &mut self.deeds.naming {
                    n.sure = true;
                }
                self.name_done(st);
            }
            None => {}
        }
    }

    // The mouse.

    /// A frame over the list.
    pub(crate) fn frame(&mut self, r: shapes::Rect, more: bool, st: &State) {
        if self.deeds.band.is_none() {
            self.mine();
            self.click = None;
            let adds = matches!(st.way(), Way::Pointer(m) if m.ctrl);
            self.deeds.band = Some(if adds { self.chosen.clone() } else { Keys::default() });
        }
        let Some((_, cells)) = &self.cells else { return };
        let hit = |i: &usize| {
            let c = cells.place(*i);
            *i < self.shown.count() && c.x < r.right() && c.right() > r.x && c.y < r.bottom() && c.bottom() > r.y
        };
        let rows: Vec<usize> = cells.near(r.y, r.bottom()).filter(hit).collect();
        self.chosen = self.deeds.band.clone().unwrap_or_default();
        self.chosen.extend(rows.iter().map(|i| self.shown.key(*i)));
        // The keys go on from there.
        if let Some(i) = rows.first() {
            (self.anchor, self.cursor) = (Some(self.shown.key(*i)), Some(self.shown.key(*i)));
        }
        self.pick(false);
        if !more {
            self.deeds.band = None;
        }
    }
    /// Before each painting: near its edges the list moves by itself while something is held.
    pub(crate) fn roll(&mut self, st: &mut State) {
        let list = self.list();
        let band = st.band().filter(|b| b.0 == list);
        if band.is_none() {
            self.deeds.band = None;
        }
        let (at, inside) = match (&band, &self.deeds.hover) {
            (Some(_), _) => (st.pointer(), 0.0),
            (None, Some(h)) => (Some(h.at).filter(|p| self.area.contains(p.0, p.1)), EDGE),
            _ => (None, 0.0),
        };
        let v = self.area;
        let by = at.map_or(0.0, |(_, y)| (y - (v.bottom() - inside)).max(0.0) - (v.y + inside - y).max(0.0));
        let most = self.cells.as_ref().map_or(0.0, |c| (c.1.total - self.height).max(0.0));
        let was = st.scroll(list);
        if by == 0.0 || (by < 0.0 && was <= 0.0) || (by > 0.0 && was >= most) {
            self.deeds.rolled = None;
            return;
        }
        let took = self.deeds.rolled.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.05));
        st.scroll_to(list, (was + by.clamp(-EDGE, EDGE) * 25.0 * took).clamp(0.0, most));
        if let Some((_, r)) = st.band() {
            self.frame(r, true, st);
        }
    }
    pub(crate) fn in_new_window(&self, d: Do) {
        let to = match d {
            Do::Item(k) => self.shown.row(k).filter(|i| self.shown.item(*i).folder).and_then(|i| self.paths(&[i]).pop()),
            Do::Place(k) => self.place(k),
            Do::Crumb(i) => match self.crumb(i) {
                Some(Place::Folder(p)) => Some(p),
                _ => None,
            },
            _ => None,
        };
        if let Some(p) = to {
            self.hands.window(Place::Folder(p));
        }
    }
    pub(crate) fn pull(&mut self, folder: PathBuf, all: Vec<Item>) {
        self.deeds.pull = Some((folder, all));
    }
    pub(crate) fn pulled(&mut self) -> Option<Box<dyn FnOnce()>> {
        let (folder, all) = self.deeds.pull.take()?;
        let (hands, shared, tell, window) = (self.hands.clone(), self.shared.clone(), self.tell.clone(), self.window);
        Some(Box::new(move || {
            shared.pulling.store(true, SeqCst);
            let done = hands.drag(window, &folder, &all);
            shared.pulling.store(false, SeqCst);
            if let Err(e) = done {
                tell.trouble(format!("Not handed over: {e}"));
            }
        }))
    }
    /// Where it would go, and what would become of it.
    fn aim(&self, held: &Held, over: Option<Do>) -> (Option<Do>, Option<PathBuf>, Effect) {
        let open = self.shown.folder().filter(|_| self.can_change()).map(Path::to_path_buf);
        // The one that lies there was not there when they were brought here.
        let still = self.deeds.landed.is_some_and(|(x, y)| (held.at.0 - x).hypot(held.at.1 - y) < STILL);
        let over = if still && matches!(over, Some(Do::Item(_))) { Some(Do::List) } else { over };
        let (over, to) = match over {
            Some(Do::Item(k)) if self.settled() => match self.shown.row(k).filter(|i| self.shown.item(*i).folder) {
                Some(i) => (over, self.paths(&[i]).pop()),
                None => (Some(Do::List), open),
            },
            Some(Do::List | Do::Name) => (Some(Do::List), open),
            Some(d @ Do::Place(k)) => (Some(d), self.place(k)),
            Some(d @ Do::Crumb(i)) => match self.crumb(i) {
                Some(Place::Folder(p)) => (Some(d), Some(p)),
                _ => (None, None),
            },
            _ => (None, None),
        };
        let e = to.as_ref().map_or(Effect::None, |t| effect(&held.files, t, held.mods, held.may));
        (over.filter(|_| to.is_some()), to, e)
    }
    pub(crate) fn held_over(&mut self, held: &Held, over: Option<Do>, st: &State) -> Answer {
        let (over, to, effect) = self.aim(held, over);
        self.deeds.landed = self.deeds.landed.filter(|(x, y)| (held.at.0 - x).hypot(held.at.1 - y) < STILL);
        let was = self.deeds.hover.take().filter(|h| h.over == over);
        let mut h = Hover { over, effect, at: held.at, since: was.as_ref().map_or_else(Instant::now, |h| h.since), sprung: was.is_some_and(|h| h.sprung) };
        let words = to.as_ref().and_then(|t| match effect {
            Effect::None => None,
            Effect::Copy => Some(("Copy to %1", self.place_name(t))),
            Effect::Move => Some(("Move to %1", self.place_name(t))),
        });
        let mut open = None;
        // What is held is itself no place to go to.
        if let Some(t) = to.filter(|t| over != Some(Do::List) && !h.sprung && h.since.elapsed() >= SPRING && !held.files.contains(t)) {
            (h.sprung, open) = (true, Some(t));
        }
        self.deeds.hover = Some(h);
        if let Some(t) = open.filter(|t| !matches!(&self.at, Place::Folder(p) if same_path(p, t))) {
            self.go(Place::Folder(t), Jump::Top, st);
            self.deeds.landed = Some(held.at);
        }
        Answer { effect, words }
    }
    pub(crate) fn held_away(&mut self) {
        (self.deeds.hover, self.deeds.rolled, self.deeds.landed) = (None, None, None);
    }
    pub(crate) fn let_go_over(&mut self, held: &Held, over: Option<Do>) -> Option<Arc<AtomicBool>> {
        let (_, to, effect) = self.aim(held, over);
        self.held_away();
        let to = to?;
        let what = held.files.to_vec();
        match effect {
            Effect::None => return None,
            Effect::Copy => self.begin(Job::Copy { what, to }, After::Show, None),
            Effect::Move => {
                let what = what.into_iter().filter(|f| !is_in(f, &to)).collect();
                self.begin(Job::Move { what, to }, After::Show, None)
            }
        }
        // One of our own windows does not take its files away, and it should not stand still for as long as this lasts.
        if self.shared.pulling.load(SeqCst) {
            return None;
        }
        // Set by the work itself. A window that is hidden or closed would not see the end of it.
        let done = Arc::new(AtomicBool::new(false));
        self.deeds.doing.last()?.task.at_end(done.clone());
        Some(done)
    }
    /// The question that is open: its words, and what the button that does it says.
    pub(crate) fn question(&self) -> Option<(String, &'static str, bool)> {
        Some(match self.asked.as_ref()? {
            Ask::Open(all) => (format!("Open {} at once?", items(all.len())), "Open", false),
            Ask::Erase(all) => (format!("Delete {} for good?", one_or(all)), "Delete", true),
            Ask::Ending(was, new) if new.is_empty() => (format!("Take off the ending .{}?", plain(was.as_ref())), "Take off", false),
            Ask::Ending(was, new) => (format!("Change the ending from .{} to .{}?", plain(was.as_ref()), plain(new.as_ref())), "Change", false),
        })
    }
}
