//! Hears what changes in the open folders. One thread for all of them, asleep until Windows has something, and only while a folder is
//! watched.
//!
//! A folder that is watched is open, and that must not be in anybody's way:
//! - It is shared for reading, writing and deleting, so it can be renamed and deleted itself.
//! - Windows renames no folder while one below it is open. So there is an oplock on it as well: whoever renames something above or
//!   deletes the folder has to wait until we have let go, which takes a moment only. Then the folder is looked at again.
//! - A drive that wants to go asks first, and then the folder is let go of before the answer.
use super::Open;
use crate::lock;
use std::ffi::{c_void, OsString};
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;
use windows::core::{Result, HSTRING};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_FUNCTION, ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, ERROR_NOT_SUPPORTED, ERROR_OPERATION_ABORTED, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, INFINITE, THREAD_PRIORITY_HIGHEST};
use windows::Win32::System::IO::{CreateIoCompletionPort, DeviceIoControl, GetQueuedCompletionStatus, PostQueuedCompletionStatus, OVERLAPPED};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Room for some hundred changes. If it is not enough, the folder is read again, which would then be the quicker way anyway.
const ROOM: usize = 16 << 10;
/// So many changes wake us for the oplock between two looks at the folder.
const MOST: u32 = 100;

pub struct Change {
    pub name: OsString,
    /// It came, or got this name.
    pub came: bool,
    /// It went, or got another name.
    pub went: bool,
}

/// A handle that may go from thread to thread.
struct Handle(HANDLE);
// SAFETY: a handle of the kernel is good in every thread.
unsafe impl Send for Handle {}

pub struct Watch {
    whose: Weak<Open>,
    handle: Mutex<Option<Handle>>,
    /// Asks before its drive goes. The number of `HCMNOTIFICATION`.
    drive: Mutex<Option<usize>>,
    far: bool,
    /// Windows tells us of the next change.
    armed: AtomicBool,
    guarded: AtomicBool,
    /// So many times the oplock was renewed since the last look at the folder.
    renewed: AtomicU32,
    /// So many milliseconds pass before the oplock is answered for.
    #[cfg(test)]
    pub slow: std::sync::atomic::AtomicU64,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Changes,
    /// Somebody wants what the oplock is about.
    Guard,
}
/// What Windows is at, and writes to. It holds the watch for as long as that lasts.
#[repr(C)]
struct Op {
    /// The first, so that its place is that of the whole.
    ov: OVERLAPPED,
    what: What,
    watch: Arc<Watch>,
    room: Vec<u32>,
    input: REQUEST_OPLOCK_INPUT_BUFFER,
    output: REQUEST_OPLOCK_OUTPUT_BUFFER,
}

#[derive(Default)]
struct Desk {
    running: bool,
    /// Ops that Windows has.
    flying: usize,
    timers: Vec<(Instant, Weak<Open>)>,
    ending: Vec<Arc<Watch>>,
}
struct Watcher {
    port: Handle,
    desk: Mutex<Desk>,
}
// SAFETY: a completion port is made for being used from many threads.
unsafe impl Sync for Watcher {}

fn watcher() -> Option<&'static Watcher> {
    static ONE: OnceLock<Option<Watcher>> = OnceLock::new();
    // SAFETY: a new port, which stays as long as the process.
    ONE.get_or_init(|| unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }.ok().map(|port| Watcher { port: Handle(port), desk: Default::default() })).as_ref()
}

impl Watcher {
    /// Changes what the thread has to do, and has it look.
    fn tell(&'static self, change: impl FnOnce(&mut Desk)) {
        let mut d = lock(&self.desk);
        change(&mut d);
        if !d.running {
            d.running = std::thread::Builder::new().name("files-watch".into()).spawn(move || self.run()).is_ok();
        }
        // SAFETY: our own port, and a word without any content.
        let _ = unsafe { PostQueuedCompletionStatus(self.port.0, 0, 0, None) };
    }
    /// Gives an op to Windows. False: it did not take it.
    fn begin(&'static self, op: Box<Op>, ask: impl FnOnce(*mut Op) -> Result<()>) -> std::result::Result<(), WIN32_ERROR> {
        self.tell(|d| d.flying += 1);
        let op = Box::into_raw(op);
        if let Err(e) = ask(op) {
            let e = WIN32_ERROR(e.code().0 as u32 & 0xFFFF);
            if e != ERROR_IO_PENDING {
                // SAFETY: Windows did not take it, so nobody else has it.
                drop(unsafe { Box::from_raw(op) });
                self.tell(|d| d.flying -= 1);
                return Err(e);
            }
        }
        // Also what was done at once comes through the port.
        Ok(())
    }
    fn run(&'static self) {
        // Until a change is answered for, nothing above the folder can be renamed. That is never to wait for others on a busy PC, and there is
        // not much to do here.
        // SAFETY: this thread.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        super::hands::prepare_thread();
        loop {
            let (ending, due, wait) = {
                let mut d = lock(&self.desk);
                let now = Instant::now();
                let due: Vec<Weak<Open>> = d.timers.iter().filter(|t| t.0 <= now).map(|t| t.1.clone()).collect();
                d.timers.retain(|t| t.0 > now);
                let ending = std::mem::take(&mut d.ending);
                let next = d.timers.iter().map(|t| t.0).min();
                if ending.is_empty() && due.is_empty() && next.is_none() && d.flying == 0 {
                    d.running = false;
                    return;
                }
                // Rounded up, so that it does not wake just before the time.
                let wait = next.map_or(INFINITE, |t| (t - now).as_micros().div_ceil(1000) as u32);
                (ending, due, wait)
            };
            let some = !ending.is_empty() || !due.is_empty();
            for watch in ending {
                watch.end();
            }
            for open in due.iter().filter_map(Weak::upgrade) {
                open.due();
            }
            if some {
                continue;
            }
            let (mut bytes, mut key, mut ov) = (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
            // SAFETY: the port is ours, and Windows writes to these three only during the call.
            let got = unsafe { GetQueuedCompletionStatus(self.port.0, &mut bytes, &mut key, &mut ov, wait) };
            if ov.is_null() {
                continue;
            }
            lock(&self.desk).flying -= 1;
            // SAFETY: every OVERLAPPED at this port is the beginning of an `Op` from `begin`, and comes back once.
            let op = *unsafe { Box::from_raw(ov.cast::<Op>()) };
            op.done(bytes as usize, got.map_or_else(|e| WIN32_ERROR(e.code().0 as u32 & 0xFFFF), |_| ERROR_SUCCESS));
        }
    }
}

/// Wakes the folder at this time.
pub fn at(time: Instant, open: Weak<Open>) {
    if let Some(w) = watcher() {
        w.tell(|d| d.timers.push((time, open)));
    }
}
/// Lets go of the folder, without waiting for it.
pub fn end(watch: Arc<Watch>) {
    if let Some(w) = watcher() {
        w.tell(|d| d.ending.push(watch));
    }
}

/// Watches from now on. May take as long as opening the folder does. `None`: this one cannot be watched.
pub fn begin(path: &Path, whose: Weak<Open>, far: bool, may_go: bool) -> Option<Arc<Watch>> {
    let w = watcher()?;
    // SAFETY: the path ends with a zero and lives, and what comes back belongs to us.
    let handle = unsafe {
        CreateFileW(&HSTRING::from(path), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None)
    }
    .ok()?;
    let handle = Handle(handle);
    // SAFETY: both are ours. Being at a port, what is asked of this handle does not end with the thread that asked.
    if unsafe { CreateIoCompletionPort(handle.0, Some(w.port.0), 0, 0) }.is_err() {
        // SAFETY: ours, and nobody else has it.
        let _ = unsafe { CloseHandle(handle.0) };
        return None;
    }
    // Behind a letter, or a link on a disk of this PC, there may be a server all the same. The open folder knows.
    let far = far || is_remote(handle.0);
    let watch = Arc::new(Watch {
        whose,
        handle: Mutex::new(Some(handle)),
        drive: Mutex::new(None),
        far,
        armed: AtomicBool::new(false),
        guarded: AtomicBool::new(false),
        renewed: AtomicU32::new(0),
        #[cfg(test)]
        slow: Default::default(),
    });
    if may_go && !far {
        watch.ask_before_going();
    }
    if watch.arm() {
        Some(watch)
    } else {
        end(watch);
        None
    }
}

fn is_remote(folder: HANDLE) -> bool {
    let mut about = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the handle is open, and the room is as large as is said. On a disk of this PC it is an error.
    unsafe { GetFileInformationByHandleEx(folder, FileRemoteProtocolInfo, (&raw mut about).cast(), size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32) }.is_ok()
}

impl Watch {
    /// Hear of the next changes. What came since the last time was kept by Windows and comes at once. To be called before the folder is
    /// looked at, so that nothing falls in between.
    pub fn arm(self: &Arc<Self>) -> bool {
        let Some(w) = watcher() else { return false };
        let handle = lock(&self.handle);
        let Some(h) = handle.as_ref().map(|h| h.0) else { return false };
        if !self.armed.swap(true, Ordering::AcqRel) {
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_ATTRIBUTES | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
            // SAFETY: the op lives until it comes back through the port, its room with it, and the handle is open while we hold the lock.
            let asked =
                w.begin(self.op(What::Changes, vec![0; ROOM / 4]), |op| unsafe { ReadDirectoryChangesW(h, (*op).room.as_mut_ptr().cast(), ROOM as u32, false, filter, None, Some(op.cast()), None) });
            if asked.is_err() {
                self.armed.store(false, Ordering::Release);
                return false;
            }
        }
        self.renewed.store(0, Ordering::Release);
        if !self.far && !self.guarded.load(Ordering::Acquire) {
            // Not every file system knows this. Then only what is above the folder cannot be renamed.
            self.guard(h, REQUEST_OPLOCK_INPUT_FLAG_REQUEST);
        }
        true
    }
    fn op(self: &Arc<Self>, what: What, room: Vec<u32>) -> Box<Op> {
        Box::new(Op { ov: Default::default(), what, watch: self.clone(), room, input: Default::default(), output: Default::default() })
    }
    /// The caller holds the lock of the handle.
    fn guard(self: &Arc<Self>, h: HANDLE, flags: u32) -> bool {
        let Some(w) = watcher() else { return false };
        let mut op = self.op(What::Guard, vec![]);
        op.input = REQUEST_OPLOCK_INPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16,
            RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE,
            Flags: flags,
        };
        op.output.StructureVersion = REQUEST_OPLOCK_CURRENT_VERSION as u16;
        op.output.StructureLength = size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u16;
        self.guarded.store(true, Ordering::Release);
        // SAFETY: input and output are in the op, which lives until it comes back, and the handle is open.
        let asked = w.begin(op, |op| unsafe {
            let (input, output) = (&raw const (*op).input, &raw mut (*op).output);
            DeviceIoControl(
                h,
                FSCTL_REQUEST_OPLOCK,
                Some(input.cast()),
                size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u32,
                Some(output.cast()),
                size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u32,
                None,
                Some(op.cast()),
            )
        });
        if asked.is_err() {
            self.guarded.store(false, Ordering::Release);
        }
        asked.is_ok()
    }
    /// Closes the folder. True: it was open.
    fn close(&self) -> bool {
        let mut handle = lock(&self.handle);
        let Some(h) = handle.take() else { return false };
        // SAFETY: ours, taken out under the lock, so nobody uses it any more. What Windows is still at comes back as aborted.
        let _ = unsafe { CloseHandle(h.0) };
        true
    }
    #[cfg(test)]
    pub fn is_far(&self) -> bool {
        self.far
    }
    pub fn is_open(&self) -> bool {
        lock(&self.handle).is_some()
    }
    /// On the thread of the watcher.
    fn end(self: Arc<Self>) {
        if self.far {
            // A server may take its time even for that. There are never more of these than there were folders open.
            let _ = std::thread::Builder::new().spawn(move || self.close());
            return;
        }
        self.close();
        if let Some(n) = lock(&self.drive).take() {
            // SAFETY: registered by `ask_before_going`, and taken out, so this happens once. It waits until no call of `asked` is under
            // way, and this thread is none. After that the watch that was given to it can be let go of.
            unsafe {
                CM_Unregister_Notification(HCMNOTIFICATION(n as *mut c_void));
                drop(Arc::from_raw(Arc::as_ptr(&self)));
            }
        }
    }
    fn ask_before_going(self: &Arc<Self>) -> bool {
        let handle = lock(&self.handle);
        let Some(h) = handle.as_ref() else { return false };
        let filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
            u: CM_NOTIFY_FILTER_0 { DeviceHandle: CM_NOTIFY_FILTER_0_1 { hTarget: h.0 } },
            ..Default::default()
        };
        let us = Arc::into_raw(self.clone());
        let mut n = HCMNOTIFICATION::default();
        let mut drive = lock(&self.drive);
        // SAFETY: the filter lives during the call. `us` is held until `end` has taken this back.
        unsafe {
            if CM_Register_Notification(&filter, Some(us.cast()), Some(asked), &mut n) != CR_SUCCESS {
                drop(Arc::from_raw(us));
                return false;
            }
        }
        *drive = Some(n.0 as usize);
        true
    }
    /// The drive of the folder says something. Whoever wants it to go waits for this.
    pub fn drive_says(&self, action: CM_NOTIFY_ACTION, event: windows::core::GUID) {
        let open = self.whose.upgrade();
        let wants_to_go = action == CM_NOTIFY_ACTION_DEVICEQUERYREMOVE || action == CM_NOTIFY_ACTION_DEVICECUSTOMEVENT && [GUID_IO_VOLUME_LOCK, GUID_IO_VOLUME_DISMOUNT].contains(&event);
        let stays = action == CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED
            || action == CM_NOTIFY_ACTION_DEVICECUSTOMEVENT && [GUID_IO_VOLUME_LOCK_FAILED, GUID_IO_VOLUME_DISMOUNT_FAILED, GUID_IO_VOLUME_UNLOCK, GUID_IO_VOLUME_MOUNT].contains(&event);
        let went = action == CM_NOTIFY_ACTION_DEVICEREMOVECOMPLETE;
        if let Some(open) = &open {
            if wants_to_go {
                open.leaving.store(true, Ordering::Release);
            } else if stays || went {
                // Some drives say things that nobody asked for, and then nothing has to be done.
                if open.leaving.swap(false, Ordering::AcqRel) || went {
                    open.look_later();
                }
            }
        }
        if wants_to_go {
            self.close();
        }
    }
}
/// Windows calls this on a thread of its own.
///
/// # Safety
/// `us` is the watch from `ask_before_going`, and `data` is what Windows says about `action`.
unsafe extern "system" fn asked(_: HCMNOTIFICATION, us: *const c_void, action: CM_NOTIFY_ACTION, data: *const CM_NOTIFY_EVENT_DATA, _: u32) -> u32 {
    // SAFETY: held until this notification is taken back, which waits for us.
    let watch = unsafe { &*us.cast::<Watch>() };
    let event = if action == CM_NOTIFY_ACTION_DEVICECUSTOMEVENT && !data.is_null() {
        // SAFETY: for this action that is the part that is filled in.
        unsafe { (*data).u.DeviceHandle.EventGuid }
    } else {
        Default::default()
    };
    watch.drive_says(action, event);
    ERROR_SUCCESS.0
}

impl Op {
    fn done(self, bytes: usize, result: WIN32_ERROR) {
        let watch = &self.watch;
        let open = watch.whose.upgrade();
        match self.what {
            What::Changes => {
                watch.armed.store(false, Ordering::Release);
                let Some(open) = open.filter(|_| watch.is_open()) else { return };
                match result {
                    // Nothing in it: there were more changes than room.
                    ERROR_SUCCESS => open.changed(changes(&self.room, bytes), bytes == 0),
                    ERROR_NOTIFY_ENUM_DIR | ERROR_OPERATION_ABORTED => open.changed(vec![], true),
                    // It cannot be done here at all, so trying again would not help.
                    ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED => end(self.watch.clone()),
                    // Mostly: the folder has been deleted, and is gone for good only when we have closed it.
                    _ => {
                        end(self.watch.clone());
                        open.lost_sight();
                    }
                }
            }
            What::Guard => {
                #[cfg(test)]
                std::thread::sleep(std::time::Duration::from_millis(watch.slow.load(Ordering::Acquire)));
                watch.guarded.store(false, Ordering::Release);
                let handle = lock(&watch.handle);
                // Without one it has been let go of already, and this only says so.
                let Some(h) = handle.as_ref().map(|h| h.0) else { return };
                // An error says that the oplock cannot be had again, as with ERROR_CANNOT_GRANT_REQUESTED_OPLOCK: somebody came for the
                // folder before we had answered for a change in it. They wait until it is let go of, for ever if it is not.
                let only_changed = result == ERROR_SUCCESS && self.output.NewOplockLevel == 0;
                // Something in the folder has changed, for which nobody waits. But they would for the next step, a deletion of all of it,
                // until this is answered. A folder in which very much happens should not wake us for all of it. Then it is let go of until
                // the next look: open and without an oplock it would keep everything above it from being renamed.
                let answered = only_changed && watch.renewed.fetch_add(1, Ordering::AcqRel) < MOST && watch.guard(h, REQUEST_OPLOCK_INPUT_FLAG_ACK);
                drop(handle);
                if !answered {
                    // Somebody deletes the folder, or renames it or one above, and waits for us.
                    watch.close();
                    end(watch.clone());
                }
                if let Some(open) = open {
                    if answered {
                        open.changed(vec![], false);
                    } else {
                        open.look_later();
                    }
                }
            }
        }
    }
}

/// Reads what Windows has written.
fn changes(room: &[u32], bytes: usize) -> Vec<Change> {
    let all: Vec<u16> = room.iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).take(bytes.div_ceil(2)).collect();
    let word = |at: usize| Some(u32::from(*all.get(at)?) | u32::from(*all.get(at + 1)?) << 16);
    let mut out = vec![];
    let mut at = 0;
    while let (Some(next), Some(action), Some(long)) = (word(at), word(at + 2), word(at + 4)) {
        let Some(name) = all.get(at + 6..at + 6 + long as usize / 2) else { break };
        let is = |all: [FILE_ACTION; 2]| all.contains(&FILE_ACTION(action));
        out.push(Change { name: OsString::from_wide(name), came: is([FILE_ACTION_ADDED, FILE_ACTION_RENAMED_NEW_NAME]), went: is([FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_OLD_NAME]) });
        if next == 0 {
            break;
        }
        at += next as usize / 2;
    }
    out
}

#[cfg(test)]
pub fn is_quiet() -> bool {
    watcher().is_none_or(|w| !lock(&w.desk).running)
}
/// Drives cannot be made to go in a test, so this is as far as it gets: Windows takes the question for a folder.
#[cfg(test)]
pub fn can_ask_before_going(watch: &Arc<Watch>) -> bool {
    watch.ask_before_going()
}
