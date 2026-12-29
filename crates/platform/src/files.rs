//! Finding files through the index Windows already keeps. Nothing is indexed here.
//!
//! It is asked in its own language, through its OLE DB provider. The classes for apps (`StorageFolder` with a query) ask the same index,
//! but look for the letters anywhere in a name, in one folder, and make an object of every file: that took from half a second to five.
//! Words that begin so are answered from a sorted list, within 5 to 100 ms, and letters in the middle of a word are looked for afterwards.
//!
//! Whoever has the program Everything can let it answer instead.
mod everything;

use smooth_core::looking::{self, Index as State};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Search::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};

/// Somebody watches a folder for as long as this is kept.
pub struct Watch(Arc<OwnedHandle>);
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.0.as_raw_handle()));
        }
    }
}
/// Reports whenever something in a folder is written, renamed or deleted; sleeps in between.
pub fn watch(dir: &std::path::Path, mut post: impl FnMut() + Send + 'static) -> Option<Watch> {
    let end = Arc::new(unsafe { OwnedHandle::from_raw_handle(CreateEventW(None, true, false, None).ok()?.0) });
    let (dir, kept) = (HSTRING::from(dir.as_os_str()), Watch(end.clone()));
    crate::util::thread("files-watch", move || unsafe {
        let Ok(h) = FindFirstChangeNotificationW(&dir, false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) else { return };
        while WaitForMultipleObjects(&[HANDLE(end.as_raw_handle()), h], false, INFINITE).0 == WAIT_OBJECT_0.0 + 1 {
            // Asked for again first, so that nothing is missed in between.
            let more = FindNextChangeNotification(h).is_ok();
            post();
            if !more {
                break;
            }
        }
        let _ = FindCloseChangeNotification(h);
    });
    Some(kept)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

/// What programs keep for themselves, and shortcuts to apps, which are found as apps.
const OF_NO_USE: [&str; 5] = [r"\appdata\", r"\start menu\", r"\node_modules\", r"\.git\", r"\__pycache__\"];
fn of_use(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    !path.is_empty() && !OF_NO_USE.iter().any(|p| path.contains(p))
}
/// What was typed, without the signs that mean something in a question.
fn words(query: &str) -> impl Iterator<Item = String> + '_ {
    query.split_whitespace().map(|w| w.replace(['"', '*', '(', ')', ':', '\0'], "")).filter(|w| !w.is_empty())
}
/// So many are looked at for the few that are shown. The next letter chooses among them while its own answer is on the way.
/// Each takes the provider about half a millisecond.
pub const NEAR: usize = 64;
/// Plain text for a question to a database; the one name for it that is in no header of the bindings.
const PLAIN: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// A question that takes long and can be taken back.
#[derive(Default)]
pub struct Stop(Mutex<(bool, Option<Running>)>);
struct Running(ICommand);
// SAFETY: made and used on threads of the multithreaded apartment only, where any of them may call it. To cancel from another thread is
// what `ICommand::Cancel` is for.
unsafe impl Send for Running {}
impl Stop {
    pub fn stop(&self) {
        let mut s = self.0.lock().unwrap();
        s.0 = true;
        if let Some(c) = &s.1 {
            // SAFETY: the command lives for as long as it is in here.
            let _ = unsafe { c.0.Cancel() };
        }
    }
    pub fn stopped(&self) -> bool {
        self.0.lock().unwrap().0
    }
    fn running(&self, c: Option<ICommand>) -> bool {
        let mut s = self.0.lock().unwrap();
        s.1 = c.map(Running);
        !s.0
    }
}

/// A connection to the index. It takes some 50 ms to make, so whoever asks for every letter keeps one, on a thread made by
/// [`crate::util::thread`].
pub struct Index {
    commands: IDBCreateCommand,
    /// It ends with this.
    _source: IDBInitialize,
    home: String,
}

impl Index {
    pub fn open() -> Result<Index> {
        // SAFETY: plain calls; `source` has the type that was asked for.
        unsafe {
            let make: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
            let mut source = None;
            make.GetDataSource(None, CLSCTX_INPROC_SERVER.0, w!("Provider=Search.CollatorDSO;Extended Properties='Application=Windows'"), &IDBInitialize::IID, &mut source)?;
            let source: IDBInitialize = source.ok_or_else(Error::empty)?.cast()?;
            source.Initialize()?;
            let commands = source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?.cast()?;
            Ok(Index { commands, _source: source, home: std::env::var("USERPROFILE").unwrap_or_default() })
        }
    }
    /// Files and folders with words that begin with every word of `query`: up to `NEAR`, the person's own before others, else the
    /// newest first.
    pub fn begin(&self, query: &str) -> Result<Vec<Hit>> {
        let Some(what) = begins(query) else { return Ok(vec![]) };
        let useful = |mut v: Vec<Hit>| {
            v.retain(|h| looking::signs(query, &h.name));
            self.useful(v)
        };
        let all = self.ask(&newest(&what, ""), None)?;
        let more = all.len() == NEAR;
        let mut hits = useful(all);
        if more && hits.len() < looking::FILES && !self.home.is_empty() {
            // What is of no use has taken the places. Asking in one folder takes longer, so only now.
            hits = joined(useful(self.ask(&newest(&what, &self.home), None)?), hits);
        }
        Ok(hits)
    }
    /// The same for letters anywhere in a name, which goes through all names there are.
    pub fn within(&self, query: &str, stop: &Stop) -> Result<Vec<Hit>> {
        // Two letters are in the middle of nearly everything, and take many seconds.
        let Some(what) = holds(query).filter(|_| query.chars().count() > 2) else { return Ok(vec![]) };
        Ok(self.useful(self.ask(&newest(&what, ""), Some(stop))?))
    }
    fn useful(&self, mut v: Vec<Hit>) -> Vec<Hit> {
        v.retain(|h| of_use(&h.path));
        let own = |h: &Hit| !self.home.is_empty() && h.path.get(..self.home.len()).is_some_and(|p| p.eq_ignore_ascii_case(&self.home));
        v.sort_by_key(|h| !own(h));
        v
    }

    fn ask(&self, sql: &str, stop: Option<&Stop>) -> Result<Vec<Hit>> {
        // SAFETY: the interfaces are those asked for by their id. The buffer has the layout that the bindings describe, and lives longer
        // than the accessor and the rows; no text in it is read past the length that was written, which is never above its place.
        unsafe {
            let command: ICommandText = self.commands.CreateCommand(None, &ICommandText::IID)?.cast()?;
            command.SetCommandText(&PLAIN, &HSTRING::from(sql))?;
            if stop.is_some_and(|s| !s.running(command.cast().ok())) {
                return Ok(vec![]);
            }
            let mut out = vec![];
            let done = (|| {
                let mut rows = None;
                command.Execute(None, &IRowset::IID, None, None, Some(&mut rows))?;
                // Nothing at all comes without rows.
                let Some(rows) = rows else { return Ok(()) };
                read(&rows.cast()?, stop, &mut out)
            })();
            if let Some(s) = stop {
                s.running(None);
                if s.stopped() {
                    return Ok(vec![]);
                }
            }
            done.map(|()| out)
        }
    }
}

/// Both, each once, the first before the second.
fn joined(mut first: Vec<Hit>, second: Vec<Hit>) -> Vec<Hit> {
    let more: Vec<_> = second.into_iter().filter(|h| !first.iter().any(|f| f.path == h.path)).collect();
    first.extend(more);
    first
}

const TEXT: usize = 1100;
const KIND: usize = 40;
/// One row as the provider writes it: a path as an address, and what it is.
#[repr(C)]
struct Line {
    status: [u32; 2],
    length: [usize; 2],
    url: [u16; TEXT],
    kind: [u16; KIND],
}
/// SAFETY: for a rowset whose first two columns are texts.
unsafe fn read(rows: &IRowset, stop: Option<&Stop>, out: &mut Vec<Hit>) -> Result<()> {
    let bind = |n: usize, value: usize, max: usize| DBBINDING {
        iOrdinal: n + 1,
        obValue: value,
        obLength: std::mem::offset_of!(Line, length) + n * size_of::<usize>(),
        obStatus: std::mem::offset_of!(Line, status) + n * size_of::<u32>(),
        dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
        dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
        cbMaxLen: max * 2,
        wType: DBTYPE_WSTR.0 as u16,
        ..Default::default()
    };
    let columns = [bind(0, std::mem::offset_of!(Line, url), TEXT), bind(1, std::mem::offset_of!(Line, kind), KIND)];
    unsafe {
        let access: IAccessor = rows.cast()?;
        let mut how = HACCESSOR::default();
        access.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, columns.len(), columns.as_ptr(), size_of::<Line>(), &mut how, None)?;
        let mut line = Box::new(Line { status: [0; 2], length: [0; 2], url: [0; TEXT], kind: [0; KIND] });
        let mut some = [0usize; 32];
        let done = loop {
            if stop.is_some_and(|s| s.stopped()) {
                break Ok(());
            }
            let mut n = 0;
            // The provider writes handles into our own array instead of making one.
            let mut place = some.as_mut_ptr();
            let vt = Interface::vtable(rows);
            let r = (vt.GetNextRows)(rows.as_raw(), 0, 0, some.len() as isize, &mut n, &mut place);
            for row in &some[..n.min(some.len())] {
                if rows.GetData(*row, how, (&raw mut *line).cast()).is_ok() && line.status[0] == DBSTATUS_S_OK.0 as u32 {
                    let text = |t: &[u16], bytes: usize| String::from_utf16_lossy(&t[..(bytes / 2).min(t.len() - 1)]);
                    let kind = if line.status[1] == DBSTATUS_S_OK.0 as u32 { text(&line.kind, line.length[1]) } else { String::new() };
                    out.extend(hit(&text(&line.url, line.length[0]), &kind));
                }
            }
            let _ = rows.ReleaseRows(n, some.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
            if r.is_err() || n < some.len() {
                break r.ok();
            }
        };
        let _ = access.ReleaseAccessor(how, None);
        done
    }
}
/// `file:C:/Users/…` as a path. The index has other things as well, such as mail.
fn hit(url: &str, kind: &str) -> Option<Hit> {
    let path = url.strip_prefix("file:")?;
    // `file:///C:/…` and `file://server/…` mean the same as they do elsewhere.
    let path = path.strip_prefix("///").unwrap_or(path).replace('/', "\\");
    let name = path.trim_end_matches('\\').rsplit('\\').next().filter(|n| !n.is_empty() && !n.ends_with(':'))?.to_string();
    Some(Hit { name, path, folder: kind.eq_ignore_ascii_case("Directory") })
}

fn newest(what: &str, dir: &str) -> String {
    let dir = if dir.is_empty() { String::new() } else { format!("SCOPE='file:{}' AND ", dir.replace('\\', "/").replace('\'', "''")) };
    format!("SELECT TOP {NEAR} System.ItemUrl, System.ItemType FROM SystemIndex WHERE {dir}{what} ORDER BY System.DateModified DESC")
}
/// Every word begins one in the name.
fn begins(query: &str) -> Option<String> {
    // Signs mean something in this language, and none of them is in the list of words.
    let words: Vec<&str> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Of `c#` or `a/b` only single letters are left, and the newest names that begin so say nothing.
    let all_signs = query.trim().contains(|c: char| !c.is_alphanumeric() && !c.is_whitespace()) && words.iter().all(|w| w.chars().count() < 2);
    let words: Vec<String> = words.iter().map(|w| format!("\"{w}*\"")).collect();
    (!words.is_empty() && !all_signs).then(|| format!("CONTAINS(System.FileName, '{}')", words.join(" AND ")))
}
/// Every word is somewhere in the name.
fn holds(query: &str) -> Option<String> {
    let plain = |w: &str| w.chars().map(|c| if "%_[".contains(c) { format!("[{c}]") } else { c.to_string() }).collect::<String>().replace('\'', "''");
    let words: Vec<String> = query.split_whitespace().map(|w| format!("System.FileName LIKE '%{}%'", plain(w))).collect();
    (!words.is_empty()).then(|| words.join(" AND "))
}

/// Whether the index can be relied on, for when nothing was found.
pub fn state() -> State {
    // SAFETY: plain calls with places for the answer.
    let status = || unsafe {
        let manager: ISearchManager = CoCreateInstance(&CSearchManager, None, CLSCTX_ALL)?;
        let (mut status, mut why) = (CatalogStatus::default(), CatalogPausedReason::default());
        manager.GetCatalog(w!("SystemIndex"))?.GetCatalogStatus(&mut status, &mut why)?;
        Result::Ok(status)
    };
    match status() {
        Err(_) => State::Off,
        // Small changes are taken in all the time, and it pauses whenever somebody works. That says nothing.
        Ok(CATALOG_STATUS_FULL_CRAWL | CATALOG_STATUS_RECOVERING) => State::Building,
        Ok(_) => State::Good,
    }
}

/// Answers for every letter, on threads of its own that sleep in between and end with it.
pub struct Finder(std::sync::mpsc::Sender<(String, bool)>);
/// What it has to say about `query`.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub query: String,
    pub hits: Vec<Hit>,
    /// These hold the letters somewhere in the middle, and come after those from before.
    pub within: bool,
    /// Nothing else follows.
    pub last: bool,
    pub index: State,
}
/// Whoever types on within this time does not wait for letters in the middle of a word.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(150);

impl Finder {
    pub fn new(tell: impl Fn(Answer) + Send + Sync + 'static) -> Finder {
        let (tx, rx) = std::sync::mpsc::channel::<(String, bool)>();
        let tell = Arc::new(tell);
        crate::util::thread("files", move || {
            let (slow, asked) = std::sync::mpsc::channel::<(String, usize, Arc<Stop>)>();
            let told = tell.clone();
            // On another thread, so that the next letter never waits for the end of the last question.
            crate::util::thread("names", move || {
                let mut index = None;
                while let Ok((query, before, stop)) = asked.recv() {
                    if index.is_none() {
                        index = Index::open().ok();
                    }
                    let found = index.as_ref().map(|i| i.within(&query, &stop));
                    if stop.stopped() {
                        continue;
                    }
                    if !matches!(found, Some(Ok(_))) {
                        index = None;
                    }
                    let hits = found.and_then(|f| f.ok()).unwrap_or_default();
                    let state = if hits.len() + before == 0 { state() } else { State::Good };
                    told(Answer { query, hits, within: true, last: true, index: state });
                }
            });
            // Before the first letter, which then does not wait for it.
            let mut index = Index::open().ok();
            let mut next = rx.recv().ok();
            let mut stop: Option<Arc<Stop>> = None;
            while let Some((mut query, mut everything)) = next.take() {
                // Of several only the last still matters.
                while let Ok(newer) = rx.try_recv() {
                    (query, everything) = newer;
                }
                if let Some(s) = stop.take() {
                    s.stop();
                }
                let all = if everything && !query.is_empty() { everything::search(&query, NEAR) } else { None };
                if let Some(hits) = all {
                    tell(Answer { query, hits, within: false, last: true, index: State::Good });
                } else if !query.is_empty() {
                    let mut found = index.as_ref().map(|i| i.begin(&query));
                    if !matches!(found, Some(Ok(_))) {
                        // The service may have been started anew since.
                        index = Index::open().ok();
                        found = index.as_ref().map(|i| i.begin(&query));
                    }
                    let there = found.is_some();
                    let hits = found.and_then(|f| f.ok()).unwrap_or_default();
                    let (n, last) = (hits.len(), !there || hits.len() >= looking::FILES);
                    tell(Answer { query: query.clone(), hits, within: false, last, index: if there { State::Good } else { State::Off } });
                    if !last {
                        match rx.recv_timeout(PAUSE) {
                            Ok(newer) => {
                                next = Some(newer);
                                continue;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(_) => {}
                        }
                        let s = Arc::new(Stop::default());
                        stop = Some(s.clone());
                        let _ = slow.send((query, n, s));
                    }
                }
                next = rx.recv().ok();
            }
            if let Some(s) = stop {
                s.stop();
            }
        });
        Finder(tx)
    }
    /// Forget what was asked before. An empty text asks nothing. `everything`: that program first, as long as it is running.
    pub fn ask(&self, query: &str, everything: bool) {
        let _ = self.0.send((query.into(), everything));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_typed_is_text_and_no_question() {
        assert_eq!(begins("Q3 report").unwrap(), r#"CONTAINS(System.FileName, '"Q3*" AND "report*"')"#);
        assert_eq!(begins(r#"it's "a*b") OR ("#).unwrap(), r#"CONTAINS(System.FileName, '"it*" AND "s*" AND "a*" AND "b*" AND "OR*"')"#);
        assert_eq!(begins(" *'\" "), None);
        assert!(["c#", "c++", "a/b", "5%"].iter().all(|q| begins(q).is_none()), "nearly every name begins with a single letter");
        assert!(begins("c# notes").is_some() && begins("plan b").is_some());
        assert_eq!(holds("50%_[a]'").unwrap(), "System.FileName LIKE '%50[%][_][[]a]''%'");
        assert_eq!(holds("  "), None);
        assert!(newest("X", r"C:\Users\o'neil").contains("SCOPE='file:C:/Users/o''neil' AND X"));
    }
    #[test]
    fn addresses_of_the_index_are_paths() {
        let path = |u: &str| hit(u, "").map(|h| (h.name, h.path));
        assert_eq!(path("file:C:/Harbour/boat 100%.txt"), Some(("boat 100%.txt".into(), r"C:\Harbour\boat 100%.txt".into())));
        assert_eq!(path("file://server/share/x"), Some(("x".into(), r"\\server\share\x".into())));
        assert_eq!(path("file:///C:/x"), Some(("x".into(), r"C:\x".into())));
        assert!(hit("file:C:/Harbour", "Directory").unwrap().folder && !hit("file:C:/x", ".txt").unwrap().folder);
        assert!(path("mapi://someone/x").is_none() && path("file:C:/").is_none());
    }
    #[test]
    fn a_second_answer_takes_nothing_away() {
        let one = |p: &str| Hit { name: p.into(), path: p.into(), folder: false };
        let v = joined(vec![one("a"), one("b")], vec![one("d"), one("a")]);
        assert_eq!(v.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["a", "b", "d"]);
    }
    #[test]
    fn a_question_taken_back_before_it_began_never_begins() {
        let s = Stop::default();
        s.stop();
        assert!(s.stopped() && !s.running(None));
    }
    #[test]
    fn watches_a_folder_until_nobody_wants_to_know() {
        use std::sync::mpsc::{channel, RecvTimeoutError};
        let dir = std::env::temp_dir().join(format!("mantel-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = channel();
        let watch = watch(&dir, move || tx.send(()).unwrap_or_default());
        // It takes a moment until somebody looks.
        let heard = (0..100).any(|i| {
            std::fs::write(dir.join("a.json"), i.to_string()).unwrap();
            rx.recv_timeout(std::time::Duration::from_millis(100)).is_ok()
        });
        assert!(heard);
        drop(watch);
        // The thread has gone, and what it had to tell with it.
        let end = std::iter::repeat_with(|| rx.recv_timeout(std::time::Duration::from_secs(20))).find_map(|r| r.err());
        assert_eq!(end, Some(RecvTimeoutError::Disconnected));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn leaves_out_what_programs_keep_for_themselves() {
        for p in [r"D:\app\node_modules\.bin\tsc.cmd", r"C:\Users\me\AppData\Local\Temp\x.txt", r"C:\repo\.git\HEAD", r"C:\py\__pycache__\a.pyc", ""] {
            assert!(!of_use(p), "{p}");
        }
        assert!([r"C:\Users\me\Desktop\.gitignore", r"C:\Users\me\Documents\node_modules.txt"].iter().all(|p| of_use(p)));
    }
}
