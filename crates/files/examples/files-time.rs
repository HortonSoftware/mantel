//! How long until a folder is there, in Explorer's own view of files and in ours:
//! `cargo run --release -p mantel-files --example files-time -- [a folder for scratch files] [--theirs]`.
//!
//! Everything runs on a desktop that nobody sees, in one process of our own, one after the other: ours, theirs, theirs, ours. Explorer
//! itself is not asked. The files are made for this and removed at the end; of `System32` only the list is read.
//!
//! What the numbers have in them:
//! - The clock starts when an open view is told to go to another folder. Making the window and the view is not in it.
//! - First: until some items are in the list and painted. For theirs, pixels where the names stand are looked at.
//! - All: until every item is in the list, in order, and what is in sight is painted. For theirs: the view said that it has listed
//!   everything, the count is what the disk says, and neither the count nor the first, middle and last item changed for a while
//!   after. The time is that of the last change; the waiting after it is not counted.
//! - Both read each folder with the file cache full, since the files were listed before the first round. A disk just started is slower.
//! - Icons that come later are in neither.
//! - Ours leaves the folder before on view for up to 100 ms, so that one that is read quickly comes whole. First and all are the same then.
//!
//! What cannot be compared: a window of Explorer has much more than this view (tabs, address, tree, ribbon), so opening a real one
//! takes longer than theirs here. Their list also reads what its columns want, and asks extensions that are installed here.
use mantel_files::made::Fixed;
use mantel_files::out::Told as Hands;
use mantel_files::page::{Do, Page};
use mantel_files::seen::{Disk, Folder, How, Order, Place, Told};
use mantel_files::window::{Parts, Shared};
use mantel_files::{disk, pictures, words};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::window::{title_area, App, Handle, Options};
use mantel_kit::{offscreen, Act, State, Tokens, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::Urlmon::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Set for the process on the hidden desktop: where the made folders are.
const PART: &str = "MANTEL_FILES_TIME";
const COUNTS: [usize; 4] = [100, 1_000, 10_000, 50_000];
/// To go to between the rounds, so that each one begins with another folder.
const REST: usize = 10;
const GIVE_UP: Duration = Duration::from_secs(20);

/// Ours: the page of the window with the real disk and the real icons, painted into pixels that are read back. The window hands the same
/// view to the compositor instead, which takes less.
struct Ours {
    page: Page,
    st: State,
    gfx: Rc<Gfx>,
    tokens: Tokens,
    size: (f32, f32),
    scale: f32,
    new: Receiver<()>,
}
/// The disk, and it is also heard here when something is new.
struct Heard(disk::Real, SyncSender<()>);
impl Disk for Heard {
    fn open(&self, path: PathBuf, order: Order, told: Told) -> Box<dyn Folder> {
        let to = self.1.clone();
        let both = move || {
            told();
            let _ = to.try_send(());
        };
        self.0.open(path, order, Arc::new(both))
    }
}
impl Ours {
    fn new(order: Order) -> Result<Ours> {
        let (to, new) = sync_channel(1);
        let make = |_| Parts {
            disk: Arc::new(Heard(disk::Real::new(), to)),
            places: Arc::new(Fixed::some()),
            pictures: Box::new(|told| Arc::new(pictures::Real::new(told))),
            work: Arc::new(mantel_files::made::Works::default()),
        };
        let shared = Shared::new(None, make);
        shared.keep(|k| k.order = order);
        // SAFETY: only reads.
        let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let page = Page::new(shared, Arc::default(), Arc::new(Hands::default()), Place::Start);
        let mut o = Ours { page, st: State::default(), gfx: Gfx::new()?, tokens: Tokens::new(true, rgb(0x8b7cff)), size: (1000.0 / scale, 700.0 / scale), scale, new };
        o.paint()?;
        Ok(o)
    }
    fn paint(&mut self) -> Result<()> {
        self.page.before(&mut self.st, Handle::default());
        let (page, size) = (&mut self.page, self.size);
        let now = words::now() / 10_000;
        offscreen::picture(&self.gfx, &self.tokens, &mut self.st, size, self.scale, now, &|_| {}, &mut |ui| {
            let area = title_area(ui, size, "Files", &Options::default().words, false, true);
            page.view(ui, area)
        })
        .map(drop)
    }
    fn open(&mut self, path: &Path, check: bool) -> Result<Round> {
        let mut r = Round::default();
        while self.new.try_recv().is_ok() {}
        let start = Instant::now();
        let value = Some(Value::Text(path.to_string_lossy().into_owned()));
        self.page.act(Act { id: "path".into(), action: Do::Path, value }, &mut self.st, Handle::default());
        loop {
            self.paint()?;
            let v = self.page.on_view();
            if v.folder() == Some(path) {
                let took = start.elapsed();
                r.count = v.items.len();
                if r.count > 0 {
                    r.first.get_or_insert(took);
                }
                if v.how == How::Ready {
                    r.all = Some(took);
                    break;
                }
            }
            if start.elapsed() > GIVE_UP {
                r.notes.push("never ready");
                break;
            }
            // As in the window: painted when something is new, or when the folder before has been left on view for long enough.
            let _ = self.new.recv_timeout(Duration::from_millis(100));
        }
        let v = self.page.on_view();
        if check && !in_order(r.count, |i| v.items.get(i).map(|x| (x.folder, x.name.clone()))) {
            r.notes.push("not in the order expected");
        }
        Ok(r)
    }
}

fn listed(path: &Path) -> std::io::Result<impl Iterator<Item = (OsString, std::fs::Metadata)>> {
    Ok(std::fs::read_dir(path)?.flatten().filter_map(|e| Some((e.file_name(), e.metadata().ok()?))))
}
fn logical(a: &OsString, b: &OsString) -> std::cmp::Ordering {
    // SAFETY: both live through the call.
    unsafe { StrCmpLogicalW(&HSTRING::from(a.as_os_str()), &HSTRING::from(b.as_os_str())) }.cmp(&0)
}

/// One time that a folder was opened.
#[derive(Default)]
struct Round {
    first: Option<Duration>,
    all: Option<Duration>,
    count: usize,
    notes: Vec<&'static str>,
}

/// Looks at neighbours all over the list, about 200 of them.
fn in_order(count: usize, at: impl Fn(usize) -> Option<(bool, OsString)>) -> bool {
    (0..count.saturating_sub(1)).step_by((count / 200).max(1)).all(|i| match (at(i), at(i + 1)) {
        (Some(a), Some(b)) => a.0 > b.0 || a.0 == b.0 && logical(&a.1, &b.1).is_le(),
        _ => false,
    })
}

/// The view that windows of Explorer use, on a window of ours.
struct Theirs {
    host: HWND,
    browser: IExplorerBrowser,
    made: Rc<Made>,
}
#[derive(Default)]
struct Made {
    view: RefCell<Option<IShellView>>,
    listed: RefCell<Rc<Cell<bool>>>,
    line: RefCell<Option<(IConnectionPoint, u32)>>,
}
impl Made {
    /// Hears from a view when it has listed everything. One that is not ready for this yet is asked again.
    fn hear(&self) {
        let view = self.view.borrow().clone();
        if self.line.borrow().is_some() {
            return;
        }
        let Some(view) = view else { return };
        let heard = Rc::new(Cell::new(false));
        // SAFETY: objects of this thread.
        let line = unsafe {
            (|| -> Result<_> {
                let point = view.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast::<IConnectionPointContainer>()?.FindConnectionPoint(&DShellFolderViewEvents::IID)?;
                let sink: DShellFolderViewEvents = Ear(heard.clone()).into();
                let n = point.Advise(&sink)?;
                Ok((point, n))
            })()
        };
        if let Ok(line) = line {
            *self.listed.borrow_mut() = heard;
            *self.line.borrow_mut() = Some(line);
        }
    }
    fn forget(&self) {
        if let Some((point, n)) = self.line.take() {
            // SAFETY: as above.
            let _ = unsafe { point.Unadvise(n) };
        }
        *self.listed.borrow_mut() = Rc::default();
        drop(self.view.take());
    }
}
#[implement(DShellFolderViewEvents)]
struct Ear(Rc<Cell<bool>>);
impl DShellFolderViewEvents_Impl for Ear_Impl {}
impl IDispatch_Impl for Ear_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, id: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, _: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
        if id == DISPID_FILELISTENUMDONE as i32 {
            self.0.set(true);
        }
        Ok(())
    }
}
#[implement(IExplorerBrowserEvents)]
struct Watch(Rc<Made>);
impl IExplorerBrowserEvents_Impl for Watch_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnViewCreated(&self, view: Ref<IShellView>) -> Result<()> {
        *self.0.view.borrow_mut() = view.cloned();
        // Before it begins to list, so that a small folder is not missed.
        self.0.hear();
        Ok(())
    }
    fn OnNavigationComplete(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
}

/// What must hold still before a folder counts as there.
#[derive(PartialEq, Default)]
struct Still {
    count: usize,
    listed: bool,
    ends: Vec<OsString>,
}
impl Theirs {
    fn new() -> Result<Theirs> {
        unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: as Windows calls it.
            unsafe { DefWindowProcW(w, m, a, l) }
        }
        // SAFETY: a window and objects of this thread.
        unsafe {
            // Some sound schemes click at every folder.
            let _ = CoInternetSetFeatureEnabled(FEATURE_DISABLE_NAVIGATION_SOUNDS, SET_FEATURE_ON_PROCESS, true);
            let c = WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("Mantel.Files.Time"), ..Default::default() };
            RegisterClassW(&c);
            let host = CreateWindowExW(Default::default(), c.lpszClassName, w!(""), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 1000, 700, None, None, None, None)?;
            let browser: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)?;
            // Without this it would write how the folder was shown into the registry.
            browser.SetOptions(EBO_NOPERSISTVIEWSTATE | EBO_NOTRAVELLOG)?;
            browser.Initialize(host, &RECT { left: 0, top: 0, right: 980, bottom: 650 }, Some(&FOLDERSETTINGS { ViewMode: FVM_DETAILS.0 as u32, fFlags: 0 }))?;
            let made = Rc::new(Made::default());
            browser.Advise(&IExplorerBrowserEvents::from(Watch(made.clone())))?;
            Ok(Theirs { host, browser, made })
        }
    }
    /// `count` is what the disk says, and a check of the order takes long.
    fn open(&self, path: &Path, count: usize, check: bool) -> Result<Round> {
        self.made.forget();
        let mut r = Round::default();
        let (mut last, mut changed) = (Still::default(), Instant::now());
        let mut view: Option<(IFolderView2, HWND)> = None;
        // SAFETY: calls into objects of this thread.
        unsafe {
            let start = Instant::now();
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
            self.browser.BrowseToObject(&item, 0)?;
            loop {
                let mut m = MSG::default();
                let any = PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool();
                if any {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                self.made.hear();
                if view.is_none() {
                    let v = self.made.view.borrow().clone();
                    view = v.and_then(|v| Some((v.cast().ok()?, child(v.GetWindow().ok()?, w!("DirectUIHWND"))?)));
                }
                if let Some((v, list)) = &view {
                    let n = v.ItemCount(SVGIO_ALLVIEW).unwrap_or(0) as usize;
                    if n > 0 && r.first.is_none() {
                        self.paint();
                        if painted(*list) {
                            r.first = Some(start.elapsed());
                        }
                    }
                    let mut now = Still { count: n, listed: self.made.listed.borrow().get(), ends: vec![] };
                    // Only at the end, to leave it in peace while it works.
                    if now.listed || n == count {
                        now.ends = [0, n / 2, n.saturating_sub(1)].iter().filter_map(|i| Some(name(v, *i)?.1)).collect();
                    }
                    if now != last {
                        if !now.ends.is_empty() {
                            self.paint();
                        }
                        r.all = Some(start.elapsed());
                        (last, changed) = (now, Instant::now());
                    }
                    let calm = changed.elapsed();
                    if r.first.is_some() && last.listed && calm > Duration::from_millis(if n == count { 250 } else { 1000 }) {
                        break;
                    }
                }
                if start.elapsed() > GIVE_UP {
                    if r.first.is_none() {
                        r.notes.push("not seen painted");
                    }
                    if !last.listed {
                        r.notes.push("did not say that it was done");
                    }
                    break;
                }
                if !any {
                    MsgWaitForMultipleObjects(None, false, 1, QS_ALLINPUT);
                }
            }
        }
        r.count = last.count;
        if let (true, Some((v, _))) = (check, &view) {
            if !by_name(v) {
                r.notes.push("not sorted by name");
            }
            if !in_order(r.count, |i| name(v, i)) {
                r.notes.push("not in the order expected");
            }
        }
        Ok(r)
    }
    /// What is waiting to be painted is painted now.
    fn paint(&self) {
        // SAFETY: a window of this thread.
        let _ = unsafe { RedrawWindow(Some(self.host), None, None, RDW_UPDATENOW | RDW_ALLCHILDREN) };
    }
}
impl Drop for Theirs {
    fn drop(&mut self) {
        self.made.forget();
        // SAFETY: made by this thread.
        unsafe {
            let _ = self.browser.Destroy();
            let _ = DestroyWindow(self.host);
        }
    }
}
fn name(v: &IFolderView2, i: usize) -> Option<(bool, OsString)> {
    // SAFETY: the text is copied, then given back.
    unsafe {
        let item: IShellItem = v.GetItem(i as i32).ok()?;
        let p = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
        let n = HSTRING::from_wide(p.as_wide()).to_os_string();
        CoTaskMemFree(Some(p.0.cast()));
        // An archive says that it is a folder, too.
        let a = item.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM).unwrap_or_default();
        Some((a & (SFGAO_FOLDER | SFGAO_STREAM) == SFGAO_FOLDER, n))
    }
}
/// By name, upwards and without groups.
fn by_name(v: &IFolderView2) -> bool {
    let name = GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac);
    let (mut s, mut group) = ([SORTCOLUMN::default()], PROPERTYKEY::default());
    // SAFETY: both live through the calls.
    unsafe {
        v.GetSortColumns(&mut s).is_ok()
            && s[0].propkey.fmtid == name
            && s[0].propkey.pid == 10
            && s[0].direction == SORT_ASCENDING
            && (v.GetGroupBy(&mut group, None).is_err() || group.fmtid == GUID::zeroed())
    }
}
fn child(p: HWND, class: PCWSTR) -> Option<HWND> {
    // SAFETY: windows of this thread.
    unsafe {
        let mut c = GetWindow(p, GW_CHILD).ok();
        while let Some(w) = c {
            let mut b = [0u16; 64];
            let n = GetClassNameW(w, &mut b) as usize;
            if b[..n] == *class.as_wide() {
                return Some(w);
            }
            if let Some(x) = child(w, class) {
                return Some(x);
            }
            c = GetWindow(w, GW_HWNDNEXT).ok();
        }
        None
    }
}
/// Whether there is something where the names stand, below the headings. What is said about an empty folder is further to the right.
fn painted(list: HWND) -> bool {
    // SAFETY: everything that is made is given back, and the pixels have room.
    unsafe {
        let px = |v: i32| v * GetDpiForWindow(list) as i32 / 96;
        let (w, h) = (px(160), px(200));
        let from = GetDC(Some(list));
        let to = CreateCompatibleDC(Some(from));
        let b = CreateCompatibleBitmap(from, w, h);
        let was = SelectObject(to, b.into());
        let _ = BitBlt(to, 0, 0, w, h, Some(from), px(12), px(40), SRCCOPY);
        SelectObject(to, was);
        let mut i = BITMAPINFO::default();
        i.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut all = vec![0u32; (w * h) as usize];
        GetDIBits(to, b, 0, h as u32, Some(all.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(to);
        ReleaseDC(Some(list), from);
        all.iter().filter(|p| **p != all[0]).count() > 100
    }
}

/// Removes what was made, however this ends.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        // One thread takes very long for so many.
        std::thread::scope(|s| {
            for d in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
                s.spawn(move || std::fs::remove_dir_all(d.path()));
            }
        });
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            println!("The scratch folder is still there: {e}");
        }
    }
}
/// Small files whose order is not that of the disk, which knows no numbers.
fn make(dir: &Path, count: usize) {
    std::fs::create_dir_all(dir).expect("a scratch folder");
    std::thread::scope(|s| {
        for part in 0..4 {
            s.spawn(move || {
                for i in (part..count).step_by(4) {
                    let n = format!("{} {}.{}", ["harbour", "Sail", "anchor", "Boat", "rope"][i % 5], i + 1, ["txt", "log", "json", "dat"][i / 5 % 4]);
                    std::fs::write(dir.join(n), "A small file.").expect("a scratch file");
                }
            });
        }
    });
}

fn main() {
    // The icons of ours come from this program once more.
    if pictures::helper::asked() {
        pictures::helper::run();
    }
    if let Some(dir) = std::env::var_os(PART) {
        return measure(Path::new(&dir)).expect("the view of files works");
    }
    let base = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with("--")).map_or_else(std::env::temp_dir, PathBuf::from);
    let base = std::path::absolute(base).expect("a folder");
    let scratch = Scratch(base.join(format!("mantel-files-time-{}", std::process::id())));
    let t = Instant::now();
    for n in COUNTS.into_iter().chain([REST]) {
        make(&scratch.0.join(n.to_string()), n);
    }
    println!("Files made in {:.0} s", t.elapsed().as_secs_f32());
    if let Err(e) = over_there(&scratch.0) {
        println!("Not measured: {e}");
    }
}
/// Runs this program again on a desktop that nobody sees. All that it starts ends with it.
fn over_there(dir: &Path) -> Result<()> {
    std::env::set_var(PART, dir);
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let desk = HSTRING::from(format!("mantel-files-time-{}", std::process::id()));
        let _desktop = CreateDesktopW(&desk, None, None, Default::default(), GENERIC_ALL.0, None)?;
        let job = CreateJobObjectW(None, None)?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
        let wide = |s: String| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut desk = wide(format!("winsta0\\{desk}"));
        let theirs = if std::env::args().any(|a| a == "--theirs") { " --theirs" } else { "" };
        let mut line = wide(format!("\"{}\"{theirs}", std::env::current_exe().expect("it runs").display()));
        let out = |h| -> Result<HANDLE> {
            let h = GetStdHandle(h)?;
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            Ok(h)
        };
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desk.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: out(STD_OUTPUT_HANDLE)?,
            hStdError: out(STD_ERROR_HANDLE)?,
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_SUSPENDED | CREATE_NO_WINDOW, None, None, &start, &mut p)?;
        let held = AssignProcessToJobObject(job, p.hProcess);
        if held.is_err() {
            let _ = TerminateProcess(p.hProcess, 1);
            return held;
        }
        ResumeThread(p.hThread);
        let ended = WaitForSingleObject(p.hProcess, 180_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateJobObject(job, 1);
        // Its files are free only once it is gone.
        WaitForSingleObject(p.hProcess, 5_000);
        if ended != WAIT_OBJECT_0 || code != 0 {
            println!("It did not come to its end over there.");
        }
    }
    Ok(())
}

/// As the person has it in Explorer: hidden files, and those of the system.
fn shown() -> (bool, bool) {
    let mut s = SHELLSTATEA::default();
    // SAFETY: only reads.
    unsafe { SHGetSetSettings(Some(&mut s), SSF_SHOWALLOBJECTS | SSF_SHOWSUPERHIDDEN, false) };
    let b = s._bitfield1;
    (b & 1 != 0, b & (1 << 15) != 0)
}

fn measure(dir: &Path) -> Result<()> {
    mantel_kit::window::prepare_process();
    // SAFETY: once, for this thread.
    unsafe { OleInitialize(None)? };
    let _drawing = mantel_kit::system::prepare_thread()?;
    let only = std::env::args().any(|a| a == "--theirs");
    let (hidden, system) = shown();
    let t = Instant::now();
    let mut mine = if only { None } else { Some(Ours::new(Order { hidden, ..Default::default() })?) };
    let made_ours = t.elapsed();
    // This also fills the file cache for both.
    let count = |p: &Path| listed(p).map_or(0, |l| l.filter(|(_, m)| m.file_attributes() & 2 == 0 || hidden && (system || m.file_attributes() & 4 == 0)).count());
    let mut folders: Vec<(String, PathBuf, usize)> = COUNTS.iter().map(|n| (format!("{n} files"), dir.join(n.to_string()), 6)).collect();
    folders[3].2 = 4;
    folders.push(("System32".into(), "C:\\Windows\\System32".into(), 6));
    let expected: Vec<usize> = folders.iter().map(|f| count(&f.1)).collect();

    let rest = dir.join(REST.to_string());
    let ms = |d: Option<Duration>| d.map_or("-".to_string(), |d| format!("{:.1}", d.as_secs_f64() * 1000.0));
    count(&rest);
    let t = Instant::now();
    let theirs = Theirs::new()?;
    let made = t.elapsed();
    let r = theirs.open(&rest, REST, false)?;
    println!("The very first folder of the process ({REST} files), all, ms: Explorer's view {} (and {} to make it)", ms(r.all), ms(Some(made)));
    if let Some(o) = &mut mine {
        println!("  ours: {} (and {} to make it, with its first painting)", ms(o.open(&rest, false)?.all), ms(Some(made_ours)));
        if cfg!(debug_assertions) {
            println!("  Ours is not optimised in this build. Use --release.");
        }
    }

    println!("\nms                                   |        first items        | all, in order and painted");
    println!("{:<12} {:<15} {:>7} | {:>8} {:>8} {:>8} | {:>8} {:>8} {:>8}", "", "", "items", "round 1", "median", "slowest", "round 1", "median", "slowest");
    let mut notes: HashMap<String, usize> = HashMap::new();
    for ((name, path, rounds), expected) in folders.iter().zip(expected) {
        let (mut a, mut b): (Vec<Round>, Vec<Round>) = (vec![], vec![]);
        for i in 0..=*rounds {
            for who in [i % 2, 1 - i % 2] {
                if who == 0 {
                    if let Some(o) = &mut mine {
                        a.push(o.open(path, i == 0)?);
                        o.open(&rest, false)?;
                    }
                } else {
                    b.push(theirs.open(path, expected, i == 0)?);
                    // The next round begins somewhere else, and with nothing left to do from this one.
                    theirs.open(&rest, REST, false)?;
                }
            }
        }
        for (who, all) in [("ours", &a), ("Explorer's view", &b)] {
            let Some(one) = all.first() else { continue };
            let some = |f: fn(&Round) -> Option<Duration>| {
                let mut later: Vec<_> = all[1..].iter().filter_map(f).collect();
                later.sort();
                let n = later.len();
                // Of an even number, the mean of the two in the middle.
                let middle = (n > 0).then(|| (later[(n - 1) / 2] + later[n / 2]) / 2);
                format!("{:>8} {:>8} {:>8}", ms(f(one)), ms(middle), ms(later.last().copied()))
            };
            println!("{name:<12} {who:<15} {:>7} | {} | {}", one.count, some(|r| r.first), some(|r| r.all));
            for r in all {
                r.notes.iter().for_each(|n| *notes.entry(format!("{name}, {who}: {n}")).or_default() += 1);
                if r.count != expected {
                    *notes.entry(format!("{name}, {who}: the disk says {expected} items")).or_default() += 1;
                }
            }
        }
    }
    let mut notes: Vec<_> = notes.into_iter().collect();
    notes.sort();
    notes.iter().for_each(|(n, times)| println!("Note, in {times} rounds: {n}"));
    println!("\nRound 1 is not in the median. The file cache was full for both.");
    Ok(())
}
