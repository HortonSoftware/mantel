//! Small dealings with Windows: a text for the clipboard, a file marked in its folder, and the window in which files are picked.

use mantel_kit::window::Handle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};

/// The clipboard wants a window as its owner. This one is only a place for messages and is never seen.
pub fn copy(text: &str) -> Result<()> {
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    // SAFETY: the window belongs to this thread and goes at the end.
    unsafe {
        let owner = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)?;
        let done = fill(owner, &bytes);
        let _ = DestroyWindow(owner);
        done
    }
}
fn fill(owner: HWND, bytes: &[u8]) -> Result<()> {
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        // Another program may have it open for a moment.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner)) {
            tries += 1;
            if tries == 10 {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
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
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
                let _ = GlobalFree(Some(h));
            })
        });
        let _ = CloseClipboard();
        done
    }
}

/// Opens the folder with the file marked. Explorer must not end with this module.
pub fn show(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path).is_err() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    // Explorer reads its own command line and wants the quotes exactly there. A path cannot have any itself.
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}

/// Lasts until the person has picked, so call it on a thread of its own.
pub fn pick(owner: Handle, folder: bool) -> Vec<PathBuf> {
    // SAFETY: COM is started and ended on this thread, and each string is freed once.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return vec![];
        }
        let picked = (|| {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let kind = if folder { FOS_PICKFOLDERS } else { FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST };
            d.SetOptions(d.GetOptions()? | kind | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT)?;
            d.Show(Some(owner.hwnd()))?;
            let all = d.GetResults()?;
            (0..all.GetCount()?)
                .map(|i| {
                    let name = all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let path = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
                    CoTaskMemFree(Some(name.0.cast()));
                    Ok(path)
                })
                .collect::<Result<Vec<_>>>()
        })();
        CoUninitialize();
        picked.unwrap_or_default()
    }
}
