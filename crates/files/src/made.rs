//! Made-up folders, places and pictures, for tests and for pictures of the window. No disk is touched.
use crate::lock;
use crate::seen::*;
use crate::work::{Job, State, Tally, Task, Work};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// Something in a folder. Where it ends in a backslash it is a folder.
pub fn item(name: &str, size: u64, changed: u64) -> Item {
    let (name, folder) = name.strip_suffix('\\').map_or((name, false), |n| (n, true));
    Item { name: name.into(), folder, link: false, hidden: name.starts_with('.'), away: false, size: if folder { 0 } else { size }, changed }
}

struct Kept {
    items: Vec<Item>,
    how: How,
    version: u64,
    told: Vec<Told>,
}
/// As in Windows, large and small letters are the same in a path.
fn low(p: &Path) -> PathBuf {
    p.to_string_lossy().to_lowercase().into()
}
#[derive(Clone, Default)]
pub struct Folders(Arc<Mutex<HashMap<PathBuf, Kept>>>, Arc<Mutex<Vec<PathBuf>>>);
impl Folders {
    pub fn put(&self, path: &str, items: Vec<Item>) {
        self.say(path, Some(items), How::Ready)
    }
    /// Without items it still has what it had.
    pub fn say(&self, path: &str, items: Option<Vec<Item>>, how: How) {
        let told = {
            let mut all = lock(&self.0);
            let k = all.entry(low(path.as_ref())).or_insert(Kept { items: vec![], how: How::Ready, version: 0, told: vec![] });
            if let Some(i) = items {
                k.items = i;
            }
            (k.how, k.version) = (how, k.version + 1);
            k.told.clone()
        };
        told.iter().for_each(|t| t());
    }
    pub fn change(&self, path: &str, f: impl FnOnce(&mut Vec<Item>)) {
        let mut items = lock(&self.0)[&low(path.as_ref())].items.clone();
        f(&mut items);
        self.put(path, items);
    }
    /// Which ones were read, since the last time.
    pub fn read(&self) -> Vec<PathBuf> {
        std::mem::take(&mut lock(&self.1))
    }
}
struct Open {
    all: Folders,
    path: PathBuf,
    order: Mutex<Order>,
    last: Mutex<Option<(u64, Order, Arc<Seen>)>>,
}
impl Disk for Folders {
    fn open(&self, path: PathBuf, order: Order, told: Told) -> Box<dyn Folder> {
        lock(&self.1).push(path.clone());
        if let Some(k) = lock(&self.0).get_mut(&low(&path)) {
            k.told.push(told);
        }
        Box::new(Open { all: self.clone(), path, order: Mutex::new(order), last: Mutex::default() })
    }
}
impl Folder for Open {
    fn seen(&self) -> Arc<Seen> {
        let all = lock(&self.all.0);
        let Some(k) = all.get(&low(&self.path)) else { return Arc::new(Seen { items: Arc::default(), how: How::Failed(Why::Gone), version: 1, left: 0 }) };
        let (order, mut last) = (*lock(&self.order), lock(&self.last));
        if let Some((_, _, s)) = last.as_ref().filter(|l| (l.0, l.1) == (k.version, order)) {
            return s.clone();
        }
        let mut items: Vec<Item> = k.items.iter().filter(|i| order.hidden || !i.hidden).cloned().collect();
        crate::order::sort(&mut items, order);
        let left = k.items.len() - items.len();
        // Like the disk: what looks the same is no news.
        let s = match last.as_ref() {
            Some((_, _, s)) if *s.items == items && s.how == k.how && s.left == left => s.clone(),
            l => Arc::new(Seen { items: Arc::new(items), how: k.how.clone(), version: l.map_or(1, |l| l.2.version + 1), left }),
        };
        *last = Some((k.version, order, s.clone()));
        s
    }
    fn order(&self, order: Order) {
        *lock(&self.order) = order;
    }
    fn again(&self) {
        lock(&self.all.1).push(self.path.clone());
    }
}
pub struct Fixed(pub Arc<Vec<Shortcut>>);
impl Fixed {
    pub fn some() -> Fixed {
        const GB: u64 = 1 << 30;
        let of = |name: &str, path: &str, sign, room| Shortcut { name: name.into(), path: path.into(), sign, room };
        let own = |name: &str, sign| of(name, &format!(r"C:\Users\someone\{name}"), sign, None);
        Fixed(Arc::new(vec![
            of("someone", r"C:\Users\someone", Sign::Home, None),
            own("Desktop", Sign::Desktop),
            own("Documents", Sign::Documents),
            own("Downloads", Sign::Downloads),
            own("Pictures", Sign::Pictures),
            own("Music", Sign::Music),
            own("Videos", Sign::Videos),
            own("Cloud", Sign::Cloud),
            of("Windows (C:)", r"C:\", Sign::Drive, Some((212 * GB, 930 * GB))),
            of("Work (D:)", r"D:\", Sign::Drive, Some((61 * GB, 1863 * GB))),
            of("Stick (E:)", r"E:\", Sign::Removable, Some((27 * GB, 29 * GB))),
            of("Archive (N:)", r"N:\", Sign::Network, None),
        ]))
    }
}
impl Places for Fixed {
    fn all(&self) -> Arc<Vec<Shortcut>> {
        self.0.clone()
    }
    fn again(&self) {}
}

/// No pictures at all: the window shows its own signs.
pub struct Blind;
impl Pictures for Blind {
    fn want(&self, _: Vec<Want>) {}
    fn get(&self, _: &Want) -> Option<Arc<Pixels>> {
        None
    }
}

#[derive(Default)]
struct Asked {
    jobs: Vec<Job>,
    all: Vec<Begun>,
    last: Vec<(u64, String)>,
    undone: Vec<String>,
    remembered: Vec<PathBuf>,
    /// The one that is being taken back now, with what it was.
    busy: Option<(usize, (u64, String))>,
    count: u64,
}
struct Begun {
    state: State,
    stopped: bool,
    /// What it can be taken back as.
    words: Option<String>,
    told: Told,
    which: Option<u64>,
    tally: Option<Tally>,
    ends: Vec<Arc<AtomicBool>>,
}
/// Does nothing to any file. It writes down what it was asked for, and a test says what becomes of it.
#[derive(Clone, Default)]
pub struct Works(Arc<Mutex<Asked>>);
struct One(Works, usize);
impl Works {
    /// Since the last time.
    pub fn asked(&self) -> Vec<Job> {
        std::mem::take(&mut lock(&self.0).jobs)
    }
    pub fn undone(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.0).undone)
    }
    /// What the person was asked about.
    pub fn remembered(&self) -> Vec<PathBuf> {
        std::mem::take(&mut lock(&self.0).remembered)
    }
    /// How many were begun, and how many of them were stopped by the person.
    pub fn count(&self) -> (usize, usize) {
        let a = lock(&self.0);
        (a.all.len(), a.all.iter().filter(|o| o.stopped).count())
    }
    /// Of the one that was begun last.
    pub fn say(&self, state: State) {
        let i = lock(&self.0).all.len() - 1;
        self.say_of(i, state)
    }
    pub fn say_of(&self, i: usize, state: State) {
        let told = {
            let mut a = lock(&self.0);
            if matches!(state, State::Done(_) | State::Stopped(_)) && a.all[i].tally.is_none_or(|t| t.done > 0) {
                if let Some(words) = a.all[i].words.take() {
                    a.count += 1;
                    let n = a.count;
                    a.last.push((n, words));
                    a.all[i].which = Some(n);
                }
            }
            if !matches!(state, State::Going(_)) {
                // What could not be taken back stays on the list.
                if let Some((_, was)) = a.busy.take_if(|b| b.0 == i).filter(|_| matches!(state, State::Failed(_))) {
                    a.last.push(was);
                    a.last.sort_by_key(|l| l.0);
                }
                a.all[i].ends.drain(..).for_each(|f| f.store(true, SeqCst));
            }
            a.all[i].state = state;
            a.all[i].told.clone()
        };
        told();
    }
    /// Only a part of it was done.
    pub fn partly(&self, new: &[&str], tally: Tally) {
        if let Some(b) = lock(&self.0).all.last_mut() {
            b.tally = Some(tally);
        }
        self.done(new);
    }
    /// It is done, and this is new.
    pub fn done(&self, new: &[&str]) {
        self.say(State::Done(new.iter().map(PathBuf::from).collect()))
    }
    fn new(&self, words: Option<String>, told: Told) -> Box<dyn Task> {
        let mut a = lock(&self.0);
        a.all.push(Begun { state: State::Going(None), stopped: false, words, told, which: None, tally: None, ends: vec![] });
        Box::new(One(self.clone(), a.all.len() - 1))
    }
}
impl Work for Works {
    fn begin(&self, job: Job, _: isize, told: Told) -> Box<dyn Task> {
        let of = |what: &[PathBuf]| match what {
            [p] => format!("\u{201c}{}\u{201d}", p.file_name().unwrap_or_default().to_string_lossy()),
            _ => format!("{} items", what.len()),
        };
        let words = match &job {
            Job::Copy { what, .. } => Some(format!("Copy of {}", of(what))),
            Job::Move { what, .. } => Some(format!("Move of {}", of(what))),
            Job::Recycle(what) => Some(format!("Delete of {}", of(what))),
            Job::Rename { what, .. } => Some(format!("Rename of {}", of(std::slice::from_ref(what)))),
            Job::Folder { name, .. } => Some(format!("New folder \u{201c}{}\u{201d}", name.to_string_lossy())),
            Job::Erase(_) => None,
        };
        lock(&self.0).jobs.push(job);
        self.new(words, told)
    }
    fn remember(&self, what: &[PathBuf]) {
        lock(&self.0).remembered = what.to_vec();
    }
    fn last(&self) -> Option<String> {
        let a = lock(&self.0);
        a.last.last().filter(|_| a.busy.is_none()).map(|l| l.1.clone())
    }
    fn which(&self) -> Option<u64> {
        let a = lock(&self.0);
        a.last.last().filter(|_| a.busy.is_none()).map(|l| l.0)
    }
    fn undo(&self, which: Option<u64>, _: isize, told: Told) -> Option<Box<dyn Task>> {
        {
            let mut a = lock(&self.0);
            if a.busy.is_some() {
                return None;
            }
            let was = a.last.pop_if(|l| which.is_none_or(|n| n == l.0))?;
            a.undone.push(was.1.clone());
            a.busy = Some((a.all.len(), was));
        }
        Some(self.new(None, told))
    }
}
impl Task for One {
    fn state(&self) -> State {
        lock(&self.0 .0).all[self.1].state.clone()
    }
    fn stop(&self) {
        lock(&self.0 .0).all[self.1].stopped = true;
    }
    fn which(&self) -> Option<u64> {
        lock(&self.0 .0).all[self.1].which
    }
    fn tally(&self) -> Option<Tally> {
        lock(&self.0 .0).all[self.1].tally
    }
    fn at_end(&self, flag: Arc<AtomicBool>) {
        let mut a = lock(&self.0 .0);
        let b = &mut a.all[self.1];
        if matches!(b.state, State::Going(_)) {
            b.ends.push(flag);
        } else {
            flag.store(true, SeqCst);
        }
    }
}
