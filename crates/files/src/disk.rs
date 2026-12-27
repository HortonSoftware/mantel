//! Folders of the real disk: read, put into order and watched, all away from the caller.
//!
//! Nothing here opens a file. What a folder lists is all that is known, so what is kept in a cloud stays there.
//!
//! A folder that is large or slow shows what there is so far, after a moment and then in growing steps. Changes are gathered, and then
//! either looked up one by one or the folder is read again. If the folder goes away, it keeps its items and says so; it does not wait for
//! another one of that name, [`Folder::again`] does that.
mod hands;
mod watch;

use crate::lock;
use crate::order::{self, Key};
use crate::seen::{Disk, Folder, How, Item, Order, Seen, Told, Why};
pub(crate) use hands::prepare_thread;
use hands::{Hands, Lane};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use watch::{Change, Watch};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;

/// So long a folder may take before a part of it is shown.
const FIRST: Duration = Duration::from_millis(50);
/// How long changes are gathered, and how long if there is no end to them.
const GATHER: Duration = Duration::from_millis(200);
const GATHER_LONG: Duration = Duration::from_secs(1);
/// So many times in a row is no end.
const LONG_AFTER: u32 = 5;
/// More changed names than this are not looked up one by one. A server is asked over a wire each time.
const SINGLE: usize = 64;
const SINGLE_FAR: usize = 16;

/// The disks and servers of this PC.
#[derive(Default)]
pub struct Real {
    hands: Arc<Hands>,
}
impl Real {
    pub fn new() -> Real {
        Real::default()
    }
}
impl Disk for Real {
    fn open(&self, path: PathBuf, order: Order, told: Told) -> Box<dyn Folder> {
        Box::new(Shown(Open::begin(&path, order, told, self.hands.clone(), FIRST)))
    }
}

/// It is on another computer, which can be told without asking that.
pub(crate) fn is_far(path: &std::path::Path) -> bool {
    Lane::of(path).far
}

/// What the window holds. The rest may live a little longer, on a thread that still waits for a server.
struct Shown(Arc<Open>);
impl Folder for Shown {
    fn seen(&self) -> Arc<Seen> {
        lock(&self.0.seen).clone()
    }
    fn order(&self, order: Order) {
        if std::mem::replace(&mut *lock(&self.0.wanted), order) == order || self.0.sorting.swap(true, Ordering::AcqRel) {
            return;
        }
        let open = self.0.clone();
        // Not behind a disk that may be asleep: all that is needed for this is here.
        self.0.hands.run(
            &Lane::own(),
            Box::new(move || {
                open.sorting.store(false, Ordering::Release);
                if !open.is_gone() {
                    open.show(&mut lock(&open.rows), None);
                }
            }),
        );
    }
    fn again(&self) {
        let open = &self.0;
        open.leaving.store(false, Ordering::Release);
        open.fails.store(0, Ordering::Release);
        {
            let mut todo = lock(&open.todo);
            todo.read = true;
            todo.anew = true;
        }
        open.kick();
    }
}
impl Drop for Shown {
    fn drop(&mut self) {
        self.0.gone.store(true, Ordering::Release);
        if let Some(watch) = lock(&self.0.watch).take() {
            watch::end(watch);
        }
    }
}

#[derive(Default)]
struct Todo {
    read: bool,
    /// The person asked, so what may have gone wrong unnoticed is made again as well.
    anew: bool,
    changes: Vec<Change>,
    /// Something has changed, and it is not known what.
    lost: bool,
    /// The changes have been gathered for long enough.
    due: bool,
    /// The watcher will wake us.
    timed: bool,
    /// Somebody is at it.
    running: bool,
    last: Option<Instant>,
    run: u32,
}

/// All there is in the folder, in order, hidden ones too: showing them or ordering otherwise does not ask the disk.
#[derive(Default)]
struct Rows {
    items: Arc<Vec<Item>>,
    keys: Vec<Key>,
    /// The order they are in. `None`: in none.
    order: Option<Order>,
}
impl Rows {
    fn add(&mut self, new: Vec<Item>) {
        self.keys.extend(order::keys(&new));
        Arc::make_mut(&mut self.items).extend(new);
        self.order = None;
    }
    fn sort(&mut self, order: Order) {
        let places = order::places(&self.items, &self.keys, order);
        if !places.iter().enumerate().all(|(n, &at)| n == at as usize) {
            self.items = Arc::new(places.iter().map(|&at| self.items[at as usize].clone()).collect());
            let mut keys: Vec<Option<Key>> = std::mem::take(&mut self.keys).into_iter().map(Some).collect();
            self.keys = places.iter().filter_map(|&at| keys[at as usize].take()).collect();
        }
        self.order = Some(order);
    }
    /// Takes out these names and puts in these items, where they belong. The rest stays in its order.
    fn patch(&mut self, out: &HashSet<OsString>, new: Vec<Item>) {
        let order = self.order.unwrap_or_default();
        let mut keys = order::keys(&new).into_iter();
        let mut new: Vec<(Item, Key)> = new.into_iter().filter_map(|i| Some((i, keys.next()?))).collect();
        new.sort_by(|a, b| order::compare((&a.0, &a.1), (&b.0, &b.1), order));
        let mut new = new.into_iter().peekable();
        let many = self.items.len() + new.len();
        let (mut items, mut all) = (Vec::with_capacity(many), Vec::with_capacity(many));
        for (item, key) in self.items.iter().zip(std::mem::take(&mut self.keys)) {
            if out.contains(&item.name) {
                continue;
            }
            while let Some((i, k)) = new.next_if(|n| order::compare((&n.0, &n.1), (item, &key), order).is_lt()) {
                items.push(i);
                all.push(k);
            }
            items.push(item.clone());
            all.push(key);
        }
        for (i, k) in new {
            items.push(i);
            all.push(k);
        }
        (self.items, self.keys) = (Arc::new(items), all);
    }
}

/// An open folder. Of its locks, `rows` is held while sorting, so the window must never wait for it.
pub(crate) struct Open {
    exact: PathBuf,
    lane: Lane,
    /// It may be on a drive that is pulled out.
    may_go: bool,
    hands: Arc<Hands>,
    told: Told,
    /// [`FIRST`], but for tests.
    first: Duration,
    /// Nobody looks any more.
    gone: AtomicBool,
    /// The drive wants to go: it is not touched until it has gone or stays.
    pub(crate) leaving: AtomicBool,
    sorting: AtomicBool,
    /// How often in a row watching ended with an error.
    fails: AtomicU32,
    wanted: Mutex<Order>,
    rows: Mutex<Rows>,
    seen: Mutex<Arc<Seen>>,
    todo: Mutex<Todo>,
    watch: Mutex<Option<Arc<Watch>>>,
}

/// Why it did not work.
struct Failed(WIN32_ERROR);
/// The folder is not looked at any more, or was away in the middle of it.
enum Stop {
    Gone,
    Failed(Failed),
}

impl Open {
    fn begin(path: &std::path::Path, order: Order, told: Told, hands: Arc<Hands>, first: Duration) -> Arc<Open> {
        let lane = Lane::of(path);
        let open = Arc::new(Open {
            exact: hands::exact(path),
            may_go: !lane.far && !std::env::var("SystemDrive").is_ok_and(|d| d.eq_ignore_ascii_case(&lane.name)),
            lane,
            hands,
            told,
            first,
            gone: AtomicBool::new(false),
            leaving: AtomicBool::new(false),
            sorting: AtomicBool::new(false),
            fails: AtomicU32::new(0),
            wanted: Mutex::new(order),
            rows: Mutex::default(),
            seen: Mutex::new(Arc::new(Seen { items: Arc::default(), how: How::Reading, version: 0, left: 0 })),
            todo: Mutex::new(Todo { read: true, ..Default::default() }),
            watch: Mutex::new(None),
        });
        open.kick();
        open
    }
    fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    // What the watcher says.

    pub(crate) fn changed(self: &Arc<Self>, changes: Vec<Change>, lost: bool) {
        self.fails.store(0, Ordering::Release);
        self.gather(changes, lost);
    }
    /// The folder may be another one by now, or none.
    pub(crate) fn look_later(self: &Arc<Self>) {
        self.gather(vec![], true);
    }
    /// It cannot be watched any more. Perhaps it is gone, or a server was away for a moment.
    pub(crate) fn lost_sight(self: &Arc<Self>) {
        self.fails.fetch_add(1, Ordering::AcqRel);
        self.gather(vec![], true);
    }
    fn gather(self: &Arc<Self>, changes: Vec<Change>, lost: bool) {
        let mut todo = lock(&self.todo);
        todo.changes.extend(changes);
        todo.lost |= lost;
        if !std::mem::replace(&mut todo.timed, true) {
            let now = Instant::now();
            let goes_on = todo.last.is_some_and(|last| now.saturating_duration_since(last) < GATHER_LONG);
            todo.run = if goes_on { todo.run + 1 } else { 0 };
            let wait = if todo.run < LONG_AFTER { GATHER } else { GATHER_LONG };
            drop(todo);
            watch::at(now + wait, Arc::downgrade(self));
        }
    }
    pub(crate) fn due(self: &Arc<Self>) {
        {
            let mut todo = lock(&self.todo);
            (todo.timed, todo.due, todo.last) = (false, true, Some(Instant::now()));
        }
        self.kick();
    }

    // What asks the disk, on a thread of its lane. Never two at once for one folder.

    fn kick(self: &Arc<Self>) {
        {
            let mut todo = lock(&self.todo);
            if todo.running {
                return;
            }
            todo.running = true;
        }
        let open = self.clone();
        self.hands.run(&self.lane, Box::new(move || open.work()));
    }
    fn work(self: &Arc<Self>) {
        loop {
            let (read, anew, changes) = {
                let mut todo = lock(&self.todo);
                if self.is_gone() || !(todo.read || todo.due) {
                    todo.running = false;
                    return;
                }
                let read = std::mem::take(&mut todo.read) | std::mem::take(&mut todo.lost);
                todo.due = false;
                (read, std::mem::take(&mut todo.anew), std::mem::take(&mut todo.changes))
            };
            if self.leaving.load(Ordering::Acquire) {
                continue;
            }
            if anew && self.lane.far {
                // One on a server can have ended without a word.
                if let Some(watch) = lock(&self.watch).take() {
                    watch::end(watch);
                }
            }
            self.watch();
            if read || !self.apply(changes) {
                self.read();
            }
        }
    }
    /// Before the folder is looked at, so that nothing falls in between.
    fn watch(self: &Arc<Self>) {
        let now = lock(&self.watch).clone();
        if now.as_ref().is_some_and(Watch::arm) || self.fails.load(Ordering::Acquire) > 3 {
            return;
        }
        let new = watch::begin(&self.exact, Arc::downgrade(self), self.lane.far, self.may_go);
        let old = {
            let mut watch = lock(&self.watch);
            // Whoever let go of the folder meanwhile found nothing here to end.
            if self.is_gone() {
                new
            } else {
                std::mem::replace(&mut *watch, new)
            }
        };
        if let Some(old) = old {
            watch::end(old);
        }
    }
    fn read(self: &Arc<Self>) {
        // What is there already stays until all of the new is.
        let first = {
            let rows = lock(&self.rows);
            let failed = matches!(lock(&self.seen).how, How::Failed(_));
            if failed {
                self.publish(rows.items.clone(), true, Some(How::Reading), None);
            }
            rows.items.is_empty()
        };
        let mut new = vec![];
        let mut begun: Option<Instant> = None;
        let mut next = self.first;
        let read = list(&self.exact, |item| {
            if self.is_gone() {
                return false;
            }
            new.push(item);
            let since = begun.get_or_insert_with(Instant::now).elapsed();
            if first && since >= next {
                let shown = Instant::now();
                {
                    let mut rows = lock(&self.rows);
                    rows.add(std::mem::take(&mut new));
                    self.show(&mut rows, Some(How::Reading));
                }
                // Twice as long each time, so that showing parts never is the greater part of the work.
                next = since + since.min(Duration::from_secs(2)).max(shown.elapsed() * 8);
            }
            true
        });
        let mut rows = lock(&self.rows);
        match read {
            Ok(()) => {
                if !first {
                    *rows = Rows::default();
                }
                rows.add(new);
                self.show(&mut rows, Some(How::Ready));
            }
            Err(Stop::Gone) => {}
            Err(Stop::Failed(why)) => {
                if first {
                    rows.add(new);
                }
                self.show(&mut rows, Some(How::Failed(why.why())));
                drop(rows);
                if let Some(watch) = lock(&self.watch).take() {
                    watch::end(watch);
                }
            }
        }
    }
    /// Looks up what has changed. False: only reading all of it again will do.
    fn apply(&self, changes: Vec<Change>) -> bool {
        let mut names: HashMap<OsString, (bool, bool)> = HashMap::new();
        for c in changes {
            let n = names.entry(c.name).or_default();
            n.0 |= c.came;
            n.1 |= c.went && !n.0;
        }
        if names.is_empty() {
            return true;
        }
        if names.len() > if self.lane.far { SINGLE_FAR } else { SINGLE } {
            return false;
        }
        let mut new: HashMap<OsString, Item> = HashMap::new();
        let mut missing = vec![];
        for (name, (_, went)) in &names {
            match look_up(&self.exact, name) {
                // By the name it has: this one may be the short one, or the one before a change of case.
                Ok(Some(item)) => drop(new.insert(item.name.clone(), item)),
                Ok(None) if *went => missing.push(name.clone()),
                Ok(None) => {}
                Err(_) => return false,
            }
        }
        let mut rows = lock(&self.rows);
        if !missing.is_empty() {
            let mut here: HashSet<&OsStr> = rows.items.iter().map(|i| i.name.as_os_str()).collect();
            // It went, and we do not know it: then we have it under another name.
            if !missing.iter().all(|n| here.remove(n.as_os_str())) {
                return false;
            }
        }
        let out: HashSet<OsString> = names.into_keys().chain(new.keys().cloned()).collect();
        rows.patch(&out, new.into_values().collect());
        self.show(&mut rows, None);
        true
    }

    // What the window sees.

    fn show(&self, rows: &mut Rows, how: Option<How>) {
        let wanted = *lock(&self.wanted);
        if rows.order.is_none_or(|o| (o.by, o.down) != (wanted.by, wanted.down)) {
            rows.sort(wanted);
        }
        let left = if wanted.hidden { 0 } else { rows.items.iter().filter(|i| i.hidden).count() };
        let items = if left == 0 { rows.items.clone() } else { Arc::new(rows.items.iter().filter(|i| !i.hidden).cloned().collect()) };
        // Compared before the window is made to wait. Whoever changes `seen` holds the lock of the rows, so it stays as it is.
        let now = lock(&self.seen).items.clone();
        let same = Arc::ptr_eq(&items, &now) || *items == *now;
        self.publish(if same { now } else { items }, same, how, Some(left));
    }
    /// Without `left` that is as it was.
    fn publish(&self, items: Arc<Vec<Item>>, same: bool, how: Option<How>, left: Option<usize>) {
        {
            let mut seen = lock(&self.seen);
            let how = how.unwrap_or_else(|| seen.how.clone());
            let left = left.unwrap_or(seen.left);
            if same && how == seen.how && left == seen.left {
                return;
            }
            let version = seen.version + u64::from(!same);
            let items = if same { seen.items.clone() } else { items };
            *seen = Arc::new(Seen { items, how, version, left });
        }
        if !self.is_gone() {
            (self.told)();
        }
    }
}

impl Failed {
    fn why(&self) -> Why {
        match self.0 {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_DIRECTORY | ERROR_INVALID_DRIVE | ERROR_BAD_NET_NAME | ERROR_DELETE_PENDING => Why::Gone,
            ERROR_ACCESS_DENIED | ERROR_NETWORK_ACCESS_DENIED | ERROR_LOGON_FAILURE | ERROR_ACCOUNT_RESTRICTION | ERROR_PRIVILEGE_NOT_HELD | ERROR_INVALID_PASSWORD => Why::Denied,
            ERROR_NOT_READY
            | ERROR_NO_MEDIA_IN_DRIVE
            | ERROR_NO_SUCH_DEVICE
            | ERROR_DEVICE_NOT_CONNECTED
            | ERROR_DEV_NOT_EXIST
            | ERROR_REM_NOT_LIST
            | ERROR_BAD_NETPATH
            | ERROR_NETNAME_DELETED
            | ERROR_UNEXP_NET_ERR
            | ERROR_SEM_TIMEOUT
            | ERROR_NO_NET_OR_BAD_PATH
            | ERROR_NO_NETWORK
            | ERROR_CONNECTION_UNAVAIL
            | ERROR_NETWORK_UNREACHABLE
            | ERROR_HOST_UNREACHABLE
            | ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING
            | ERROR_CLOUD_FILE_NETWORK_UNAVAILABLE => Why::Away,
            e => Why::Other(windows::core::Error::from(e.to_hresult()).message()),
        }
    }
    /// Of the call that just failed on this thread.
    fn last(e: windows::core::Error) -> Failed {
        windows::core::link!("ntdll.dll" "system" fn RtlGetLastNtStatus() -> i32);
        const DELETE_PENDING: i32 = 0xC000_0056_u32 as i32;
        let e = WIN32_ERROR(e.code().0 as u32 & 0xFFFF);
        // SAFETY: it only reads what this thread was told last. A folder that is deleted while somebody still has it open is otherwise
        // told from one that is not ours in no way.
        if e == ERROR_ACCESS_DENIED && unsafe { RtlGetLastNtStatus() } == DELETE_PENDING {
            return Failed(ERROR_DELETE_PENDING);
        }
        Failed(e)
    }
}

fn item(found: &WIN32_FIND_DATAW) -> Item {
    /// Set in the tag of everything that stands for something else: links, junctions, and the links of Linux.
    const STANDS_FOR: u32 = 0x2000_0000;
    let is = |flag: FILE_FLAGS_AND_ATTRIBUTES| found.dwFileAttributes & flag.0 != 0;
    let long = found.cFileName.iter().position(|&c| c == 0).unwrap_or(found.cFileName.len());
    let two = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let folder = is(FILE_ATTRIBUTE_DIRECTORY);
    Item {
        name: OsString::from_wide(&found.cFileName[..long]),
        folder,
        link: is(FILE_ATTRIBUTE_REPARSE_POINT) && found.dwReserved0 & STANDS_FOR != 0,
        hidden: is(FILE_ATTRIBUTE_HIDDEN) || is(FILE_ATTRIBUTE_SYSTEM),
        away: is(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) || is(FILE_ATTRIBUTE_RECALL_ON_OPEN) || is(FILE_ATTRIBUTE_OFFLINE),
        size: if folder { 0 } else { two(found.nFileSizeHigh, found.nFileSizeLow) },
        changed: two(found.ftLastWriteTime.dwHighDateTime, found.ftLastWriteTime.dwLowDateTime),
    }
}

/// An open search, closed at the end.
struct Search(HANDLE);
impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: from `FindFirstFileExW`, and closed only here.
        let _ = unsafe { FindClose(self.0) };
    }
}
fn search(path: &std::path::Path, flags: FIND_FIRST_EX_FLAGS, found: &mut WIN32_FIND_DATAW) -> Result<Search, Failed> {
    // SAFETY: the path ends with a zero, and `found` is of the kind that belongs to this level.
    unsafe { FindFirstFileExW(&HSTRING::from(path), FindExInfoBasic, (&raw mut *found).cast(), FindExSearchNameMatch, None, flags) }.map(Search).map_err(Failed::last)
}

/// All that is in the folder, one after the other, until `each` has enough.
fn list(folder: &std::path::Path, mut each: impl FnMut(Item) -> bool) -> Result<(), Stop> {
    let mut found = WIN32_FIND_DATAW::default();
    let search = match search(&folder.join("*"), FIND_FIRST_EX_LARGE_FETCH, &mut found) {
        Ok(search) => search,
        // A drive with nothing in it. Every folder has at least itself.
        Err(Failed(ERROR_FILE_NOT_FOUND)) => return Ok(()),
        Err(e) => return Err(Stop::Failed(e)),
    };
    let dot = u16::from(b'.');
    loop {
        let itself = matches!(found.cFileName, [a, 0, ..] if a == dot) || matches!(found.cFileName, [a, b, 0, ..] if a == dot && b == dot);
        if !itself && !each(item(&found)) {
            return Err(Stop::Gone);
        }
        // SAFETY: the search is open, and `found` is ours.
        if let Err(e) = unsafe { FindNextFileW(search.0, &mut found) } {
            let e = Failed::last(e);
            return if e.0 == ERROR_NO_MORE_FILES { Ok(()) } else { Err(Stop::Failed(e)) };
        }
    }
}
/// One of them, by the listing of the folder and without opening it. `None`: it is not there.
fn look_up(folder: &std::path::Path, name: &OsStr) -> Result<Option<Item>, Failed> {
    let mut found = WIN32_FIND_DATAW::default();
    match search(&folder.join(name), FIND_FIRST_EX_FLAGS(0), &mut found) {
        Ok(_) => Ok(Some(item(&found))),
        Err(Failed(ERROR_FILE_NOT_FOUND)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
