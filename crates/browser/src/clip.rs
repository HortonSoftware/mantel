//! Small things for setting it up: a text for the clipboard, a folder in Explorer or on the pointer, and the browser.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_UNICODETEXT, DROPEFFECT_COPY};
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;

/// `owner` is a window of the thread that calls.
pub fn copy(owner: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        // Another program may have it open for a moment.
        if !(0..10).any(|_| {
            OpenClipboard(Some(owner)).is_ok() || {
                std::thread::sleep(Duration::from_millis(15));
                false
            }
        }) {
            return Err(Error::from_thread());
        }
        let done = EmptyClipboard().and_then(|()| {
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let to = GlobalLock(memory) as *mut u16;
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
                let _ = GlobalUnlock(memory);
            }
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0))).map(drop).inspect_err(|_| {
                let _ = GlobalFree(Some(memory));
            })
        });
        let _ = CloseClipboard();
        done
    }
}

/// The folder as it leaves Explorer when somebody drags it. Lasts until the person lets go.
pub fn drag(window: HWND, folder: &Path) -> Result<()> {
    use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
    use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHParseDisplayName};
    mantel_kit::out::drag(window, DROPEFFECT_COPY, || {
        let mut id = std::ptr::null_mut();
        // SAFETY: the list is freed once, after the array has made a copy of it.
        unsafe {
            SHParseDisplayName(&HSTRING::from(folder), None, &mut id, 0, None)?;
            let all = SHCreateShellItemArrayFromIDLists(&[id as *const _]);
            CoTaskMemFree(Some(id as _));
            all?.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
        }
    })
}

/// A new tab of this browser, with the text cursor where an address goes. It must not end with this module either.
pub fn new_tab(program: &Path) -> std::io::Result<()> {
    std::process::Command::new(program).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}

/// Explorer must not end with this module.
pub fn show(folder: &Path) -> std::io::Result<()> {
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", folder.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}
