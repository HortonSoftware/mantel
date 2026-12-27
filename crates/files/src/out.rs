//! What leaves the window: files that are opened, copied or pulled out, and the programs of Windows that show a folder.
//!
//! Core ends everything in our job together with us, and a program that was opened for the person has to stay. `ShellExecuteEx` cannot be told
//! to start something outside of a job. So this program starts itself once more outside of it, and that one asks Windows and goes.
use crate::lock;
use crate::page::{Hands, Tell};
use crate::path::ending;
use crate::seen::Place;
use crate::window::{self, Shared};
use mantel_kit::window::Handle;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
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
        for p in paths {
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

/// The files the way Explorer copies them: a header, then the paths, each with a zero, then one more.
pub fn dropped(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = vec![];
    // Where the paths begin, a point that says nothing here, inside of a window: no, and letters of two bytes.
    for v in [size_of::<DROPFILES>() as u32, 0, 0, 0, 1] {
        out.extend(v.to_le_bytes());
    }
    for p in paths {
        out.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    out.extend([0, 0]);
    out
}
fn put(owner: Handle, format: CLIPBOARD_FORMAT, bytes: &[u8]) -> Result<()> {
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        // Another program may have it open for a moment.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner.hwnd())) {
            tries += 1;
            if tries == 10 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let done = EmptyClipboard().and_then(|()| {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(h) as *mut u8;
            if to.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(format.0 as u32, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
                let _ = GlobalFree(Some(h));
            })
        });
        CloseClipboard()?;
        done
    }
}

/// Things of one folder as Explorer would hand them over, with all the forms that programs ask for. Those that are gone are left out.
/// The thread needs COM.
pub fn data(folder: &Path, names: &[OsString]) -> Result<IDataObject> {
    struct Ids(Vec<*const ITEMIDLIST>);
    impl Drop for Ids {
        fn drop(&mut self) {
            // SAFETY: each was given to us and is freed once.
            self.0.iter().for_each(|p| unsafe { CoTaskMemFree(Some(*p as _)) });
        }
    }
    // SAFETY: the lists live until everything that is made from them has copies.
    unsafe {
        let mut own = Ids(vec![]);
        let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(folder), None, &mut id, 0, None)?;
        own.0.push(id);
        let from: IShellFolder = SHBindToObject(None, id, None)?;
        let mut all = Ids(vec![]);
        for n in names {
            let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
            if from.ParseDisplayName(HWND::default(), None, &HSTRING::from(n.as_os_str()), None, &mut id, std::ptr::null_mut()).is_ok() && !id.is_null() {
                all.0.push(id);
            }
        }
        if all.0.is_empty() {
            return Err(Error::from_hresult(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult()));
        }
        from.GetUIObjectOf(HWND::default(), &all.0, None)
    }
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
        put(window, CF_HDROP, &dropped(paths)).map_err(|e| e.message())
    }
    fn copy_text(&self, window: Handle, text: &OsStr) -> std::result::Result<(), String> {
        let bytes: Vec<u8> = text.encode_wide().chain([0]).flat_map(u16::to_le_bytes).collect();
        put(window, CF_UNICODETEXT, &bytes).map_err(|e| e.message())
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
    /// Lasts until the person lets go. A copy or a link, so whoever takes them cannot take them away.
    fn drag(&self, window: Handle, folder: &Path, names: &[OsString]) -> std::result::Result<(), String> {
        // SAFETY: the thread is the one of the window, and its loop goes on inside.
        let done = unsafe {
            OleInitialize(None).and_then(|()| {
                let done = data(folder, names).and_then(|d| SHDoDragDrop(Some(window.hwnd()), &d, None, DROPEFFECT_COPY | DROPEFFECT_LINK)).map(drop);
                OleUninitialize();
                done
            })
        };
        done.map_err(|e| e.message())
    }
    fn window(&self, place: Place) {
        if let Some(me) = self.me.upgrade() {
            window::open(&self.shared, me, place);
        }
    }
}

/// Writes down what it was told to do, for tests and pictures.
#[derive(Default)]
pub struct Told(std::sync::Mutex<Vec<String>>);
impl Told {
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
        Ok(())
    }
    fn copy_text(&self, _: Handle, text: &OsStr) -> std::result::Result<(), String> {
        self.say("text", &[text.into()]);
        Ok(())
    }
    fn show(&self, path: PathBuf, inside: bool, _: Tell) {
        self.say(if inside { "explorer in" } else { "explorer at" }, &[path]);
    }
    fn terminal(&self, folder: PathBuf, _: Tell) {
        self.say("terminal", &[folder]);
    }
    fn drag(&self, _: Handle, folder: &Path, names: &[OsString]) -> std::result::Result<(), String> {
        self.say("drag", &names.iter().map(|n| folder.join(n)).collect::<Vec<_>>());
        Ok(())
    }
    fn window(&self, place: Place) {
        self.say("window", &[if let Place::Folder(p) = place { p } else { "start".into() }]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let names: Vec<OsString> = ["one.png", "gone.png", "zw\u{f6}lf.txt"].iter().map(OsString::from).collect();
        std::fs::write(folder.join(&names[0]), "x").unwrap();
        std::fs::write(folder.join(&names[2]), "x").unwrap();
        // SAFETY: what is read comes from Windows with its length.
        let got: Vec<PathBuf> = unsafe {
            OleInitialize(None).unwrap();
            let d = data(&folder, &names).unwrap();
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
            let bytes = dropped(&got);
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h) as *mut u8, bytes.len());
            let _ = GlobalUnlock(h);
            assert_eq!(read(HDROP(h.0)), got);
            let _ = GlobalFree(Some(h));
            assert!(data(&folder, &names[1..2]).is_err());
            got
        };
        let long = |p: PathBuf| std::fs::canonicalize(p).unwrap();
        assert_eq!(got.into_iter().map(long).collect::<Vec<_>>(), [long(folder.join(&names[0])), long(folder.join(&names[2]))]);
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
