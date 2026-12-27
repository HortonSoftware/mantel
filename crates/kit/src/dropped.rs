//! Files that the person drags from Explorer or another program onto a window.
use crate::window::Handle;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::{POINT, POINTL, S_OK};
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

/// The window takes files for as long as this lives. Drop it before the window goes, on the thread of the window.
pub struct Files {
    window: Handle,
    over: Arc<AtomicBool>,
}
impl Files {
    /// `got` is called on the thread of the window with what was let go. It must be quick: the other program waits.
    pub fn onto(window: Handle, got: impl Fn(Vec<PathBuf>) + 'static) -> Result<Files> {
        let over = Arc::new(AtomicBool::new(false));
        // SAFETY: the thread is that of the window, and each call is undone in `drop`.
        unsafe {
            OleInitialize(None)?;
            // Draws the dragged picture under the pointer, as Explorer does. Without it only that is missing.
            let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
            let target = Target { window, helper, over: over.clone(), good: Cell::new(false), got: Box::new(got) };
            RegisterDragDrop(window.hwnd(), &IDropTarget::from(target)).inspect_err(|_| OleUninitialize())?;
        }
        Ok(Files { window, over })
    }
    /// Whether files are over the window right now.
    pub fn over(&self) -> bool {
        self.over.load(SeqCst)
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        // SAFETY: see `onto`.
        unsafe {
            let _ = RevokeDragDrop(self.window.hwnd());
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    window: Handle,
    helper: Option<IDropTargetHelper>,
    over: Arc<AtomicBool>,
    good: Cell<bool>,
    got: Box<dyn Fn(Vec<PathBuf>)>,
}
impl Target {
    fn effect(&self) -> DROPEFFECT {
        if self.good.get() {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
    fn lit(&self, on: bool) {
        self.good.set(on);
        if self.over.swap(on, SeqCst) != on {
            self.window.repaint();
        }
    }
}

const FORMAT: FORMATETC = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };

/// The files in it, or nothing if it is something else.
pub fn paths(d: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: the memory is only read, with the length Windows gives, and released once.
    unsafe {
        let Ok(mut m) = d.GetData(&FORMAT) else { return vec![] };
        let list = HDROP(m.u.hGlobal.0);
        let all = (0..DragQueryFileW(list, u32::MAX, None))
            .map(|i| {
                let mut name = vec![0; DragQueryFileW(list, i, None) as usize + 1];
                let n = DragQueryFileW(list, i, Some(&mut name)) as usize;
                PathBuf::from(HSTRING::from_wide(&name[..n]).to_os_string())
            })
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        ReleaseStgMedium(&mut m);
        all
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: COM gives a place for the answer.
        unsafe {
            // Some say no with a success that is not S_OK.
            self.lit(d.as_ref().is_some_and(|d| d.QueryGetData(&FORMAT) == S_OK));
            *out = self.effect();
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(self.window.hwnd(), d, &POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *out = self.effect();
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.lit(false);
        if let Some(h) = &self.helper {
            // SAFETY: nothing is handed over.
            let _ = unsafe { h.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            // Only ever a copy, or the other program would delete its own.
            *out = self.effect();
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        let all = d.as_ref().filter(|_| self.good.get()).map(paths).unwrap_or_default();
        self.lit(false);
        if !all.is_empty() {
            (self.got)(all);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;
    use windows::Win32::System::Memory::*;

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
        let t = Target { window: Handle::default(), helper: None, over: over.clone(), good: Cell::new(false), got: Box::new(move |p| to.lock().unwrap().extend(p)) };
        let t = IDropTarget::from(t);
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
}
