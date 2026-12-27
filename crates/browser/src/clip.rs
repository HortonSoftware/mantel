//! Two small things for setting it up: a text for the clipboard, and a folder in Explorer.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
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

/// Explorer must not end with this module.
pub fn show(folder: &Path) -> std::io::Result<()> {
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", folder.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}
