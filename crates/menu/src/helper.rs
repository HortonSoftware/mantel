//! The process that asks the menus of Windows. The entries come from programs that others wrote and that run in here: they may be slow,
//! hang or crash, and then it is only this one that does. It reads what is wanted from its input and answers on its output, line by line.
//! Once its input ends it goes too, but not before the windows that came out of an entry are closed.
use crate::draw;
use crate::entry::{Ask, Entry, Pixels, Say};
use crate::explorer::unwrap_view;
use crate::pidl::{Pidl, What};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::GetClipboardOwner;
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, SetDllDirectoryW};
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows::Win32::UI::Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODA_DRAWENTIRE, ODS_GRAYED, ODT_MENU};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The word that makes the program this one.
pub const WORD: &str = "--entries";
/// The names are letters of two bytes, and it need not be done before we go on. Missing in the crate.
const CMIC_MASK_UNICODE: u32 = 0x4000;
const CMIC_MASK_ASYNCOK: u32 = 0x10_0000;
const FIRST: u32 = 1;
const LAST: u32 = 0x7fff;
/// More than anybody would look through.
const MOST: i32 = 400;
/// How long something without a window may take after nobody is there any more to hear of it.
const STUCK: Duration = Duration::from_secs(600);
const WM_ASK: u32 = WM_APP + 1;

/// Answers handlers that ask where they are, with the view of Explorer if there is one.
#[implement(IServiceProvider)]
struct Site(Option<IShellView>);
impl IServiceProvider_Impl for Site_Impl {
    fn QueryService(&self, service: *const GUID, what: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        // SAFETY: the pointers are those of the caller, and are handed on as they are.
        unsafe {
            *out = std::ptr::null_mut();
            let p: IServiceProvider = self.0.as_ref().ok_or(E_NOTIMPL)?.cast()?;
            (Interface::vtable(&p).QueryService)(p.as_raw(), service, what, out).ok()
        }
    }
}
struct Node {
    menu: HMENU,
    index: u32,
    id: u32,
    sub: HMENU,
}
struct Open {
    menu: u64,
    from: IContextMenu,
    root: HMENU,
    nodes: Vec<Node>,
    /// Submenus that were filled.
    filled: HashSet<isize>,
    folder: Option<PathBuf>,
    background: bool,
}
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it is ours, and its submenus go with it.
        unsafe {
            let _ = IUnknown_SetSite(&self.from, None);
            let _ = DestroyMenu(self.root);
        }
    }
}

pub(crate) fn text_of(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

impl Open {
    fn new(menu: u64, what: &What, extended: bool, view: Option<IShellView>) -> Result<Open> {
        // SAFETY: calls into the shell with everything alive.
        unsafe {
            let folder: IShellFolder = if what.folder.is_desktop() { SHGetDesktopFolder()? } else { SHBindToObject(None, what.folder.ptr(), None)? };
            let from: IContextMenu = match made_up(what) {
                Some(m) => m,
                None if what.items.is_empty() => folder.CreateViewObject(HWND::default())?,
                None => {
                    let all: Vec<_> = what.items.iter().map(Pidl::ptr).collect();
                    folder.GetUIObjectOf(HWND::default(), &all, None)?
                }
            };
            let _ = IUnknown_SetSite(&from, &IServiceProvider::from(Site(view)));
            let open = Open { menu, from, root: CreatePopupMenu()?, nodes: vec![], filled: HashSet::new(), folder: what.folder.path(), background: what.items.is_empty() };
            let mut flags = CMF_NORMAL | CMF_EXPLORE;
            if !open.background {
                flags |= CMF_CANRENAME | CMF_ITEMMENU;
            }
            if extended {
                flags |= CMF_EXTENDEDVERBS;
            }
            open.from.QueryContextMenu(open.root, 0, FIRST, LAST, flags).ok()?;
            Ok(open)
        }
    }
    /// Menus are told that they are about to be seen, and many fill themselves only then.
    fn told(&mut self, sub: HMENU, index: u32) {
        if self.filled.insert(sub.0 as isize) {
            self.message(WM_INITMENUPOPUP, WPARAM(sub.0 as usize), LPARAM(index as isize));
        }
    }
    fn message(&self, m: u32, w: WPARAM, l: LPARAM) -> bool {
        // SAFETY: what `l` points to lives through the call.
        unsafe {
            if let Ok(c) = self.from.cast::<IContextMenu3>() {
                let mut r = LRESULT(0);
                return c.HandleMenuMsg2(m, w, l, Some(&mut r)).is_ok();
            }
            self.from.cast::<IContextMenu2>().is_ok_and(|c| c.HandleMenuMsg(m, w, l).is_ok())
        }
    }
    fn verb(&self, id: u32) -> String {
        if !(FIRST..=LAST).contains(&id) {
            return String::new();
        }
        let mut b = [0u16; 260];
        // SAFETY: the room is as large as is said, counted in letters.
        let r = unsafe { self.from.GetCommandString((id - FIRST) as usize, GCS_VERBW, None, PSTR(b.as_mut_ptr().cast()), 256) };
        if r.is_ok() {
            text_of(&b)
        } else {
            String::new()
        }
    }
    fn read(&mut self, menu: HMENU) -> Vec<Entry> {
        let mut out = vec![];
        let mut apart = false;
        // SAFETY: the structure knows its size, and the text its room.
        unsafe {
            for index in 0..GetMenuItemCount(Some(menu)).min(MOST) as u32 {
                let mut text = vec![0u16; 512];
                let mut i = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_BITMAP | MIIM_STRING | MIIM_DATA | MIIM_CHECKMARKS,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    cch: 511,
                    ..Default::default()
                };
                if GetMenuItemInfoW(menu, index, true, &mut i).is_err() {
                    continue;
                }
                if i.fType.contains(MFT_SEPARATOR) {
                    apart = true;
                    continue;
                }
                let own = i.fType.contains(MFT_OWNERDRAW);
                let off = i.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0;
                let verb = self.verb(i.wID);
                let mut e = Entry::titled(&text_of(&text));
                let mut words = !e.text.is_empty();
                if own && !words {
                    let said = spoken(i.dwItemData).filter(|s| !s.trim().is_empty());
                    words = said.is_some();
                    e = Entry::titled(&said.unwrap_or_else(|| verb.clone()));
                }
                let chosen = i.fState.contains(MFS_CHECKED);
                // What it paints is black on the grey of old menus. With its words it can be a line like all others.
                e.picture = match (own, words) {
                    (true, false) => self.painted(&i, off),
                    (true, true) if i.hbmpItem.0 as isize == -1 => None,
                    _ => self.picture(&i, off, chosen),
                };
                e.node = self.nodes.len() as u32;
                (e.verb, e.off, e.chosen) = (verb, off, chosen);
                (e.main, e.opens) = (i.fState.contains(MFS_DEFAULT), !i.hSubMenu.is_invalid());
                e.apart = std::mem::take(&mut apart);
                self.nodes.push(Node { menu, index, id: i.wID, sub: i.hSubMenu });
                out.push(e);
            }
        }
        out
    }
    fn picture(&self, i: &MENUITEMINFOW, off: bool, chosen: bool) -> Option<Pixels> {
        // Small numbers are the buttons of old windows, and -1 asks the handler to paint.
        match i.hbmpItem.0 as isize {
            -1 => return self.painted(i, off),
            1..=11 => return None,
            0 => {}
            _ => return draw::of_bitmap(i.hbmpItem),
        }
        let old = if chosen { i.hbmpChecked } else { i.hbmpUnchecked };
        (!old.is_invalid()).then(|| draw::of_bitmap(old)).flatten()
    }
    fn painted(&self, i: &MENUITEMINFOW, off: bool) -> Option<Pixels> {
        let mut m = MEASUREITEMSTRUCT { CtlType: ODT_MENU, itemID: i.wID, itemWidth: 16, itemHeight: 16, itemData: i.dwItemData, ..Default::default() };
        if !self.message(WM_MEASUREITEM, WPARAM(0), LPARAM(&raw mut m as isize)) {
            return None;
        }
        draw::painted(m.itemWidth as i32, m.itemHeight as i32, &mut |dc, r| {
            let mut d = DRAWITEMSTRUCT {
                CtlType: ODT_MENU,
                itemID: i.wID,
                itemAction: ODA_DRAWENTIRE,
                itemState: if off { ODS_GRAYED } else { Default::default() },
                hwndItem: HWND(self.root.0),
                hDC: dc,
                rcItem: r,
                itemData: i.dwItemData,
                ..Default::default()
            };
            self.message(WM_DRAWITEM, WPARAM(0), LPARAM(&raw mut d as isize));
        })
    }
    fn under(&mut self, node: u32) -> Option<Vec<Entry>> {
        let n = self.nodes.get(node as usize).filter(|n| !n.sub.is_invalid())?;
        let (sub, index) = (n.sub, n.index);
        self.told(sub, index);
        Some(self.read(sub))
    }
    /// The node of "New folder", which lies under "New".
    fn new_folder(&mut self) -> Option<u32> {
        let new = (0..self.nodes.len()).find(|n| !self.nodes[*n].sub.is_invalid() && self.verb(self.nodes[*n].id).eq_ignore_ascii_case("new"))?;
        self.under(new as u32)?.iter().find(|e| e.verb.eq_ignore_ascii_case("newfolder")).map(|e| e.node)
    }
    /// Whether an entry lies in the menu "New".
    fn makes(&self, node: u32) -> bool {
        let Some(n) = self.nodes.get(node as usize) else { return false };
        self.nodes.iter().any(|p| !p.sub.is_invalid() && p.sub == n.menu && self.verb(p.id).eq_ignore_ascii_case("new"))
    }
    fn run(&self, node: u32, at: (i32, i32), shift: bool, ctrl: bool, owner: HWND) -> Result<()> {
        let n = self.nodes.get(node as usize).filter(|n| (FIRST..=LAST).contains(&n.id)).ok_or(E_INVALIDARG)?;
        let id = (n.id - FIRST) as usize;
        let folder = self.folder.as_ref().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let (wide, narrow) = (HSTRING::from(&folder), folder.bytes().chain([0]).collect::<Vec<u8>>());
        let mut mask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | CMIC_MASK_ASYNCOK;
        if shift {
            mask |= CMIC_MASK_SHIFT_DOWN;
        }
        if ctrl {
            mask |= CMIC_MASK_CONTROL_DOWN;
        }
        let mut c =
            CMINVOKECOMMANDINFOEX { cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: mask, hwnd: owner, nShow: SW_SHOWNORMAL.0, ptInvoke: POINT { x: at.0, y: at.1 }, ..Default::default() };
        // A number in the place of a name.
        (c.lpVerb, c.lpVerbW) = (PCSTR(id as _), PCWSTR(id as _));
        if !folder.is_empty() {
            (c.lpDirectory, c.lpDirectoryW) = (PCSTR(narrow.as_ptr()), PCWSTR(wide.as_ptr()));
        }
        // SAFETY: the larger structure begins with the smaller one and says how large it is.
        unsafe { self.from.InvokeCommand((&raw const c).cast()) }
    }
    fn names(&self) -> HashSet<std::ffi::OsString> {
        self.folder.as_ref().and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().map(|e| e.file_name()).collect()
    }
}
/// The words that an entry which paints itself has left for screen readers. The number may be anything, so it is read with care.
fn spoken(data: usize) -> Option<String> {
    // SAFETY: Windows checks the addresses, and says no instead of failing.
    unsafe {
        let mut i = MSAAMENUINFO::default();
        let read = |at: usize, to: *mut core::ffi::c_void, n: usize| ReadProcessMemory(GetCurrentProcess(), at as _, to, n, None).is_ok();
        if data == 0 || !read(data, (&raw mut i).cast(), size_of::<MSAAMENUINFO>()) || i.dwMSAASignature != MSAA_MENU_SIG as u32 {
            return None;
        }
        let mut t = vec![0u16; i.cchWText.min(512) as usize];
        read(i.pszWText.0 as usize, t.as_mut_ptr().cast(), t.len() * 2).then(|| text_of(&t))
    }
}

struct Helper {
    asks: Receiver<Option<Ask>>,
    open: Option<Open>,
    window: HWND,
    over: bool,
    /// When an entry was last carried out.
    did: Option<Instant>,
}
fn say(s: &Say) {
    // Whoever listened may be gone; then the input ends as well.
    if let Ok(mut line) = serde_json::to_string(s) {
        line.push('\n');
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(line.as_bytes()).and_then(|_| o.flush());
    }
}

impl Helper {
    fn handle(&mut self, ask: Ask) {
        match ask {
            Ask::Warm { things } => {
                for (i, w) in things.iter().enumerate() {
                    if let Ok(mut o) = Open::new(0, w, false, None) {
                        o.read(o.root);
                        // "Open with" and its like load a lot, too.
                        let subs: Vec<u32> = (0..o.nodes.len() as u32).filter(|n| i == 0 && ["openas", "sendto", "new"].contains(&o.verb(o.nodes[*n as usize].id).to_lowercase().as_str())).collect();
                        subs.iter().for_each(|n| drop(o.under(*n)));
                    }
                }
                say(&Say::Warm);
            }
            Ask::Load { menu, what, extended, view } => {
                self.open = None;
                match Open::new(menu, &what, extended, view.as_deref().and_then(unwrap_view)) {
                    Ok(mut o) => {
                        o.told(o.root, 0);
                        let entries = o.read(o.root);
                        self.open = Some(o);
                        say(&Say::Menu { menu, node: None, entries });
                    }
                    Err(_) => say(&Say::Failed { menu, node: None }),
                }
            }
            Ask::Under { menu, node } => {
                let got = self.open.as_mut().filter(|o| o.menu == menu).and_then(|o| o.under(node));
                say(&got.map_or(Say::Failed { menu, node: Some(node) }, |entries| Say::Menu { menu, node: Some(node), entries }));
            }
            Ask::Do { menu, node, at, shift, ctrl } => self.carry_out(menu, Some(node), at, shift, ctrl),
            Ask::NewFolder { menu, at } => self.carry_out(menu, None, at, false, false),
            Ask::Drop { menu } => drop(self.open.take_if(|o| o.menu == menu)),
        }
    }
    fn carry_out(&mut self, menu: u64, node: Option<u32>, at: (i32, i32), shift: bool, ctrl: bool) {
        // It stays until it is dropped, because some handlers go on working with it.
        let found = self.open.as_mut().filter(|o| o.menu == menu).and_then(|o| node.or_else(|| o.new_folder()).map(|n| (o, n)));
        let Some((o, node)) = found else { return say(&Say::Failed { menu, node }) };
        // Dialogs open around it.
        // SAFETY: our own window.
        unsafe {
            let _ = SetWindowPos(self.window, None, at.0, at.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let before = o.makes(node).then(|| o.names());
        let done = o.run(node, at, shift, ctrl, self.window);
        self.did = Some(Instant::now());
        let mut made = None;
        if let (Some(before), Ok(())) = (&before, &done) {
            let until = Instant::now() + Duration::from_millis(1500);
            while made.is_none() && Instant::now() < until {
                pass(Duration::from_millis(30));
                // With two new ones nobody knows which it is.
                let mut new = o.names().into_iter().filter(|n| !before.contains(n));
                made = new.next().filter(|_| new.next().is_none());
            }
        }
        let made = made.zip(o.folder.as_ref()).and_then(|(n, f)| Pidl::parse(&f.join(n).to_string_lossy())).and_then(|p| Some(p.split()?.1));
        say(&if done.is_ok() { Say::Done { menu, made } } else { Say::Failed { menu, node: Some(node) } });
    }
    /// Whether something that came out of an entry is still going on.
    fn busy(&self, alive: &IUnknown) -> bool {
        // A moment for those that open their window a little later.
        self.did.is_some_and(|d| d.elapsed() < Duration::from_secs(5)) || has_windows() || references(alive) > 1
    }
}
fn references(u: &IUnknown) -> u32 {
    let one = std::mem::ManuallyDrop::new(u.clone());
    // SAFETY: gives back the one just taken.
    unsafe { (Interface::vtable(&*one).Release)(one.as_raw()) }
}
fn has_windows() -> bool {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the flag lives through the call below.
        unsafe {
            let mut p = 0;
            GetWindowThreadProcessId(w, Some(&mut p));
            if p == GetCurrentProcessId() && IsWindowVisible(w).as_bool() {
                *(l.0 as *mut bool) = true;
                return false.into();
            }
            true.into()
        }
    }
    let mut found = false;
    // SAFETY: as above. It fails when the search is ended early.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut found as isize));
    }
    found
}
fn turn() -> bool {
    let mut m = MSG::default();
    // SAFETY: the messages of this thread.
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    true
}
fn pass(time: Duration) {
    let until = Instant::now() + time;
    while turn() && Instant::now() < until {
        // SAFETY: no pointers.
        unsafe { MsgWaitForMultipleObjects(None, false, until.saturating_duration_since(Instant::now()).as_millis() as u32 + 1, QS_ALLINPUT) };
    }
}
thread_local!(static HELPER: RefCell<Option<Helper>> = const { RefCell::new(None) });

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: as Windows calls it.
    unsafe {
        if m == WM_ASK {
            // While an entry runs a loop of its own everything else waits, and is looked at when that is over.
            HELPER.with(|h| {
                if let Some(h) = h.try_borrow_mut().ok().as_deref_mut().and_then(Option::as_mut) {
                    while let Ok(next) = h.asks.try_recv() {
                        match next {
                            Some(ask) => h.handle(ask),
                            None => h.over = true,
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        DefWindowProcW(w, m, a, l)
    }
}

/// The program, until its input ends.
pub fn run() -> Result<()> {
    // SAFETY: called once, at the start of a process of our own.
    unsafe {
        // If it crashes, nobody is told on the screen.
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        // Nothing that lies in the folder we happen to be in is loaded as a part of an entry.
        let _ = SetDllDirectoryW(w!(""));
        OleInitialize(None)?;
        // Threads of handlers hold on to this while they still work, so that the process does not end under them.
        let alive: IUnknown = IServiceProvider::from(Site(None)).cast()?;
        SHSetInstanceExplorer(&alive);
        let c = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: w!("Mantel.Menu.Entries"), ..Default::default() };
        RegisterClassW(&c);
        // Never shown, but a real window, as dialogs want one to belong to.
        let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, c.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(c.hInstance), None)?;
        let (to, asks) = channel();
        HELPER.set(Some(Helper { asks, open: None, window, over: false, did: None }));
        let target = window.0 as isize;
        std::thread::spawn(move || {
            let wake = || PostMessageW(Some(HWND(target as _)), WM_ASK, WPARAM(0), LPARAM(0));
            for line in std::io::stdin().lock().lines() {
                // A line that cannot be read ends it: who is on the other side is not who we think.
                let Some(ask) = line.ok().and_then(|l| serde_json::from_str(&l).ok()) else { break };
                let _ = to.send(Some(ask));
                let _ = wake();
            }
            let _ = to.send(None);
            let _ = wake();
            // One that hangs would never see that. With a window open it is not hanging, but waiting for the person.
            loop {
                std::thread::sleep(STUCK);
                if !has_windows() {
                    std::process::exit(1);
                }
            }
        });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            // What came while an entry was at it.
            let over = HELPER.with(|h| h.try_borrow().is_ok_and(|h| h.as_ref().is_none_or(|h| h.over)));
            if over {
                break;
            }
        }
        while HELPER.with_borrow(|h| h.as_ref().is_some_and(|h| h.busy(&alive))) {
            pass(Duration::from_millis(500));
        }
        // What was copied stays there after we are gone.
        let owner = GetClipboardOwner().unwrap_or_default();
        let mut p = 0;
        GetWindowThreadProcessId(owner, Some(&mut p));
        if p == GetCurrentProcessId() {
            let _ = OleFlushClipboard();
        }
        // Without taking apart what others have loaded, which is where many of them fail.
        std::process::exit(0)
    }
}

/// Handlers made up for the tests, in builds for them only.
#[cfg(debug_assertions)]
fn made_up(what: &What) -> Option<IContextMenu> {
    std::env::var_os("MANTEL_MENU_MADE").map(|_| crate::made::handler(what))
}
#[cfg(not(debug_assertions))]
fn made_up(_: &What) -> Option<IContextMenu> {
    None
}
