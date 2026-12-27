//! What leaves a window for other programs: the clipboard, and files that are pulled out with the mouse.
use crate::window::Handle;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize, CLIPBOARD_FORMAT, DROPEFFECT};
use windows::Win32::UI::Shell::{SHDoDragDrop, DROPFILES};

/// Files the way Explorer copies them, for `CF_HDROP`: a header, then the paths, each with a zero, then one more.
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
/// Puts this on the clipboard in place of what was there.
pub fn put(owner: Handle, format: CLIPBOARD_FORMAT, bytes: &[u8]) -> Result<()> {
    put_all(owner, &[(format, bytes)])
}
/// The same thing in several forms.
pub fn put_all(owner: Handle, forms: &[(CLIPBOARD_FORMAT, &[u8])]) -> Result<()> {
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    with_clipboard(owner, || unsafe {
        EmptyClipboard()?;
        for (format, bytes) in forms {
            let h = global(bytes)?;
            SetClipboardData(format.0 as u32, Some(HANDLE(h.0))).inspect_err(|_| {
                let _ = GlobalFree(Some(h));
            })?;
        }
        Ok(())
    })
}
/// While it is ours alone.
pub fn with_clipboard<T>(owner: Handle, f: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: closed again below.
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
        let done = f();
        CloseClipboard()?;
        done
    }
}
/// These bytes in memory that can be handed to another program. Whoever takes it frees it.
pub fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    // SAFETY: the memory is as large as what is written.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let to = GlobalLock(h) as *mut u8;
        if to.is_null() {
            let _ = GlobalFree(Some(h));
            return Err(Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}
/// Pulls out what `make` gives. Lasts until the person lets go. Called on the thread of the window, whose loop goes on inside.
pub fn drag(window: HWND, effects: DROPEFFECT, make: impl FnOnce() -> Result<IDataObject>) -> Result<()> {
    // SAFETY: undone below on the same thread, after everything that came from it is gone.
    unsafe {
        OleInitialize(None)?;
        let done = make().and_then(|d| SHDoDragDrop(Some(window), &d, None, effects)).map(drop);
        OleUninitialize();
        done
    }
}
