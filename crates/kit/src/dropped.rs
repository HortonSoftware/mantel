//! Files that the person drags from Explorer or another program onto a window. [`Files`] takes copies anywhere on it; with
//! [`crate::window::Window::take_files`] a program says for every point what would become of them.
use crate::state::Mods;
use crate::window::Handle;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::{POINT, POINTL, S_OK};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What becomes of files that are let go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    None,
    Copy,
    Move,
}
/// What the program that the files come from allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    pub copy: bool,
    pub moves: bool,
}
/// What is held over a window. No files: what is held is something else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    pub files: Rc<Vec<PathBuf>>,
    /// In units of the view.
    pub at: (f32, f32),
    pub mods: Mods,
    pub may: May,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub effect: Effect,
    /// Said at the pointer. In the first `%1` stands for the second, such as "Move to %1" and the name of a folder.
    pub words: Option<(&'static str, String)>,
}

/// What a target does with them. Every call must be quick, because the other program waits. Places are those of the screen here.
pub(crate) trait Taker {
    fn over(&self, held: &Held) -> Answer;
    fn left(&self);
    /// What comes back is waited for, if the files may be gone afterwards.
    fn dropped(&self, held: &Held) -> Option<Arc<AtomicBool>>;
}
/// A window takes files for as long as this lives. Drop it before the window goes, on the thread of the window.
pub(crate) struct Place(Handle);
impl Place {
    /// With `names` it is known which files they are while they are still held. Some programs only make them then.
    pub fn onto(window: Handle, to: Box<dyn Taker>, names: bool) -> Result<Place> {
        // SAFETY: the thread is that of the window, and each call is undone in `drop`.
        unsafe {
            OleInitialize(None)?;
            // Draws the dragged picture under the pointer, as Explorer does. Without it only that is missing.
            let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
            RegisterDragDrop(window.hwnd(), &IDropTarget::from(Target::new(window, helper, to, names))).inspect_err(|_| OleUninitialize())?;
        }
        Ok(Place(window))
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: see `onto`.
        unsafe {
            let _ = RevokeDragDrop(self.0.hwnd());
            OleUninitialize();
        }
    }
}

/// The whole window takes files for as long as this lives, and gets copies. Drop it before the window goes, on the thread of the window.
pub struct Files {
    _place: Place,
    over: Arc<AtomicBool>,
}
impl Files {
    /// `got` is called on the thread of the window with what was let go. It must be quick: the other program waits.
    pub fn onto(window: Handle, got: impl Fn(Vec<PathBuf>) + 'static) -> Result<Files> {
        let over = Arc::new(AtomicBool::new(false));
        let _place = Place::onto(window, Box::new(Anywhere { window, over: over.clone(), got: Box::new(got) }), false)?;
        Ok(Files { _place, over })
    }
    /// Whether files are over the window right now.
    pub fn over(&self) -> bool {
        self.over.load(SeqCst)
    }
}
struct Anywhere {
    window: Handle,
    over: Arc<AtomicBool>,
    got: Box<dyn Fn(Vec<PathBuf>)>,
}
impl Anywhere {
    fn lit(&self, on: bool) {
        if self.over.swap(on, SeqCst) != on {
            self.window.repaint();
        }
    }
}
impl Taker for Anywhere {
    fn over(&self, _: &Held) -> Answer {
        self.lit(true);
        Answer { effect: Effect::Copy, words: None }
    }
    fn left(&self) {
        self.lit(false);
    }
    fn dropped(&self, held: &Held) -> Option<Arc<AtomicBool>> {
        self.lit(false);
        if !held.files.is_empty() {
            (self.got)(held.files.to_vec());
        }
        None
    }
}

#[implement(IDropTarget)]
struct Target {
    window: Handle,
    helper: Option<IDropTargetHelper>,
    to: Box<dyn Taker>,
    names: bool,
    /// Plain files are held, with the left button. Nobody is asked about anything else.
    good: Cell<bool>,
    files: RefCell<Rc<Vec<PathBuf>>>,
    may: Cell<May>,
    data: RefCell<Option<IDataObject>>,
    said: RefCell<Option<Answer>>,
}
impl Target {
    fn new(window: Handle, helper: Option<IDropTargetHelper>, to: Box<dyn Taker>, names: bool) -> Target {
        Target { window, helper, to, names, good: Cell::default(), files: RefCell::default(), may: Cell::default(), data: RefCell::default(), said: RefCell::default() }
    }
    fn held(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> Held {
        // SAFETY: only asks for a key, which is not among those that are told.
        let alt = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x12) } < 0;
        let mods = Mods { shift: keys.contains(MK_SHIFT), ctrl: keys.contains(MK_CONTROL), alt, repeat: false };
        Held { files: self.files.borrow().clone(), at: (pt.x as f32, pt.y as f32), mods, may: self.may.get() }
    }
    fn ask(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL) -> DROPEFFECT {
        if keys.contains(MK_RBUTTON) {
            self.good.set(false);
        }
        let a = if self.good.get() { self.to.over(&self.held(keys, pt)) } else { Answer::default() };
        let effect = match a.effect {
            Effect::None => DROPEFFECT_NONE,
            Effect::Copy => DROPEFFECT_COPY,
            Effect::Move => DROPEFFECT_MOVE,
        };
        // Only where something is said at all: another program may have words of its own.
        if (a.words.is_some() || self.said.borrow().is_some()) && self.said.borrow().as_ref() != Some(&a) {
            if let Some(d) = self.data.borrow().as_ref() {
                say(d, Some(&a));
            }
            *self.said.borrow_mut() = Some(a);
        }
        effect
    }
    fn over(&self) {
        if let Some(d) = self.data.borrow_mut().take() {
            if self.said.borrow_mut().take().is_some() {
                say(&d, None);
            }
        }
        *self.files.borrow_mut() = Rc::default();
    }
}

const FORMAT: FORMATETC = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };

/// The files in it, or nothing if it is something else.
pub fn paths(d: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: the memory is only read, with the length Windows gives, and released once.
    unsafe {
        let Ok(mut m) = d.GetData(&FORMAT) else { return vec![] };
        let all = listed(HDROP(m.u.hGlobal.0));
        ReleaseStgMedium(&mut m);
        all
    }
}
/// The paths in a list of files.
fn listed(list: HDROP) -> Vec<PathBuf> {
    // SAFETY: only read, with the length Windows gives.
    unsafe {
        (0..DragQueryFileW(list, u32::MAX, None))
            .map(|i| {
                let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
                let n = DragQueryFileW(list, i, Some(&mut name)) as usize;
                PathBuf::from(HSTRING::from_wide(&name[..n]).to_os_string())
            })
            .filter(|p| !p.as_os_str().is_empty())
            .collect()
    }
}
/// The words at the pointer. They are kept with what is dragged, and whoever draws the picture of it shows them.
fn say(d: &IDataObject, a: Option<&Answer>) {
    let mut s = DROPDESCRIPTION {
        r#type: match a.map(|a| a.effect) {
            None => DROPIMAGE_INVALID,
            Some(Effect::None) => DROPIMAGE_NONE,
            Some(Effect::Copy) => DROPIMAGE_COPY,
            Some(Effect::Move) => DROPIMAGE_MOVE,
        },
        ..Default::default()
    };
    if let Some((text, name)) = a.and_then(|a| a.words.as_ref()) {
        let put = |s: &str| {
            let mut to = [0; 260];
            to.iter_mut().zip(s.encode_utf16().take(259)).for_each(|(t, c)| *t = c);
            to
        };
        (s.szMessage, s.szInsert) = (put(text), put(name));
    }
    // SAFETY: the memory is as large as what is written, and belongs to the other side once that has taken it.
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, size_of::<DROPDESCRIPTION>()) else { return };
        let to = GlobalLock(h) as *mut DROPDESCRIPTION;
        if !to.is_null() {
            to.write_unaligned(s);
            let _ = GlobalUnlock(h);
        }
        let f = FORMATETC { cfFormat: RegisterClipboardFormatW(CFSTR_DROPDESCRIPTION) as u16, ..FORMAT };
        let mut m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, ..Default::default() };
        // Many take no such thing, and then nothing is said.
        if to.is_null() || d.SetData(&f, &m, true).is_err() {
            ReleaseStgMedium(&mut m);
        }
    }
}
/// Tells a program that works on by itself after the drop when its files are not needed any more. It then may take them away, so it has to
/// hear of the end and not before. `None`: it does not go this way, and is kept waiting like any other.
fn later(d: &IDataObject, done: &Arc<AtomicBool>, effect: DROPEFFECT) -> Option<()> {
    // SAFETY: an object of COM, called in the thread it belongs to; the other thread gets its own way to it.
    unsafe {
        let own: IDataObjectAsyncCapability = d.cast().ok()?;
        if !own.GetAsyncMode().ok()?.as_bool() {
            return None;
        }
        let far = AgileReference::new(&own).ok()?;
        own.StartOperation(None::<&IBindCtx>).ok()?;
        let flag = done.clone();
        // Not tied to the window, which may close before the work is done.
        let thread = std::thread::Builder::new().name("files lent".into()).spawn(move || {
            let init = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            while !flag.load(SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // It has gone away by itself if this fails.
            let _ = far.resolve().and_then(|own| own.EndOperation(S_OK, None::<&IBindCtx>, effect.0));
            drop(far);
            if init {
                CoUninitialize();
            }
        });
        if thread.is_err() {
            wait(done);
            let _ = own.EndOperation(S_OK, None::<&IBindCtx>, effect.0);
        }
    }
    Some(())
}
/// Handles the messages of this thread until it is done. If the program is to end meanwhile, it does so afterwards: the other one takes its
/// files away as soon as this comes back.
fn wait(done: &AtomicBool) {
    let mut quit = None;
    // SAFETY: the loop of this thread, as in `window::run`.
    unsafe {
        while !done.load(SeqCst) {
            MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    quit = Some(m.wParam.0 as i32);
                    continue;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        // For the loop outside.
        if let Some(code) = quit {
            PostQuitMessage(code);
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: COM gives a place for the answer, in which stands what the other program allows.
        unsafe {
            // Some say no with a success that is not S_OK.
            self.good.set(d.as_ref().is_some_and(|d| d.QueryGetData(&FORMAT) == S_OK));
            self.may.set(May { copy: (*out).contains(DROPEFFECT_COPY), moves: (*out).contains(DROPEFFECT_MOVE) });
            *self.data.borrow_mut() = d.cloned();
            if let Some(d) = d.as_ref().filter(|_| self.names && self.good.get()) {
                let all = paths(d);
                self.good.set(!all.is_empty());
                *self.files.borrow_mut() = Rc::new(all);
            }
            *out = self.ask(keys, pt);
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(self.window.hwnd(), d, &POINT { x: pt.x, y: pt.y }, *out);
            }
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *out = self.ask(keys, pt);
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, *out);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.over();
        self.to.left();
        if let Some(h) = &self.helper {
            // SAFETY: nothing is handed over.
            let _ = unsafe { h.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            let effect = self.ask(keys, pt);
            // Whoever hears "moved" deletes its own. We move the files ourselves, so for the other program nothing has happened.
            *out = if effect == DROPEFFECT_MOVE { DROPEFFECT_NONE } else { effect };
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, effect);
            }
            let Some(d) = d.as_ref().filter(|_| self.good.get() && effect != DROPEFFECT_NONE) else {
                self.over();
                self.to.left();
                return Ok(());
            };
            // Only now do some programs say the last word about which files they are.
            *self.files.borrow_mut() = Rc::new(paths(d));
            let held = self.held(keys, pt);
            self.over();
            let until = self.to.dropped(&held);
            if let Some(u) = until {
                later(d, &u, *out).unwrap_or_else(|| wait(&u));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;
    use windows::Win32::Foundation::DV_E_FORMATETC;

    /// What Explorer hands over when files are dragged.
    fn dragged(names: &[&str]) -> IDataObject {
        let mut b: Vec<u8> = [size_of::<DROPFILES>() as u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        names.iter().flat_map(|n| std::ffi::OsStr::new(n).encode_wide().chain([0])).chain([0]).for_each(|c| b.extend(c.to_le_bytes()));
        unsafe {
            let d: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            let h = GlobalAlloc(GMEM_MOVEABLE, b.len()).unwrap();
            std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(h) as *mut u8, b.len());
            let _ = GlobalUnlock(h);
            d.SetData(&FORMAT, &STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, ..Default::default() }, true).unwrap();
            d
        }
    }

    /// Without a window: only the part that Windows calls.
    #[test]
    fn files_let_go_over_the_window_arrive() {
        unsafe { OleInitialize(None).unwrap() };
        let (over, got) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
        let to = got.clone();
        let own = Anywhere { window: Handle::default(), over: over.clone(), got: Box::new(move |p| to.lock().unwrap().extend(p)) };
        let t = IDropTarget::from(Target::new(Handle::default(), None, Box::new(own), false));
        let (at, keys) = (POINTL::default(), MODIFIERKEYS_FLAGS(0));
        let mut effect = DROPEFFECT_MOVE;
        let files = dragged(&[r"C:\made up\one.txt", r"C:\made up\zw\u{f6}lf"]);
        unsafe {
            t.DragEnter(&files, keys, at, &mut effect).unwrap();
            assert_eq!((effect, over.load(SeqCst)), (DROPEFFECT_COPY, true));
            t.DragLeave().unwrap();
            assert!(!over.load(SeqCst));
            t.DragEnter(&files, keys, at, &mut effect).unwrap();
            effect = DROPEFFECT_MOVE;
            t.Drop(&files, keys, at, &mut effect).unwrap();
            assert_eq!((effect, over.load(SeqCst)), (DROPEFFECT_COPY, false));
            assert_eq!(*got.lock().unwrap(), [PathBuf::from(r"C:\made up\one.txt"), PathBuf::from(r"C:\made up\zw\u{f6}lf")]);
            // Something that is no file.
            let none: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            t.DragEnter(&none, keys, at, &mut effect).unwrap();
            assert_eq!((effect, over.load(SeqCst)), (DROPEFFECT_NONE, false));
            t.Drop(&none, keys, at, &mut effect).unwrap();
        }
        assert_eq!(got.lock().unwrap().len(), 2);
    }

    /// Files of a program that lends them for longer than the drop takes. It counts what it hears.
    #[implement(IDataObject, IDataObjectAsyncCapability)]
    struct Lent {
        files: IDataObject,
        at_work: Arc<AtomicBool>,
        ended: Arc<Mutex<Vec<(u32, bool)>>>,
        done: Arc<AtomicBool>,
    }
    impl IDataObject_Impl for Lent_Impl {
        fn GetData(&self, f: *const FORMATETC) -> Result<STGMEDIUM> {
            unsafe { self.files.GetData(f) }
        }
        fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
            Err(DV_E_FORMATETC.into())
        }
        fn QueryGetData(&self, f: *const FORMATETC) -> HRESULT {
            unsafe { self.files.QueryGetData(f) }
        }
        fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
            DV_E_FORMATETC
        }
        fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
            Err(DV_E_FORMATETC.into())
        }
        fn EnumFormatEtc(&self, _: u32) -> Result<IEnumFORMATETC> {
            Err(DV_E_FORMATETC.into())
        }
        fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
            Err(DV_E_FORMATETC.into())
        }
        fn DUnadvise(&self, _: u32) -> Result<()> {
            Err(DV_E_FORMATETC.into())
        }
        fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
            Err(DV_E_FORMATETC.into())
        }
    }
    impl IDataObjectAsyncCapability_Impl for Lent_Impl {
        fn SetAsyncMode(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
        fn GetAsyncMode(&self) -> Result<BOOL> {
            Ok(true.into())
        }
        fn StartOperation(&self, _: Ref<IBindCtx>) -> Result<()> {
            self.at_work.store(true, SeqCst);
            Ok(())
        }
        fn InOperation(&self) -> Result<BOOL> {
            Ok(self.at_work.load(SeqCst).into())
        }
        fn EndOperation(&self, _: HRESULT, _: Ref<IBindCtx>, effect: u32) -> Result<()> {
            self.at_work.store(false, SeqCst);
            self.ended.lock().unwrap().push((effect, self.done.load(SeqCst)));
            Ok(())
        }
    }
    #[test]
    fn whoever_lends_files_hears_when_they_are_not_needed_any_more() {
        unsafe { OleInitialize(None).unwrap() };
        for (keys, effect) in [(MODIFIERKEYS_FLAGS(0), DROPEFFECT_NONE), (MK_CONTROL, DROPEFFECT_COPY)] {
            let heard = Heard::default();
            let done = heard.done.clone();
            let t = IDropTarget::from(Target::new(Handle::default(), None, Box::new(heard), true));
            let (at_work, ended) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
            let files: IDataObject = Lent { files: dragged(&[r"C:\made up\one.txt"]), at_work: at_work.clone(), ended: ended.clone(), done: done.clone() }.into();
            unsafe {
                let mut said = DROPEFFECT_COPY | DROPEFFECT_MOVE;
                t.DragEnter(&files, keys, POINTL::default(), &mut said).unwrap();
                t.Drop(&files, keys, POINTL::default(), &mut said).unwrap();
                assert_eq!(said, effect);
            }
            assert!(at_work.load(SeqCst) && !done.load(SeqCst), "it was not kept waiting, and knows that it has to keep the files");
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while ended.lock().unwrap().is_empty() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(*ended.lock().unwrap(), [(effect.0, true)], "once, after the work, and never as moved");
        }
    }
    #[test]
    fn whoever_waits_for_files_waits_also_if_the_program_is_to_end() {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            flag.store(true, SeqCst);
        });
        unsafe {
            PostQuitMessage(7);
            wait(&done);
            assert!(done.load(SeqCst), "not before the files were used");
            let mut m = MSG::default();
            assert!(PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool());
            assert_eq!((m.message, m.wParam.0), (WM_QUIT, 7), "the loop outside hears it afterwards");
        }
    }

    #[derive(Default)]
    struct Heard {
        all: Rc<RefCell<Vec<String>>>,
        done: Arc<AtomicBool>,
    }
    impl Taker for Heard {
        fn over(&self, h: &Held) -> Answer {
            self.all.borrow_mut().push(format!("over {} {:?}", h.files.len(), h.may));
            Answer { effect: if h.mods.ctrl { Effect::Copy } else { Effect::Move }, words: Some(("Move to %1", "Harbour".into())) }
        }
        fn left(&self) {
            self.all.borrow_mut().push("left".into());
        }
        fn dropped(&self, h: &Held) -> Option<Arc<AtomicBool>> {
            self.all.borrow_mut().push(format!("dropped {}", h.files.len()));
            let done = self.done.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(120));
                done.store(true, SeqCst);
            });
            Some(self.done.clone())
        }
    }
    #[test]
    fn whoever_gives_files_never_hears_that_they_were_moved() {
        unsafe { OleInitialize(None).unwrap() };
        let heard = Heard::default();
        let (all, done) = (heard.all.clone(), heard.done.clone());
        let t = IDropTarget::from(Target::new(Handle::default(), None, Box::new(heard), true));
        let (at, none) = (POINTL::default(), MODIFIERKEYS_FLAGS(0));
        let files = dragged(&[r"C:\made up\one.txt"]);
        let took = || std::mem::take(&mut *all.borrow_mut());
        let words = || unsafe {
            let f = FORMATETC { cfFormat: RegisterClipboardFormatW(CFSTR_DROPDESCRIPTION) as u16, ..FORMAT };
            let mut m = files.GetData(&f).unwrap();
            let s = (GlobalLock(m.u.hGlobal) as *const DROPDESCRIPTION).read_unaligned();
            let _ = GlobalUnlock(m.u.hGlobal);
            ReleaseStgMedium(&mut m);
            let text = |t: &[u16]| String::from_utf16_lossy(&t[..t.iter().position(|c| *c == 0).unwrap()]);
            let (kind, message, insert) = (s.r#type, s.szMessage, s.szInsert);
            (kind, text(&message), text(&insert))
        };
        unsafe {
            let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.DragEnter(&files, none, at, &mut effect).unwrap();
            assert_eq!((effect, took()), (DROPEFFECT_MOVE, vec!["over 1 May { copy: true, moves: true }".to_string()]));
            assert_eq!(words(), (DROPIMAGE_MOVE, "Move to %1".into(), "Harbour".into()));
            t.DragOver(MK_CONTROL, at, &mut effect).unwrap();
            assert_eq!((effect, words().0), (DROPEFFECT_COPY, DROPIMAGE_COPY));
            took();
            t.Drop(&files, none, at, &mut effect).unwrap();
            assert_eq!((effect, took().last().unwrap().as_str()), (DROPEFFECT_NONE, "dropped 1"));
            assert!(done.load(SeqCst), "the other one was kept waiting, since it does not know better");
            assert_eq!(words().0, DROPIMAGE_INVALID);
            // With the right button there would have to be a menu.
            effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.DragEnter(&files, MK_RBUTTON, at, &mut effect).unwrap();
            t.Drop(&files, none, at, &mut effect).unwrap();
            assert_eq!((effect, took()), (DROPEFFECT_NONE, vec!["left".to_string()]));
            // Mail attachments and pictures from a browser are no plain files.
            let other: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            effect = DROPEFFECT_COPY;
            t.DragEnter(&other, none, at, &mut effect).unwrap();
            assert_eq!((effect, took().len()), (DROPEFFECT_NONE, 0));
        }
    }
}
