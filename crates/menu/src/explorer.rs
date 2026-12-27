//! A view of files in Explorer, or the desktop, reached from outside with what the shell offers to other programs: its windows
//! ([`IShellWindows`]), the view in them ([`IFolderView2`]) and UI Automation for what lies under the pointer. Nothing of ours is ever
//! in the process of Explorer. All of this may block while Explorer is busy, so it is done on threads that nobody waits for.
use crate::order::Own;
use crate::ours::{self, Looks, DESK_LOOKS, FLAGS, LOOKS, SORTS};
use crate::pidl::{from_hex, name, to_hex, Pidl, What};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::Marshal::{CoMarshalInterface, CoUnmarshalInterface};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{ReleaseStgMedium, SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetUBound};
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where a menu was asked for, and what can be done there that needs more than the names of the things. Another program that shows files
/// brings its own. Called on threads that have COM and nothing else to do.
pub trait Place: Send + Sync {
    /// The window that gets the keyboard back.
    fn window(&self) -> HWND {
        HWND::default()
    }
    /// How it looks, if that can be changed.
    fn looks(&self) -> Option<Looks> {
        None
    }
    /// For handlers of menus that ask where they are: an [`IShellView`] as COM writes it for another process.
    fn site(&self) -> Option<String> {
        None
    }
    /// Do one of the things that every folder knows, by its verb. False: somebody else has to.
    fn verb(&self, _verb: &str, _what: &What) -> bool {
        false
    }
    /// Whether [`Place::rename`] does something.
    fn renames(&self) -> bool {
        false
    }
    /// Let the person write the name of one of its things, or of several that are chosen.
    fn rename(&self, _items: &[Pidl]) -> bool {
        false
    }
    fn own(&self, _own: &Own) -> bool {
        false
    }
    /// The menu of Windows for what is chosen, at a point of the screen.
    fn windows_menu(&self, _at: Option<(i32, i32)>) -> bool {
        false
    }
    /// Whether [`Place::windows_menu`] does something.
    fn has_windows_menu(&self) -> bool {
        false
    }
}
/// Files without a window around them.
pub struct Nowhere;
impl Place for Nowhere {}

pub(crate) use class_name as class_of;
pub fn class_name(w: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: the text fits or is cut.
    let n = unsafe { GetClassNameW(w, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn above(w: HWND) -> Option<HWND> {
    // SAFETY: no pointers.
    unsafe { GetAncestor(w, GA_PARENT) }.0.ne(&std::ptr::null_mut()).then(|| unsafe { GetAncestor(w, GA_PARENT) })
}
fn process_of(w: HWND) -> u32 {
    let mut p = 0;
    // SAFETY: the number lives through the call.
    unsafe { GetWindowThreadProcessId(w, Some(&mut p)) };
    p
}

/// The windows of a file view, by what Windows calls them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Files {
    /// What has the items on it.
    pub list: isize,
    /// SHELLDLL_DefView around it.
    pub view: isize,
    /// The window of Explorer, or the desktop.
    pub root: isize,
    pub desktop: bool,
}
impl Files {
    pub fn list(&self) -> HWND {
        HWND(self.list as _)
    }
    pub fn root(&self) -> HWND {
        HWND(self.root as _)
    }
}
/// Whether a window is the one with the files in a window of Explorer. The same view in a dialog of another program is not: that
/// belongs to that program. Neither are the tree at the side, the address bar and everything else. Quick, for use in a hook.
pub fn files_in(list: HWND) -> Option<Files> {
    if !matches!(class_of(list).as_str(), "DirectUIHWND" | "SysListView32") {
        return None;
    }
    let view = above(list).filter(|v| class_of(*v) == "SHELLDLL_DefView")?;
    // SAFETY: no pointers.
    let root = unsafe { GetAncestor(view, GA_ROOT) };
    let desktop = match class_of(root).as_str() {
        "CabinetWClass" | "ExploreWClass" => false,
        "Progman" | "WorkerW" => true,
        _ => return None,
    };
    of_explorer(process_of(root)).then_some(Files { list: list.0 as _, view: view.0 as _, root: root.0 as _, desktop })
}
/// The process of a window that is one of Explorer's own, with files in it.
pub(crate) fn explorer_of(root: HWND) -> Option<u32> {
    matches!(class_of(root).as_str(), "CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW").then(|| process_of(root)).filter(|p| of_explorer(*p))
}
/// Whether a process is Explorer itself. Remembered for the last one, as there is nearly always only one.
fn of_explorer(process: u32) -> bool {
    thread_local!(static LAST: RefCell<(u32, bool)> = const { RefCell::new((0, false)) });
    if let Some(known) = LAST.with_borrow(|l| (l.0 == process && process != 0).then_some(l.1)) {
        return known;
    }
    let is = image_of(process).is_some_and(|p| {
        let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        p.eq_ignore_ascii_case(&format!(r"{windows}\explorer.exe")) || lab().is_some_and(|l| p.eq_ignore_ascii_case(&l))
    });
    LAST.set((process, is));
    is
}
/// Tests show the same view in a program of their own.
fn lab() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("MANTEL_MENU_LAB").ok()
    } else {
        None
    }
}
fn image_of(process: u32) -> Option<String> {
    // SAFETY: the handle is closed again, and the text stays within its room.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// The files that have the keyboard now, unless a name is being written.
pub fn files_with_focus() -> Option<Files> {
    // SAFETY: the structure knows its size.
    unsafe {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(GetForegroundWindow(), None), &mut i).ok()?;
        (i.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) == 0).then(|| files_in(i.hwndFocus))?
    }
}

/// Of a thread that uses COM freely.
pub(crate) struct Apart;
impl Apart {
    pub(crate) fn new() -> Apart {
        // SAFETY: taken back by the drop.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE) };
        Apart
    }
}
impl Drop for Apart {
    fn drop(&mut self) {
        // SAFETY: the other half of `new`.
        unsafe { CoUninitialize() }
    }
}
/// Something that may take its time, on a thread of its own.
pub(crate) fn away(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _apart = Apart::new();
        f()
    });
}

/// What lies under a point.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Item(i32),
    Back,
}

/// A view of Explorer. Made on a thread with [`Apart`], and only used on such.
pub struct View {
    pub files: Files,
    view: IShellView,
    folder: IFolderView2,
    home: Pidl,
}
// SAFETY: these are proxies of the multithreaded apartment, which every thread in it may use.
unsafe impl Send for View {}
unsafe impl Sync for View {}

impl View {
    pub fn find(files: Files) -> Option<View> {
        #[cfg(debug_assertions)]
        if let Ok(hex) = std::env::var("MANTEL_MENU_LAB_VIEW") {
            return Self::new(files, unwrap_view(&hex)?);
        }
        // SAFETY: calls into the shell with everything alive.
        unsafe {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
            let view_of = |d: IDispatch| -> Result<IShellView> { d.cast::<IServiceProvider>()?.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)?.QueryActiveShellView() };
            if files.desktop {
                let (mut h, here) = (0, VARIANT::from(CSIDL_DESKTOP as i32));
                let d = all.FindWindowSW(&here, &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?;
                return Self::new(files, view_of(d).ok()?);
            }
            // Each tab is in the list with the window it is in, so that comes first and only then the view itself.
            for i in 0..all.Count().ok()? {
                let Ok(d) = all.Item(&VARIANT::from(i)) else { continue };
                if d.cast::<IWebBrowser2>().and_then(|b| b.HWND()).is_ok_and(|h| h.0 as isize == files.root) {
                    if let Some(v) = view_of(d).ok().filter(|v| v.GetWindow().is_ok_and(|w| w.0 as isize == files.view)) {
                        return Self::new(files, v);
                    }
                }
            }
            None
        }
    }
    /// `None` if this folder is left to Windows: only folders on a disk and the desktop are ours. Search results, libraries, zip
    /// folders and places such as "This PC" have entries that only their own window can carry out.
    pub fn new(files: Files, view: IShellView) -> Option<View> {
        // SAFETY: as above.
        unsafe {
            let folder: IFolderView2 = view.cast().ok()?;
            let item: IShellItem = folder.GetFolder().ok()?;
            let home = Pidl::of(&item)?;
            // For zip files the answer is not S_OK, as not all bits are there.
            let has = |bits: SFGAO_FLAGS| item.GetAttributes(bits).unwrap_or_default() & bits;
            let on_disk = has(SFGAO_FILESYSTEM | SFGAO_FOLDER | SFGAO_STREAM) == SFGAO_FILESYSTEM | SFGAO_FOLDER;
            (on_disk || (files.desktop && home.is_desktop())).then_some(View { files, view, folder, home })
        }
    }
    /// The window may show another folder by now.
    pub fn still_there(&self) -> bool {
        // SAFETY: as above.
        unsafe { IsWindow(Some(HWND(self.files.view as _))).as_bool() && self.view.GetWindow().is_ok_and(|w| w.0 as isize == self.files.view) }
    }
    pub fn home(&self) -> &Pidl {
        &self.home
    }

    /// `None`: a heading, a scroll bar, or something we do not know.
    pub fn hit(&self, a: &IUIAutomation, (x, y): (i32, i32)) -> Option<Hit> {
        // SAFETY: as above.
        unsafe {
            let mut e = a.ElementFromPoint(POINT { x, y }).ok()?;
            let walk = a.ControlViewWalker().ok()?;
            for _ in 0..6 {
                let kind = e.CurrentControlType().ok()?;
                if kind == UIA_ListItemControlTypeId {
                    let i = self.index(&e)?;
                    // The number is only worth something if the name says the same.
                    let item: IShellItem = self.folder.GetItem(i).ok()?;
                    return (name(&item, SIGDN_NORMALDISPLAY)? == e.CurrentName().ok()?.to_string()).then_some(Hit::Item(i));
                }
                if kind == UIA_ListControlTypeId {
                    return Some(Hit::Back);
                }
                if ![UIA_TextControlTypeId, UIA_EditControlTypeId, UIA_ImageControlTypeId, UIA_CheckBoxControlTypeId].contains(&kind) {
                    return None;
                }
                e = walk.GetParentElement(&e).ok()?;
            }
            None
        }
    }
    /// The view of folders numbers its items in the id, the older list of the desktop in the last part of what tells elements apart.
    unsafe fn index(&self, e: &IUIAutomationElement) -> Option<i32> {
        // SAFETY: the array is ours to free, and is read within its bounds.
        unsafe {
            if let Ok(i) = e.CurrentAutomationId().ok()?.to_string().parse() {
                return Some(i);
            }
            let ids = e.GetRuntimeId().ok()?;
            let part = |i: i32| {
                let mut v = 0i32;
                SafeArrayGetElement(ids, &i, (&raw mut v).cast()).ok().map(|_| v)
            };
            let found = SafeArrayGetUBound(ids, 1).ok().filter(|n| *n == 3).and_then(|n| part(n)).filter(|_| part(1) == Some(self.files.list as i32));
            let _ = SafeArrayDestroy(ids);
            found
        }
    }
    /// Choose as Explorer does for a right click: something chosen already keeps what is chosen with it.
    pub fn choose(&self, hit: &Hit) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            match hit {
                Hit::Back => self.view.SelectItem(std::ptr::null(), SVSI_DESELECTOTHERS.0 as u32),
                Hit::Item(i) => {
                    let id = self.folder.Item(*i)?;
                    let on = self.folder.GetSelectionState(id);
                    CoTaskMemFree(Some(id as _));
                    if on.is_ok_and(|s| s & SVSI_SELECT.0 as u32 != 0) {
                        return Ok(());
                    }
                    self.folder.SelectItem(*i, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0) as u32)
                }
            }
        }
    }
    /// What is chosen now. `None` if that cannot be found out, or is too much.
    pub fn what(&self) -> Option<What> {
        // SAFETY: the memory is read within its size and given back.
        unsafe {
            if self.folder.ItemCount(SVGIO_SELECTION).ok()? == 0 {
                return Some(What::background(self.home.clone()));
            }
            let data: IDataObject = self.view.GetItemObject(SVGIO_SELECTION).ok()?;
            let format = FORMATETC { cfFormat: RegisterClipboardFormatW(CFSTR_SHELLIDLIST) as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let mut m = data.GetData(&format).ok()?;
            let h = m.u.hGlobal;
            let p = GlobalLock(h) as *const u8;
            let what = (!p.is_null() && GlobalSize(h) <= 4 << 20).then(|| What::read_array(std::slice::from_raw_parts(p, GlobalSize(h)))).flatten();
            if !p.is_null() {
                let _ = GlobalUnlock(h);
            }
            ReleaseStgMedium(&mut m);
            what.filter(|w| !w.items.is_empty())
        }
    }
    /// Whether what is chosen is what was clicked on.
    pub fn is_for(&self, hit: &Hit, what: &What) -> bool {
        let Hit::Item(i) = hit else { return what.items.is_empty() };
        // SAFETY: the list from the view is given back, and the others live through the call.
        unsafe {
            let Ok(p) = self.folder.Item(*i) else { return false };
            let one = Pidl::from_ptr(p);
            CoTaskMemFree(Some(p as _));
            // The same thing can be written down in more than one way.
            let same = |a: &Pidl, b: &Pidl| a == b || ILIsEqual(what.folder.join(a).ptr(), what.folder.join(b).ptr()).as_bool();
            one.is_some_and(|o| what.items.iter().any(|w| same(w, &o)))
        }
    }
    /// Where a menu goes that was asked for with a key: at what is chosen, or else at the corner of the files.
    pub fn focused(&self) -> Option<(i32, i32)> {
        // SAFETY: the list from the view is given back, and the rest are numbers.
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(self.files.list(), &mut r).ok()?;
            let mut p = POINT { x: 8, y: 8 };
            if self.folder.ItemCount(SVGIO_SELECTION).ok()? > 0 {
                if let Ok(id) = self.folder.GetFocusedItem().and_then(|i| self.folder.Item(i)) {
                    if let Ok(q) = self.folder.GetItemPosition(id) {
                        p = POINT { x: q.x + 24, y: q.y + 16 };
                    }
                    CoTaskMemFree(Some(id as _));
                }
            }
            let _ = ClientToScreen(self.files.list(), &mut p);
            Some((p.x.clamp(r.left, r.right - 1), p.y.clamp(r.top, r.bottom - 1)))
        }
    }
    fn rename_all(&self) -> Result<()> {
        // SAFETY: the list from the view is given back.
        unsafe {
            let on = |i: i32| -> Result<bool> {
                let id = self.folder.Item(i)?;
                let s = self.folder.GetSelectionState(id);
                CoTaskMemFree(Some(id as _));
                Ok(s? & SVSI_SELECT.0 as u32 != 0)
            };
            // The one with the focus, if it is one of them.
            let i = self.folder.GetFocusedItem().ok().filter(|i| on(*i).unwrap_or(false)).map_or_else(|| self.folder.GetSelectedItem(-1), Ok)?;
            self.folder.SelectItem(i, (SVSI_EDIT.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0) as u32)
        }
    }
    fn dual(&self) -> Result<IShellFolderViewDual> {
        // SAFETY: as above.
        unsafe { self.view.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast() }
    }
    fn sorted(&self) -> Option<(usize, bool)> {
        let mut by = [SORTCOLUMN::default()];
        // SAFETY: as above.
        unsafe { self.folder.GetSortColumns(&mut by).ok()? };
        let i = SORTS.iter().position(|s| s.1 == by[0].propkey)?;
        Some((i, by[0].direction == SORT_DESCENDING))
    }
    fn sort(&self, i: usize, down: bool) -> Result<()> {
        let by = SORTCOLUMN { propkey: SORTS[i].1, direction: if down { SORT_DESCENDING } else { SORT_ASCENDING } };
        // SAFETY: as above.
        unsafe { self.folder.SetSortColumns(&[by]) }
    }
}
/// These are carried out by Explorer itself, with its undo and its windows.
const WITHIN: [&str; 7] = ["cut", "copy", "paste", "delete", "properties", "link", "pastelink"];
/// For the folder itself only these. The others would be done to the folder that is open.
const WITHIN_BACK: [&str; 3] = ["paste", "pastelink", "properties"];
fn by_window(verb: &str, what: &What) -> bool {
    if what.items.is_empty() {
        WITHIN_BACK.contains(&verb)
    } else {
        WITHIN.contains(&verb)
    }
}

impl Place for View {
    fn window(&self) -> HWND {
        self.files.root()
    }
    fn looks(&self) -> Option<Looks> {
        // SAFETY: as above.
        unsafe {
            let (mut mode, mut size) = (FOLDERVIEWMODE::default(), 0);
            let look = self.folder.GetViewModeAndIconSize(&mut mode, &mut size).ok().and_then(|_| {
                if self.files.desktop {
                    return DESK_LOOKS.iter().find(|l| l.1 == size).map(|l| l.0);
                }
                // Between two sizes the larger one counts.
                LOOKS.iter().rposition(|l| l.1 == mode && (mode != FVM_ICON || size <= l.2))
            });
            let flags = self.folder.GetCurrentFolderFlags().unwrap_or_default();
            Some(Looks { desktop: self.files.desktop, look, sort: self.sorted(), flags: FLAGS.map(|f| (flags & f.1 .0 as u32 != 0) != f.2) })
        }
    }
    fn site(&self) -> Option<String> {
        // SAFETY: the stream is read from its beginning, as far as it was written.
        unsafe {
            let s = SHCreateMemStream(None)?;
            CoMarshalInterface(&s, &IShellView::IID, &self.view, MSHCTX_LOCAL.0 as u32, None, MSHLFLAGS_NORMAL.0 as u32).ok()?;
            let mut n = 0u64;
            s.Seek(0, STREAM_SEEK_CUR, Some(&mut n)).ok()?;
            s.Seek(0, STREAM_SEEK_SET, None).ok()?;
            let mut b = vec![0u8; n as usize];
            let mut got = 0;
            s.Read(b.as_mut_ptr().cast(), n as u32, Some(&mut got)).ok().ok()?;
            (got as u64 == n).then(|| to_hex(&b))
        }
    }
    fn verb(&self, verb: &str, what: &What) -> bool {
        if !by_window(verb, what) {
            return false;
        }
        // SAFETY: as above.
        let done: Result<bool> = (|| unsafe {
            let d = self.dual()?;
            if what.items.is_empty() {
                let _ = d.Folder()?.cast::<Folder2>()?.Self_()?.InvokeVerb(&VARIANT::from(verb));
                return Ok(true);
            }
            // First the things, and then the question whether they are still the ones that the menu was for.
            let chosen: FolderItems3 = d.SelectedItems()?.cast()?;
            if self.what().as_ref() != Some(what) {
                return Ok(false);
            }
            // From here on it is Explorer's, whatever it answers: who says no to its question about deleting must not see the helper
            // delete it after all.
            let _ = chosen.InvokeVerbEx(&VARIANT::from(verb), &VARIANT::default());
            Ok(true)
        })();
        done.unwrap_or(false)
    }
    fn renames(&self) -> bool {
        true
    }
    fn rename(&self, items: &[Pidl]) -> bool {
        let [item] = items else {
            // All of them stay chosen, and Explorer gives them the same name with numbers.
            return self.what().is_some_and(|w| !items.is_empty() && w.items == items) && self.rename_all().is_ok();
        };
        // A view hears of something new only after about a second, and there is no way to tell it sooner.
        let until = Instant::now() + Duration::from_secs(4);
        let how = (SVSI_EDIT.0 | SVSI_DESELECTOTHERS.0 | SVSI_FOCUSED.0 | SVSI_ENSUREVISIBLE.0) as u32;
        loop {
            // SAFETY: as above.
            let there = unsafe { self.folder.GetSelectionState(item.ptr()) };
            if there.is_ok() && unsafe { self.view.SelectItem(item.ptr(), how) }.is_ok() {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    fn own(&self, own: &Own) -> bool {
        // SAFETY: as above.
        let done: Result<()> = (|| unsafe {
            match own {
                Own::Refresh => self.view.Refresh(),
                Own::Look(i) => {
                    let (_, mode, size) = LOOKS[*i];
                    let desk = DESK_LOOKS.iter().find(|d| d.0 == *i).filter(|_| self.files.desktop);
                    match desk {
                        Some(d) => self.folder.SetViewModeAndIconSize(FVM_ICON, d.1),
                        None => self.folder.SetViewModeAndIconSize(mode, size),
                    }
                }
                Own::Sort(i) => match self.sorted() {
                    // The one it is sorted by already, once more: the other way round.
                    Some((now, down)) if now == *i => self.sort(*i, !down),
                    // Names begin with A, and the newest and largest are wanted first.
                    _ => self.sort(*i, matches!(ours::SORTS[*i].0, "Date modified" | "Size")),
                },
                Own::Descending(down) => self.sorted().map_or(Ok(()), |(i, _)| self.sort(i, *down)),
                Own::Flag(i) => {
                    let bit = FLAGS[*i].1 .0 as u32;
                    self.folder.SetCurrentFolderFlags(bit, !self.folder.GetCurrentFolderFlags()? & bit)
                }
                _ => Err(E_NOTIMPL.into()),
            }
        })();
        done.is_ok()
    }
    fn windows_menu(&self, at: Option<(i32, i32)>) -> bool {
        windows_menu(self.files.list(), at)
    }
    fn has_windows_menu(&self) -> bool {
        true
    }
}
/// A view that COM has written for another process.
pub fn unwrap_view(hex: &str) -> Option<IShellView> {
    // SAFETY: a stream over a copy.
    unsafe { CoUnmarshalInterface(&SHCreateMemStream(Some(&from_hex(hex)?))?).ok() }
}
/// Ask a window of files for the menu of Windows, in the way the key for the menu does.
pub fn windows_menu(list: HWND, at: Option<(i32, i32)>) -> bool {
    // Minus one on both sides: at what is chosen.
    let at = at.map_or(-1, |(x, y)| ((y as i16 as u16 as u32) << 16 | x as i16 as u16 as u32) as i32 as isize);
    // SAFETY: a message with numbers in it.
    unsafe { PostMessageW(Some(list), WM_CONTEXTMENU, WPARAM(list.0 as usize), LPARAM(at)) }.is_ok()
}
/// Whether a program has a menu open that is not ours.
pub fn has_menu(of: HWND) -> bool {
    // SAFETY: the structure knows its size.
    unsafe {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(of, None), &mut i).is_ok() && i.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0
    }
}
pub(crate) fn automation() -> Option<IUIAutomation> {
    // SAFETY: an ordinary object.
    let a: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
    if let Ok(b) = a.cast::<IUIAutomation2>() {
        // It is asked while somebody waits for a menu.
        // SAFETY: numbers.
        unsafe {
            let _ = b.SetConnectionTimeout(1000);
            let _ = b.SetTransactionTimeout(1000);
        }
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_folder_itself_is_never_deleted_by_its_window() {
        let back = What::background(Pidl::desktop());
        let one = What { items: vec![Pidl::desktop()], ..back.clone() };
        for verb in ["cut", "copy", "delete", "link"] {
            assert!(!by_window(verb, &back) && by_window(verb, &one), "{verb}");
        }
        assert!(by_window("paste", &back) && by_window("properties", &back) && !by_window("rename", &one));
    }
}
