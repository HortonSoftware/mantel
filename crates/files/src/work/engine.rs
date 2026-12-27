//! The process of one job. It gets the job on its input, lets Windows do it, and says on its output what happens.
//!
//! What is asked for is looked at first, all of it, before anything is touched. Then the engine of Windows does it, and what it reports is
//! what counts afterwards: under which name a copy really is, what was replaced, and what went into the Recycle Bin under which name.
use super::bin::into_bin;
use super::deed::{any, tidy, Deed, Did};
use super::exact::{above, far, item, look, named, path_of, says, target, thing, wrong_name, Mark};
use super::wire::{read_order, write_note, How, Note, Order, STOP};
use super::{back, Job, Tally};
use crate::path::same_path;
use crate::words::called;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_CANCELLED, E_ABORT, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::LibraryLoader::SetDllDirectoryW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The word that makes the program this one.
pub const WORD: &str = "--work";
/// Only what was named: not the folder that belongs to a saved page of the web as well.
const BASE: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOF_NOCONFIRMMKDIR.0 | FOF_NO_CONNECTED_ELEMENTS.0);
/// `COPYENGINE_E_USER_CANCELLED`
const CANCELLED: HRESULT = HRESULT(0x8027_0000_u32 as i32);
/// `COPYENGINE_S_NOT_HANDLED`: it did not go into the Recycle Bin, and the person has said yes to deleting it for good. After a no it is
/// another one. The engine comes for it a second time then.
const FOR_GOOD: HRESULT = HRESULT(0x0027_0003);

/// What the engine told, and what it has to know.
pub(super) struct Ctx {
    out: RefCell<File>,
    stop: Arc<AtomicBool>,
    /// What we have handed over, by the path that Windows has for it, as it was then.
    meant: RefCell<HashMap<PathBuf, Mark>>,
    /// Begun and not ended: where it goes, whether something was there, and whether it is a folder.
    begun: RefCell<HashMap<PathBuf, (PathBuf, bool, bool)>>,
    deeds: RefCell<Vec<Deed>>,
    /// What is done, by its old path, and where it is now if it is new there.
    pub went: RefCell<HashMap<PathBuf, Option<PathBuf>>>,
    wrong: RefCell<Option<String>>,
    /// What Windows could not do, as it said last. If the person has left it out or tried it again, it says something else afterwards.
    failed: RefCell<HashMap<PathBuf, HRESULT>>,
    /// Where the part that runs now begins, and how much of everything it is.
    pub part: Cell<(f64, f64)>,
    /// Only what goes into the Recycle Bin may be deleted now.
    pub only_bin: Cell<bool>,
    /// What would not have gone there, and was left.
    pub past_bin: RefCell<Vec<PathBuf>>,
    /// Somebody can be asked. Never when something is taken back.
    pub asks: Cell<bool>,
    /// What we have handed over and the person has let go of for good, when Windows asked.
    pub let_go: RefCell<HashSet<PathBuf>>,
    told: Cell<Option<u16>>,
}
impl Ctx {
    fn say(&self, note: &Note) {
        // Nobody may listen any more. The job goes on.
        let _ = write_note(&mut *self.out.borrow_mut(), note);
    }
    fn stopped(&self) -> Result<()> {
        if self.stop.load(SeqCst) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
    /// The last moment before something is touched: is it still what we have looked at?
    fn before(&self, item: Ref<IShellItem>) -> Result<Option<PathBuf>> {
        self.stopped()?;
        let Some(path) = item.as_ref().and_then(path_of) else { return Ok(None) };
        if let Some(m) = self.meant.borrow().get(&path) {
            if !look(&path).ok().flatten().is_some_and(|now| now.is(m)) {
                self.wrong.borrow_mut().get_or_insert(format!("{} is another one by now, so nothing was done with it.", named(&path)));
                return Err(E_ABORT.into());
            }
        }
        #[cfg(debug_assertions)]
        made_up(&path);
        Ok(Some(path))
    }
    fn before_to(&self, item: Ref<IShellItem>, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        let Some(from) = self.before(item)? else { return Ok(()) };
        let Some(to) = to.as_ref().and_then(path_of) else { return Ok(()) };
        // The engine leaves out spaces at the beginning.
        let to = to.join(bare(name_of(name).as_deref().or(from.file_name()).unwrap_or_default()));
        let there = !matches!(look(&to), Ok(None));
        let folder = look(&from).ok().flatten().is_some_and(|m| m.folder && !m.link);
        self.begun.borrow_mut().insert(from, (to, there, folder));
        Ok(())
    }
    fn went_wrong(&self, what: &Path, code: HRESULT) {
        self.failed.borrow_mut().remove(what);
        if code.is_err() && ![E_ABORT, CANCELLED].contains(&code) {
            self.failed.borrow_mut().insert(what.into(), code);
        }
    }
    fn after(&self, did: Did, item: Ref<IShellItem>, code: HRESULT, new: Ref<IShellItem>) {
        let Some(from) = item.as_ref().and_then(path_of) else { return };
        self.went_wrong(&from, code);
        if code.is_err() {
            return;
        }
        let Some(to) = new.as_ref().and_then(path_of) else {
            // Left out by the person, or deleted for good.
            if did == Did::Recycled {
                if matches!(look(&from), Ok(None)) {
                    self.went.borrow_mut().insert(from, None);
                } else if code == FOR_GOOD && self.only_bin.get() && self.asks.get() && self.meant.borrow().contains_key(&from) {
                    self.let_go.borrow_mut().insert(from);
                }
            }
            return;
        };
        let (_, there, folder) = self.begun.borrow_mut().remove(&from).filter(|b| same_path(&b.0, &to)).unwrap_or_default();
        // Two folders have become one. What is new in there is told by itself.
        if there && folder {
            self.went.borrow_mut().insert(from, None);
            return;
        }
        self.went.borrow_mut().insert(from.clone(), Some(to.clone()));
        let mut d = Deed::new(did, from, to);
        d.over = there;
        // While Windows asked its question, somebody may have put another file there. A folder can get another number on its way, and so
        // does everything that goes to another drive.
        if let (true, false, Some(m)) = (did != Did::Copied, d.mark.folder, self.meant.borrow().get(&d.from)) {
            if matches!((m.id, d.mark.id), (Some(a), Some(b)) if a.0 == b.0 && a.1 != b.1) {
                self.wrong.borrow_mut().get_or_insert(format!("{} was another one by the time it was done. It can be taken back.", named(&d.from)));
            }
        }
        self.say(&Note::Did(d.clone()));
        self.deeds.borrow_mut().push(d);
    }
    /// A folder that is deleted for good goes only after everything in it, of which nobody tells.
    pub fn note_gone(&self) {
        let gone = self.let_go.borrow().iter().filter(|p| matches!(look(p), Ok(None))).cloned().collect::<Vec<_>>();
        self.went.borrow_mut().extend(gone.into_iter().map(|p| (p, None)));
    }
    /// Hands something over to the engine, and remembers what it was.
    pub fn mean(&self, path: &Path, mark: &Mark) -> std::result::Result<(IShellItem, PathBuf), String> {
        let i = item(path, mark, false)?;
        let own = path_of(&i).unwrap_or_else(|| path.into());
        self.meant.borrow_mut().insert(own.clone(), *mark);
        Ok((i, own))
    }
}
/// Without spaces at the beginning.
fn bare(name: &OsStr) -> OsString {
    OsString::from_wide(&name.encode_wide().skip_while(|u| *u == 32).collect::<Vec<_>>())
}
fn name_of(p: &PCWSTR) -> Option<OsString> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a text of Windows with its end, for as long as the call lasts.
    Some(OsString::from_wide(unsafe { p.as_wide() })).filter(|n| !n.is_empty())
}
#[implement(IFileOperationProgressSink)]
struct Sink(Rc<Ctx>);
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        trace(format_args!("rename {:?}", item.as_ref().and_then(path_of)));
        self.0.before(item).map(drop)
    }
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, code: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("renamed {:?} {code:?} {:?}", item.as_ref().and_then(path_of), new.as_ref().and_then(path_of)));
        self.0.after(Did::Renamed, item, code, new);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, item: Ref<IShellItem>, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        trace(format_args!("move {:?}", item.as_ref().and_then(path_of)));
        self.0.before_to(item, to, name)
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, code: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("moved {:?} {code:?} {:?}", item.as_ref().and_then(path_of), new.as_ref().and_then(path_of)));
        self.0.after(Did::Moved, item, code, new);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, item: Ref<IShellItem>, to: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        trace(format_args!("copy {:?}", item.as_ref().and_then(path_of)));
        self.0.before_to(item, to, name)
    }
    fn PostCopyItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, code: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("copied {:?} {code:?} {:?}", item.as_ref().and_then(path_of), new.as_ref().and_then(path_of)));
        self.0.after(Did::Copied, item, code, new);
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("delete {flags:x} {:?}", item.as_ref().and_then(path_of)));
        let path = item.as_ref().and_then(path_of);
        // Windows does not say so itself if the person has turned the bin off, or if a file is only in the cloud.
        let let_go = path.as_deref().is_some_and(|p| p.ancestors().any(|a| self.0.let_go.borrow().contains(a)));
        if self.0.only_bin.get() && !let_go && (flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 || path.as_deref().is_some_and(far)) {
            self.0.stopped()?;
            self.0.past_bin.borrow_mut().extend(path);
            // Only an error keeps the engine from deleting it: it takes a success that says "left out" for a yes.
            return Err(E_ABORT.into());
        }
        self.0.before(item).map(drop)
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, code: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("deleted {:?} {code:?} {:?}", item.as_ref().and_then(path_of), new.as_ref().and_then(path_of)));
        self.0.after(Did::Recycled, item, code, new);
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.0.stopped()
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, code: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        trace(format_args!("new {code:?} {:?}", new.as_ref().and_then(path_of)));
        self.0.went_wrong(Path::new(""), code);
        if let (true, Some(to)) = (code.is_ok(), new.as_ref().and_then(path_of)) {
            let d = Deed::new(Did::Made, PathBuf::new(), to);
            self.0.say(&Note::Did(d.clone()));
            self.0.deeds.borrow_mut().push(d);
        }
        Ok(())
    }
    fn UpdateProgress(&self, all: u32, far: u32) -> Result<()> {
        if all > 0 {
            let (from, part) = self.0.part.get();
            let now = Some(((from + part * (far as f64 / all as f64).min(1.0)) * 1000.0) as u16);
            if self.0.told.replace(now) != now {
                self.0.say(&Note::Going(now));
            }
        }
        #[cfg(debug_assertions)]
        if made("slow") {
            std::thread::sleep(Duration::from_millis(200));
        }
        self.0.stopped()
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
fn trace(what: std::fmt::Arguments) {
    if cfg!(debug_assertions) && std::env::var_os("MANTEL_FILES_TRACE").is_some() {
        eprintln!("  engine: {what}");
    }
}

/// Lets the engine do what `add` gives it, and comes back when it is done. `Ok(false)`: the person has stopped it.
pub(super) fn perform(ctx: &Rc<Ctx>, owner: isize, flags: FILEOPERATION_FLAGS, add: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<bool> {
    // SAFETY: objects of this thread. A window that is gone by now is none.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(BASE | flags)?;
        let owner = HWND(owner as _);
        if IsWindow(Some(owner)).as_bool() {
            op.SetOwnerWindow(owner)?;
        }
        let sink = op.Advise(&IFileOperationProgressSink::from(Sink(ctx.clone())))?;
        let done = add(&op);
        trace(format_args!("added {done:?}"));
        let done = done.and_then(|()| op.PerformOperations());
        let aborted = op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false);
        trace(format_args!("end {done:?} aborted {aborted}"));
        let _ = op.Unadvise(sink);
        match done {
            // It is also "aborted" if the person has left something out, and that is an answer like any other.
            Ok(()) => Ok(true),
            Err(e) if [E_ABORT, CANCELLED, HRESULT::from_win32(ERROR_CANCELLED.0)].contains(&e.code()) => Ok(false),
            Err(e) => Err(e),
        }
    }
}
/// How it went, as the person gets to know it.
pub(super) fn end(ctx: &Ctx, done: Result<bool>) -> (How, String) {
    if let Some(w) = ctx.wrong.borrow_mut().take() {
        return (How::Failed, w);
    }
    match done {
        _ if ctx.stop.load(SeqCst) => (How::Stopped, String::new()),
        // It says that all went well also if it gave up on something by itself.
        Ok(true) => match ctx.failed.borrow().iter().next() {
            Some((p, code)) => (How::Failed, if p.as_os_str().is_empty() { trouble(&(*code).into()) } else { format!("{}: {}", named(p), trouble(&(*code).into())) }),
            None => (How::Done, String::new()),
        },
        Ok(false) => (How::Stopped, String::new()),
        Err(e) => (How::Failed, trouble(&e)),
    }
}
fn trouble(e: &Error) -> String {
    let text = e.message();
    if text.is_empty() {
        format!("Windows could not do it ({:#010x}).", e.code().0)
    } else {
        text
    }
}

type Things = Vec<(PathBuf, Mark)>;
/// Each once. All of them have to be there before anything is begun.
fn things(what: &[PathBuf]) -> std::result::Result<Things, String> {
    let mut seen = HashSet::new();
    let all: Things = what.iter().map(|p| thing(p)).collect::<std::result::Result<_, _>>()?;
    Ok(all.into_iter().filter(|t| seen.insert(t.0.clone())).collect())
}
fn same_folder(a: (&Path, &Mark), b: (&Path, &Mark)) -> bool {
    match (a.1.id, b.1.id) {
        (Some(x), Some(y)) if x == y => true,
        _ => same_path(a.0, b.0),
    }
}
/// Apart from the others: those that are in the folder already where everything is to go.
fn apart(all: Things, to: &Path, there: &Mark) -> std::result::Result<(Things, Things), String> {
    let up = above(to);
    let mut parents: HashMap<PathBuf, bool> = HashMap::new();
    let (mut home, mut away) = (vec![], vec![]);
    for (path, mark) in all {
        if mark.folder && !mark.link && up.iter().any(|(p, m)| same_folder((p, m), (&path, &mark))) {
            return Err(format!("{} cannot go into itself.", named(&path)));
        }
        let parent = path.parent().unwrap_or(&path).to_path_buf();
        let own = match parents.get(&parent) {
            Some(own) => *own,
            None => {
                let (p, m) = target(&parent)?;
                *parents.entry(parent).or_insert(same_folder((&p, &m), (to, there)))
            }
        };
        if own { &mut home } else { &mut away }.push((path, mark));
    }
    Ok((home, away))
}
/// Without what is inside of another one that is named as well.
fn outer(all: Things) -> Things {
    let paths: HashSet<PathBuf> = all.iter().map(|t| t.0.clone()).collect();
    all.into_iter().filter(|(p, _)| !p.ancestors().skip(1).any(|a| paths.contains(a))).collect()
}

fn run_job(ctx: &Rc<Ctx>, owner: isize, job: &Job) -> std::result::Result<Note, String> {
    let mean = |all: Things| all.iter().map(|(p, m)| ctx.mean(p, m)).collect::<std::result::Result<Vec<_>, _>>();
    // The paths of what was asked for, in that order.
    let mut asked: Vec<PathBuf> = vec![];
    // SAFETY, for all calls below: objects and texts live through them.
    let done = match job {
        Job::Copy { what, to } => {
            let (to, there) = target(to)?;
            let all = things(what)?;
            let order: Vec<PathBuf> = all.iter().map(|t| t.0.clone()).collect();
            let into = item(&to, &there, true)?;
            let (home, away) = apart(all, &to, &there)?;
            let share = away.len() as f64 / (home.len() + away.len()).max(1) as f64;
            let paths: Vec<PathBuf> = away.iter().chain(&home).map(|t| t.0.clone()).collect();
            let (away, home) = (mean(away)?, mean(home)?);
            let own: HashMap<_, _> = paths.into_iter().zip(away.iter().chain(&home).map(|t| t.1.clone())).collect();
            asked.extend(order.iter().filter_map(|p| own.get(p).cloned()));
            let mut done = Ok(true);
            // Only beside itself a copy gets another name without a question.
            for (all, flags, part) in [(away, FILEOPERATION_FLAGS(0), (0.0, share)), (home, FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS, (share, 1.0 - share))] {
                if !all.is_empty() && matches!(done, Ok(true)) {
                    ctx.part.set(part);
                    done = perform(ctx, owner, flags, |op| all.iter().try_for_each(|(i, _)| unsafe { op.CopyItem(i, &into, None, None) }));
                }
            }
            done
        }
        Job::Move { what, to } => {
            let (to, there) = target(to)?;
            let into = item(&to, &there, true)?;
            // What is there already is moved by leaving it alone.
            let (_, away) = apart(things(what)?, &to, &there)?;
            let all = mean(away)?;
            asked.extend(all.iter().map(|t| t.1.clone()));
            if all.is_empty() {
                Ok(true)
            } else {
                perform(ctx, owner, FILEOPERATION_FLAGS(0), |op| all.iter().try_for_each(|(i, _)| unsafe { op.MoveItem(i, &into, None, None) }))
            }
        }
        Job::Recycle(what) => {
            let all = mean(outer(things(what)?))?;
            asked.extend(all.iter().map(|t| t.1.clone()));
            into_bin(ctx, owner, &all.iter().map(|(i, p)| (i, p.as_path())).collect::<Vec<_>>(), true)?
        }
        Job::Erase(what) => {
            let all = mean(outer(things(what)?))?;
            asked.extend(all.iter().map(|t| t.1.clone()));
            // The window has asked already.
            perform(ctx, owner, FOF_NOCONFIRMATION, |op| all.iter().try_for_each(|(i, _)| unsafe { op.DeleteItem(i, None) }))
        }
        Job::Rename { what, name } => {
            let (path, mark) = thing(what)?;
            if let Some(w) = wrong_name(name) {
                return Err(w);
            }
            if path.file_name() == Some(name) {
                return Ok(Note::End { how: How::Done, new: vec![], says: String::new(), deeds: vec![], tally: Tally { done: 1, of: 1, over: 0 } });
            }
            if path.file_name().is_some_and(|n| bare(n) == *name) {
                return Err(format!("Windows takes {} and {} for the same name. Give it another one first.", named(&path), called(name)));
            }
            taken(&path, &mark, &path.with_file_name(name))?;
            let (i, own) = ctx.mean(&path, &mark)?;
            asked.push(own);
            let done = perform(ctx, owner, FILEOPERATION_FLAGS(0), |op| unsafe { op.RenameItem(&i, &HSTRING::from(name.as_os_str()), None) });
            // Nobody is to find out later that Windows had its own idea of the name.
            if let Some(d) = ctx.deeds.borrow().first().filter(|d| d.to.file_name() != Some(name)) {
                ctx.wrong.borrow_mut().get_or_insert(format!("Windows has named it {}.", named(&d.to)));
            }
            done
        }
        Job::Folder { inside, name } => {
            let (inside, there) = target(inside)?;
            if let Some(w) = wrong_name(name) {
                return Err(w);
            }
            let into = item(&inside, &there, true)?;
            perform(ctx, owner, FOF_RENAMEONCOLLISION, |op| unsafe { op.NewItem(&into, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name.as_os_str()), None, None) })
        }
    };
    let (how, says) = end(ctx, done);
    let begun = ctx.begun.take().into_values().filter(|(_, there, folder)| *folder && !there).map(|b| b.0).collect();
    let went = ctx.went.take();
    // What is in the bin is nothing new for the person.
    let binned = matches!(job, Job::Recycle(_) | Job::Erase(_));
    let mut new: Vec<PathBuf> = asked.iter().filter(|_| !binned).filter_map(|p| went.get(p).cloned().flatten()).collect();
    let deeds = tidy(ctx.deeds.take(), begun);
    let made = deeds.iter().filter(|d| d.did == Did::Made).map(|d| d.to.clone());
    let tally = if let Job::Folder { .. } = job {
        Tally { done: made.clone().count() as u32, of: 1, over: 0 }
    } else {
        let gone = |p: &Path| matches!(look(p), Ok(None));
        let whole = |p: &&PathBuf| match went.get(*p) {
            Some(Some(_)) => true,
            // Two folders became one. Something may have been left out, and is still in the old one.
            Some(None) => !matches!(job, Job::Move { .. }) || gone(p),
            // A folder that is deleted for good is reported before it is gone.
            None => binned && gone(p),
        };
        Tally { done: asked.iter().filter(whole).count() as u32, of: asked.len() as u32, over: 0 }
    };
    new.extend(made);
    Ok(Note::End { how, new, says, deeds: if any(&deeds) { deeds } else { vec![] }, tally })
}
/// Whether another one has this name. Large and small letters of its own name may change.
pub(super) fn taken(path: &Path, mark: &Mark, to: &Path) -> std::result::Result<(), String> {
    match look(to) {
        Ok(None) => Ok(()),
        Ok(Some(m)) if m.is(mark) && same_path(path, to) => Ok(()),
        Ok(Some(_)) => Err(format!("There is already another {} here.", named(to))),
        Err(e) => Err(format!("{}: {}.", named(to), says(&e))),
    }
}

/// Whether the program was started for a job.
pub fn asked() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == WORD)
}
/// Does the job from the input, and goes.
pub fn run() -> ! {
    #[cfg(debug_assertions)]
    made_settings();
    // SAFETY: called once, at the start of a process of our own. The handle is ours alone from here on.
    let out = unsafe {
        // If it crashes, nobody is told on the screen. Who asked for the job says so.
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        // Nothing that lies in the folder we happen to be in is loaded.
        let _ = SetDllDirectoryW(w!(""));
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        let out = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        // What an extension writes there would be taken for a report.
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default());
        let _ = OleInitialize(None);
        File::from_raw_handle(out.0)
    };
    let mut from = std::io::stdin();
    let Ok((owner, order)) = read_order(&mut from) else { leave(2) };
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    std::thread::spawn(move || {
        let mut b = [0];
        // At its end the program that asked is gone. That is no reason to stop.
        while from.read_exact(&mut b).is_ok() {
            if b[0] == STOP {
                told.store(true, SeqCst);
            }
        }
    });
    let ctx = Rc::new(Ctx {
        out: RefCell::new(out),
        stop,
        meant: Default::default(),
        begun: Default::default(),
        deeds: Default::default(),
        went: Default::default(),
        wrong: Default::default(),
        failed: Default::default(),
        part: Cell::new((0.0, 1.0)),
        only_bin: Cell::new(false),
        past_bin: Default::default(),
        asks: Cell::new(false),
        let_go: Default::default(),
        told: Cell::new(None),
    });
    let end = match &order {
        Order::Do(job) => run_job(&ctx, owner, job),
        Order::Undo(deeds) => Ok(back::undo(&ctx, owner, deeds)),
    };
    ctx.say(&end.unwrap_or_else(|says| Note::End { how: How::Failed, new: vec![], says, deeds: if let Order::Undo(d) = order { d } else { vec![] }, tally: Tally::default() }));
    // What the shell still has to tell others about this goes out in this time. Nobody waits for us any more.
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        let mut m = MSG::default();
        // SAFETY: messages of this thread.
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
        }
    }
    leave(0)
}
/// Without taking apart what others have loaded, which is where many of them fail or wait forever.
fn leave(code: u32) -> ! {
    // SAFETY: ourselves.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}
/// Settings of the person that are made up for a test, which this process then takes for the real ones.
#[cfg(debug_assertions)]
fn made_settings() {
    use windows::Win32::System::Registry::*;
    if let Some(name) = std::env::var_os("MANTEL_FILES_SETTINGS") {
        let mut key = HKEY::default();
        // SAFETY: before anything else has read them. If it does not work, nothing may be done with the real ones.
        let done = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(name), None, KEY_READ, &mut key).ok().and_then(|()| RegOverridePredefKey(HKEY_CURRENT_USER, Some(key)).ok()) };
        if done.is_err() {
            leave(4);
        }
    }
}
/// Accidents and slow disks made up for the tests, in builds for them only.
#[cfg(debug_assertions)]
fn made(what: &str) -> bool {
    std::env::var("MANTEL_FILES_MADE").is_ok_and(|m| m == what)
}
#[cfg(debug_assertions)]
fn made_up(path: &Path) {
    if made("crash") && path.extension() == Some(OsStr::new("crash")) {
        leave(3);
    }
}
