//! What leaves the window: files that are opened, copied or pulled out, and the programs of Windows that show a folder.
//!
//! Core ends everything in our job together with us, and a program that was opened for the person has to stay. `ShellExecuteEx` cannot be told
//! to start something outside of a job. So this program starts itself once more outside of it, and that one asks Windows and goes.
use crate::lock;
use crate::page::{Hands, Tell};
use crate::path::{changed, ending};
use crate::seen::{Item, Place};
use crate::window::{self, Shared};
use crate::work::exact;
use mantel_kit::out as kit;
use mantel_kit::window::Handle;
use mantel_protocol::Outcome;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, GlobalFree, CLIPBRD_E_CANT_OPEN, FILETIME, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, WIN32_FIND_DATAW};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::{EmptyClipboard, GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::{CreateProcessW, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY, SW_SHOWNORMAL};

/// The word that makes the program the helper.
pub const WORD: &str = "--open";
/// More than anybody opens at once, and an end for an input that has none.
const MOST: u64 = 16 << 20;

/// What the helper reads: a screen, then the paths in letters of two bytes, each with a zero. Not on its command line, which every program
/// can read and which is too short for many.
pub fn order(screen: u64, paths: &[PathBuf]) -> Vec<u8> {
    let mut out = screen.to_le_bytes().to_vec();
    for p in paths {
        out.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    out
}
pub fn orders(from: &[u8]) -> Option<(u64, Vec<PathBuf>)> {
    let (screen, rest) = from.split_at_checked(8)?;
    let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    // Without its zero the last one is not whole, and half a path is another file.
    let end = units.iter().rposition(|u| *u == 0)?;
    let all = units[..end].split(|u| *u == 0).map(|u| PathBuf::from(OsString::from_wide(u))).filter(|p| p.is_absolute()).collect();
    Some((u64::from_le_bytes(screen.try_into().ok()?), all))
}
/// Opens each as a double click in Explorer would. What Windows wants to know about a file from the web it asks here, and it says itself what
/// does not work.
pub fn helper(from: impl Read) {
    let mut bytes = vec![];
    if from.take(MOST).read_to_end(&mut bytes).is_err() {
        return;
    }
    let Some((screen, paths)) = orders(&bytes) else { return };
    // SAFETY: the texts live through the calls. The thread waits until each has been handed over.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        // Of a name that Windows would change another file would open.
        for p in paths.into_iter().filter(|p| changed(p).is_none()) {
            let (file, folder) = (HSTRING::from(p.as_path()), HSTRING::from(p.parent().unwrap_or(&p)));
            let mut i = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_HMONITOR,
                lpFile: PCWSTR(file.as_ptr()),
                lpDirectory: PCWSTR(folder.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            i.Anonymous.hMonitor = HANDLE(screen as usize as _);
            // By its place and not by its path: for `plain` Windows would also try `plain.bat`, and run that.
            let ids = Ids::of(&p, None);
            match &ids {
                Ok(ids) => {
                    i.fMask |= SEE_MASK_INVOKEIDLIST;
                    i.lpIDList = ids.0[0] as _;
                    i.lpFile = PCWSTR::null();
                }
                // It is gone or cannot be reached, and Windows says so. Without an ending that would again be another one.
                Err(_) if p.extension().is_none() => continue,
                Err(_) => {}
            }
            let _ = ShellExecuteExW(&mut i);
        }
    }
}

/// On a thread of its own: what lies on a computer that sleeps takes its time.
fn away(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(f);
}
/// The other program may come to the front, since the person has just asked for it here.
fn allow() {
    // SAFETY: nothing is handed over.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}
fn named(all: &[PathBuf]) -> String {
    match all {
        [one] => format!("\u{201c}{}\u{201d}", crate::words::plain(one.file_name().unwrap_or(one.as_os_str()))),
        _ => format!("{} files", all.len()),
    }
}
fn send(order: &[u8]) -> io::Result<()> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg(WORD).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags((CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW).0);
    let mut child = c.spawn()?;
    child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?.write_all(order)
}

struct Com;
impl Com {
    fn new() -> Com {
        // SAFETY: undone when this goes.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Com
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `new`; it is only made on threads of our own, where that has worked.
        unsafe { CoUninitialize() };
    }
}
/// Where a shortcut leads, if that is a folder. It is only read: nothing is looked for that has moved.
pub fn leads(link: &Path) -> Option<PathBuf> {
    if ending(link.as_os_str()) != "lnk" {
        return None;
    }
    let _com = Com::new();
    let mut to = [0u16; 1024];
    // SAFETY: the room is as large as is said, and everything lives through the calls.
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        l.GetPath(&mut to, std::ptr::null_mut(), 0).ok()?;
    }
    let n = to.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&to[..n]))).filter(|p| p.is_absolute() && p.is_dir())
}

/// Tells the shell what a file is, so that it does not look for one.
#[implement(IFileSystemBindData)]
struct Known(WIN32_FIND_DATAW);
impl IFileSystemBindData_Impl for Known_Impl {
    fn SetFindData(&self, _: *const WIN32_FIND_DATAW) -> Result<()> {
        Ok(())
    }
    fn GetFindData(&self, to: *mut WIN32_FIND_DATAW) -> Result<()> {
        // SAFETY: the shell gives room for one.
        unsafe { to.write(self.0) };
        Ok(())
    }
}
/// To be given to the shell with a path, which it then takes for this without asking a disk.
pub(crate) fn taken_as(it: WIN32_FIND_DATAW) -> Result<IBindCtx> {
    // SAFETY: both live as long as somebody has them.
    unsafe {
        let b = CreateBindCtx(0)?;
        b.RegisterObjectParam(STR_FILE_SYS_BIND_DATA, &IFileSystemBindData::from(Known(it)))?;
        Ok(b)
    }
}
/// The places of things as the shell knows them, which is no text that could be read in another way.
struct Ids(Vec<*const ITEMIDLIST>);
impl Ids {
    fn of(path: &Path, as_is: Option<&IBindCtx>) -> Result<Ids> {
        let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
        // SAFETY: the text lives through the call, and what comes back is ours.
        unsafe { SHParseDisplayName(&HSTRING::from(path), as_is, &mut id, 0, None)? };
        Ok(Ids(vec![id]))
    }
}
impl Drop for Ids {
    fn drop(&mut self) {
        // SAFETY: each was given to us and is freed once.
        self.0.iter().for_each(|p| unsafe { CoTaskMemFree(Some(*p as _)) });
    }
}
/// Things of one folder as Explorer would hand them over, with all the forms that programs ask for. What they are is known from the list,
/// so no disk is asked: a server that does not answer would hold up the window. The thread needs COM.
pub fn data(folder: &Path, items: &[Item]) -> Result<IDataObject> {
    let two = |v: u64| ((v >> 32) as u32, v as u32);
    let is = |i: &Item| {
        let kind = if i.folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let ((high, low), (late, early)) = (two(i.size), two(i.changed));
        WIN32_FIND_DATAW { dwFileAttributes: kind.0, nFileSizeHigh: high, nFileSizeLow: low, ftLastWriteTime: FILETIME { dwLowDateTime: early, dwHighDateTime: late }, ..Default::default() }
    };
    // SAFETY: the lists live until everything that is made from them has copies.
    unsafe {
        let own = Ids::of(folder, Some(&taken_as(WIN32_FIND_DATAW { dwFileAttributes: FILE_ATTRIBUTE_DIRECTORY.0, ..Default::default() })?))?;
        let from: IShellFolder = SHBindToObject(None, own.0[0], None)?;
        let mut all = Ids(vec![]);
        for i in items {
            let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
            from.ParseDisplayName(HWND::default(), &taken_as(is(i))?, &HSTRING::from(i.name.as_os_str()), None, &mut id, std::ptr::null_mut())?;
            all.0.push(id);
        }
        from.GetUIObjectOf(HWND::default(), &all.0, None)
    }
}

/// Files that somebody has copied or cut, here or in another program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paste {
    pub paths: Vec<PathBuf>,
    /// They are to be moved, and not copied.
    pub cut: bool,
    /// Which one it was, of all that were ever on the clipboard. 0 if it is not from there.
    stamp: u32,
}
fn format(name: PCWSTR) -> CLIPBOARD_FORMAT {
    // SAFETY: a text that lives forever.
    CLIPBOARD_FORMAT(unsafe { RegisterClipboardFormatW(name) } as u16)
}
fn form(f: CLIPBOARD_FORMAT) -> FORMATETC {
    FORMATETC { cfFormat: f.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
/// What is in there, if it is files. Also for what is let go over a window. The thread needs COM.
pub fn pasted_from(data: &IDataObject) -> Option<Paste> {
    let paths = mantel_kit::dropped::paths(data);
    // SAFETY: the memory is read only as far as it goes, and released once.
    let effect = unsafe {
        data.GetData(&form(format(CFSTR_PREFERREDDROPEFFECT))).ok().and_then(|mut m| {
            let h = m.u.hGlobal;
            let p = if GlobalSize(h) >= 4 { GlobalLock(h) as *const u32 } else { std::ptr::null() };
            let v = (!p.is_null()).then(|| p.read_unaligned());
            if v.is_some() {
                let _ = GlobalUnlock(h);
            }
            ReleaseStgMedium(&mut m);
            v
        })
    };
    // Without a word about it nothing is taken away from anybody.
    let cut = effect.is_some_and(|e| e & DROPEFFECT_MOVE.0 != 0 && e & DROPEFFECT_COPY.0 == 0);
    (!paths.is_empty()).then_some(Paste { paths, cut, stamp: 0 })
}
fn with_ole<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: undone below on the same thread, after everything that came from it is gone.
    unsafe {
        OleInitialize(None)?;
        let r = f();
        OleUninitialize();
        r
    }
}
fn clipboard() -> Result<IDataObject> {
    let mut tries = 0;
    loop {
        // Another program may have it open for a moment.
        // SAFETY: a plain question.
        match unsafe { OleGetClipboard() } {
            Err(e) if e.code() == CLIPBRD_E_CANT_OPEN && tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            r => return r,
        }
    }
}
fn stamp() -> u32 {
    // SAFETY: a plain question.
    unsafe { GetClipboardSequenceNumber() }
}
/// What pasting would do now. Not for every painting: the program that has copied it may have to be asked.
pub fn pasted() -> Option<Paste> {
    with_ole(|| {
        let at = stamp();
        let p = pasted_from(&clipboard()?);
        // Changed in between, so it is not known what belongs together.
        Ok(p.filter(|_| at == stamp()).map(|p| Paste { stamp: at, ..p }))
    })
    .ok()
    .flatten()
}
/// Files for a move by whoever pastes them. Until then nothing happens to them.
pub fn put_cut(window: Handle, paths: &[PathBuf]) -> std::result::Result<(), String> {
    let forms: [(_, &[u8]); 2] = [(CF_HDROP, &kit::dropped(paths)), (format(CFSTR_PREFERREDDROPEFFECT), &DROPEFFECT_MOVE.0.to_le_bytes())];
    kit::put_all(window, &forms).map_err(|e| e.message())
}
/// Tells whoever has cut them, or pulled them out, that it is over and that nothing is left to be done. It does not say "move": the shell's
/// own objects take that for "delete what is at the old place now".
pub fn tell_moved(data: &IDataObject) {
    for name in [CFSTR_PERFORMEDDROPEFFECT, CFSTR_PASTESUCCEEDED] {
        let Ok(h) = kit::global(&DROPEFFECT_NONE.0.to_le_bytes()) else { return };
        // SAFETY: the memory belongs to the other side once it has taken it, and otherwise still to us.
        unsafe {
            if data.SetData(&form(format(name)), &STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, ..Default::default() }, true).is_err() {
                let _ = GlobalFree(Some(h));
            }
        }
    }
}
/// After something that was cut has been moved, all of it: its source is told, and it is taken off the clipboard, since it cannot be pasted
/// again. If there is something else on it by now, or one of them is still where it was, nothing happens. Says whether it was taken off.
pub fn cut_is_done(window: Handle, paste: &Paste) -> bool {
    if !paste.cut || paste.stamp == 0 || stamp() != paste.stamp || paste.paths.iter().any(|p| !matches!(exact::look(p), Ok(None))) {
        return false;
    }
    let _ = with_ole(|| {
        tell_moved(&clipboard()?);
        Ok(())
    });
    // SAFETY: open, and only if nobody was faster.
    kit::with_clipboard(window, || if stamp() == paste.stamp { unsafe { EmptyClipboard() }.map(|()| true) } else { Ok(false) }).unwrap_or(false)
}

/// `/select,` shows it among its neighbours. A quote cannot be in a path.
fn explorer(line: OsString) -> io::Result<()> {
    Command::new("explorer.exe").raw_arg(line).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}
fn quoted(before: &str, path: &Path) -> OsString {
    let mut line = OsString::from(before);
    line.push("\"");
    line.push(path);
    line.push("\"");
    line
}
fn terminal(folder: &Path) -> io::Result<()> {
    // The folder is never part of the line: a semicolon in its name would begin a second command there.
    let new = Command::new("wt.exe").args(["-d", "."]).current_dir(folder).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn();
    new.map(drop).or_else(|_| powershell(folder).map_err(io::Error::from))
}
/// Not with [`Command`]: that hands on our own input, which is at its end, and the window would close at once.
fn powershell(folder: &Path) -> Result<()> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let program = HSTRING::from(format!(r"{windows}\System32\WindowsPowerShell\v1.0\powershell.exe"));
    let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut p = PROCESS_INFORMATION::default();
    // SAFETY: the texts and structures live through the call, and both handles are ours to close.
    unsafe {
        CreateProcessW(&program, None, None, None, false, CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB, None, &HSTRING::from(folder), &start, &mut p)?;
        let _ = CloseHandle(p.hThread);
        CloseHandle(p.hProcess)
    }
}

/// The real computer.
pub struct Real {
    shared: Arc<Shared>,
    me: Weak<Real>,
}
impl Real {
    pub fn new(shared: Arc<Shared>) -> Arc<Real> {
        Arc::new_cyclic(|me| Real { shared, me: me.clone() })
    }
}
impl Hands for Real {
    fn open(&self, window: Handle, files: Vec<PathBuf>, tell: Tell) {
        allow();
        // SAFETY: a window that is gone has a nearest screen, too.
        let screen = unsafe { MonitorFromWindow(window.hwnd(), MONITOR_DEFAULTTONEAREST) }.0 as usize as u64;
        away(move || {
            if let [one] = &files[..] {
                if let Some(folder) = leads(one) {
                    return tell.go(folder);
                }
            }
            if let Err(e) = send(&order(screen, &files)) {
                tell.trouble(format!("{} could not be opened: {e}", named(&files)));
            }
        });
    }
    fn copy(&self, window: Handle, paths: &[PathBuf]) -> std::result::Result<(), String> {
        kit::put(window, CF_HDROP, &kit::dropped(paths)).map_err(|e| e.message())
    }
    fn cut(&self, window: Handle, paths: &[PathBuf]) -> std::result::Result<(), String> {
        put_cut(window, paths)
    }
    fn pastes(&self) -> bool {
        // SAFETY: a plain question.
        unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32) }.is_ok()
    }
    fn pasted(&self) -> Option<Paste> {
        pasted()
    }
    fn cut_done(&self, window: Handle, paste: &Paste) {
        // Whoever has cut them is told, and may take its time to hear it.
        let paste = paste.clone();
        away(move || {
            if cut_is_done(window, &paste) {
                window.repaint();
            }
        });
    }
    fn forget(&self, window: Handle, turn: u32) {
        // SAFETY: open, and only if it is still ours.
        let _ = kit::with_clipboard(window, || if stamp() == turn { unsafe { EmptyClipboard() } } else { Ok(()) });
    }
    fn turn(&self) -> u32 {
        stamp()
    }
    fn copy_text(&self, window: Handle, text: &OsStr) -> std::result::Result<(), String> {
        let bytes: Vec<u8> = text.encode_wide().chain([0]).flat_map(u16::to_le_bytes).collect();
        kit::put(window, CF_UNICODETEXT, &bytes).map_err(|e| e.message())
    }
    fn show(&self, path: PathBuf, inside: bool, tell: Tell) {
        allow();
        away(move || {
            if let Err(e) = explorer(quoted(if inside { "" } else { "/select," }, &path)) {
                tell.trouble(format!("Explorer could not be started: {e}"));
            }
        });
    }
    fn terminal(&self, folder: PathBuf, tell: Tell) {
        allow();
        away(move || {
            if let Err(e) = terminal(&folder) {
                tell.trouble(format!("The terminal could not be started: {e}"));
            }
        });
    }
    fn phone_takes(&self, files: usize) -> bool {
        self.shared.phone.takes(files)
    }
    fn to_phone(&self, files: Vec<PathBuf>, tell: Tell) {
        self.shared.phone.send(&files, move |o| {
            if let Outcome::Denied { message } | Outcome::Failed { message, .. } | Outcome::Unavailable { message } | Outcome::Uncertain { message } = o {
                tell.trouble(format!("Not sent: {message}"));
            }
        });
    }
    /// Lasts until the person lets go. Whoever takes them may move them, which is all theirs to do: we delete nothing afterwards.
    fn drag(&self, window: Handle, folder: &Path, items: &[Item]) -> std::result::Result<(), String> {
        kit::drag(window.hwnd(), DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, || data(folder, items)).map_err(|e| e.message())
    }
    fn window(&self, place: Place) {
        if let Some(me) = self.me.upgrade() {
            window::open(&self.shared, me, place);
        }
    }
}

/// Writes down what it was told to do, for tests and pictures.
#[derive(Default)]
pub struct Told(std::sync::Mutex<Vec<String>>, std::sync::Mutex<(u32, Option<Paste>)>, std::sync::atomic::AtomicBool);
impl Told {
    /// A phone comes or goes.
    pub fn phone(&self, there: bool) {
        self.2.store(there, std::sync::atomic::Ordering::Relaxed);
    }
    /// Something is on the clipboard, or nothing that is a file.
    pub fn board(&self, paths: &[&str], cut: bool) {
        self.put((!paths.is_empty()).then(|| (paths.iter().map(PathBuf::from).collect(), cut)));
    }
    fn put(&self, new: Option<(Vec<PathBuf>, bool)>) {
        let mut b = lock(&self.1);
        b.0 += 1;
        b.1 = new.map(|(paths, cut)| Paste { paths, cut, stamp: b.0 });
    }
    pub fn all(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.0))
    }
    fn say(&self, what: &str, of: &[PathBuf]) {
        let of: Vec<_> = of.iter().map(|p| p.to_string_lossy()).collect();
        lock(&self.0).push(format!("{what} {}", of.join(" | ")));
    }
}
impl Hands for Told {
    fn open(&self, _: Handle, files: Vec<PathBuf>, tell: Tell) {
        self.say("open", &files);
        if let Some(to) = files[0].to_str().and_then(|p| p.strip_suffix(".lnk")) {
            tell.go(to.into());
        }
    }
    fn copy(&self, _: Handle, paths: &[PathBuf]) -> std::result::Result<(), String> {
        self.say("copy", paths);
        self.put(Some((paths.to_vec(), false)));
        Ok(())
    }
    fn cut(&self, _: Handle, paths: &[PathBuf]) -> std::result::Result<(), String> {
        self.say("cut", paths);
        self.put(Some((paths.to_vec(), true)));
        Ok(())
    }
    fn pastes(&self) -> bool {
        lock(&self.1).1.is_some()
    }
    fn pasted(&self) -> Option<Paste> {
        lock(&self.1).1.clone()
    }
    fn cut_done(&self, _: Handle, paste: &Paste) {
        self.say("cut done", &paste.paths);
        self.put(None);
    }
    fn forget(&self, _: Handle, turn: u32) {
        if lock(&self.1).0 == turn {
            self.put(None);
        }
    }
    fn turn(&self) -> u32 {
        lock(&self.1).0
    }
    fn copy_text(&self, _: Handle, text: &OsStr) -> std::result::Result<(), String> {
        self.say("text", &[text.into()]);
        self.put(None);
        Ok(())
    }
    fn show(&self, path: PathBuf, inside: bool, _: Tell) {
        self.say(if inside { "explorer in" } else { "explorer at" }, &[path]);
    }
    fn terminal(&self, folder: PathBuf, _: Tell) {
        self.say("terminal", &[folder]);
    }
    fn phone_takes(&self, files: usize) -> bool {
        files <= mantel_protocol::phone::MOST && self.2.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn to_phone(&self, files: Vec<PathBuf>, _: Tell) {
        self.say("to phone", &files);
    }
    fn drag(&self, _: Handle, folder: &Path, items: &[Item]) -> std::result::Result<(), String> {
        self.say("drag", &items.iter().map(|i| folder.join(&i.name)).collect::<Vec<_>>());
        Ok(())
    }
    fn window(&self, place: Place) {
        self.say("window", &[if let Place::Folder(p) = place { p } else { "start".into() }]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::item;
    use windows::Win32::System::Memory::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mantel-files-window-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_helper_reads_whole_paths_only() {
        let all: Vec<PathBuf> = [r"C:\made up\one.txt", r"\\server\share\zw\u{f6}lf; two.txt"].iter().map(PathBuf::from).collect();
        let bytes = order(7, &all);
        assert_eq!(orders(&bytes), Some((7, all.clone())));
        // Cut off in the middle of the second one.
        assert_eq!(orders(&bytes[..bytes.len() - 6]), Some((7, all[..1].to_vec())));
        assert_eq!(orders(&order(7, &["one.txt".into()])), Some((7, vec![])), "from where?");
        assert_eq!(orders(&[1, 2, 3]), None);
        // Nothing to do, and nothing happens.
        helper(&[][..]);
        helper(&order(0, &[])[..]);
    }
    #[test]
    fn files_pulled_out_are_the_files_themselves() {
        let folder = scratch("out");
        let items = [item("one.png", 1, 1), item(r"inner\", 0, 1), item("zw\u{f6}lf.txt", 1, 1)];
        std::fs::write(folder.join(&items[0].name), "x").unwrap();
        std::fs::create_dir_all(folder.join(&items[1].name)).unwrap();
        std::fs::write(folder.join(&items[2].name), "x").unwrap();
        // SAFETY: what is read comes from Windows with its length.
        let got: Vec<PathBuf> = unsafe {
            OleInitialize(None).unwrap();
            // One that is nowhere is handed over as well, so nobody has looked for it.
            assert!(data(Path::new(r"C:\-\nowhere"), &[item("gone.txt", 1, 1)]).is_ok());
            let d = data(&folder, &items).unwrap();
            let f = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let mut m = d.GetData(&f).unwrap();
            let read = |h: HDROP| {
                (0..DragQueryFileW(h, u32::MAX, None))
                    .map(|i| {
                        let mut b = [0; 600];
                        let n = DragQueryFileW(h, i, Some(&mut b));
                        PathBuf::from(OsString::from_wide(&b[..n as usize]))
                    })
                    .collect::<Vec<_>>()
            };
            let got = read(HDROP(m.u.hGlobal.0));
            ReleaseStgMedium(&mut m);
            // What is put on the clipboard is read by the same function.
            let bytes = kit::dropped(&got);
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h) as *mut u8, bytes.len());
            let _ = GlobalUnlock(h);
            assert_eq!(read(HDROP(h.0)), got);
            let _ = GlobalFree(Some(h));
            got
        };
        let long = |p: PathBuf| std::fs::canonicalize(p).unwrap();
        assert_eq!(got.into_iter().map(long).collect::<Vec<_>>(), items.iter().map(|i| long(folder.join(&i.name))).collect::<Vec<_>>());
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_file_without_an_ending_is_not_taken_for_a_program() {
        let folder = scratch("plain");
        let (plain, bat) = (folder.join("plain"), folder.join("plain.bat"));
        std::fs::write(&bat, "").unwrap();
        let _com = Com::new();
        assert!(Ids::of(&plain, None).is_err(), "there is only the program");
        std::fs::write(&plain, "x").unwrap();
        let ids = Ids::of(&plain, None).unwrap();
        let mut b = [0; 260];
        // SAFETY: room for as much as it writes.
        assert!(unsafe { SHGetPathFromIDListW(ids.0[0], &mut b) }.as_bool());
        let end = b.iter().position(|c| *c == 0).unwrap();
        assert_eq!(Path::new(&OsString::from_wide(&b[..end])).file_name(), Some(OsStr::new("plain")));
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_shortcut_to_a_folder_leads_there() {
        let folder = scratch("link");
        std::fs::create_dir_all(folder.join("harbour")).unwrap();
        std::fs::write(folder.join("boat.txt"), "x").unwrap();
        let make = |to: &str| {
            let at = folder.join(format!("{to}.lnk"));
            let _com = Com::new();
            // SAFETY: the texts live through the calls.
            unsafe {
                let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                l.SetPath(&HSTRING::from(folder.join(to).as_path())).unwrap();
                l.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(at.as_path()), true).unwrap();
            }
            at
        };
        let (one, two) = (make("harbour"), make("boat.txt"));
        let same = |p: &Path| std::fs::canonicalize(p).unwrap();
        assert_eq!(leads(&one).map(|p| same(&p)), Some(same(&folder.join("harbour"))));
        assert_eq!(leads(&two), None);
        std::fs::remove_dir(folder.join("harbour")).unwrap();
        assert_eq!(leads(&one), None, "it is not there any more");
        assert_eq!((leads(&folder.join("boat.txt")), leads(&folder.join("none.lnk"))), (None, None));
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn explorer_gets_the_path_as_one() {
        assert_eq!(quoted("/select,", Path::new(r"C:\a, b\c d.txt")), OsString::from(r#"/select,"C:\a, b\c d.txt""#));
    }
}
