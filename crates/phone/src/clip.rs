//! Text on the clipboard. It is read and written only when the person has asked for that, here or on the phone.

use std::sync::Mutex;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub text: String,
    /// Whoever copied it did not want it to be seen or kept, such as a password.
    pub secret: bool,
}
impl Clip {
    /// Enough of it to know which one it is.
    pub fn about(&self) -> String {
        if self.secret {
            return String::new();
        }
        self.text.trim().chars().take(200).collect()
    }
}

pub trait Board: Send + Sync {
    /// None: there is no text.
    fn read(&self) -> Option<Clip>;
    fn write(&self, clip: &Clip) -> bool;
}

/// For tests.
#[derive(Default)]
pub struct Memory(pub Mutex<Option<Clip>>);
impl Board for Memory {
    fn read(&self) -> Option<Clip> {
        crate::lock(&self.0).clone()
    }
    fn write(&self, clip: &Clip) -> bool {
        *crate::lock(&self.0) = Some(clip.clone());
        true
    }
}

pub struct Windows;
/// Windows asks programs that keep what was copied to pass over it if one of these is there, or is 0.
/// https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats
const NOT_KEPT: [PCWSTR; 3] = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")];

impl Board for Windows {
    fn read(&self) -> Option<Clip> {
        with(|| {
            // SAFETY: the clipboard is open. The memory belongs to it and is only read while it is locked, up to its own size.
            unsafe {
                let text = bytes(CF_UNICODETEXT.0 as u32)?;
                let wide: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                let format = |n: usize| RegisterClipboardFormatW(NOT_KEPT[n]);
                let secret = IsClipboardFormatAvailable(format(0)).is_ok() || bytes(format(1)).is_ok_and(|b| b.len() >= 4 && b[..4] == [0; 4]);
                Ok(Clip { text: String::from_utf16_lossy(&wide), secret })
            }
        })
        .ok()
        .filter(|c| !c.text.is_empty())
    }
    fn write(&self, clip: &Clip) -> bool {
        // Windows ends its lines with both.
        let lines = clip.text.replace("\r\n", "\n").replace('\n', "\r\n");
        let text: Vec<u8> = lines.encode_utf16().filter(|c| *c != 0).chain([0]).flat_map(u16::to_le_bytes).collect();
        with(|| {
            // SAFETY: the clipboard is open and ours.
            unsafe {
                EmptyClipboard()?;
                if clip.secret {
                    for f in NOT_KEPT {
                        put(RegisterClipboardFormatW(f), &[0; 4])?;
                    }
                }
                put(CF_UNICODETEXT.0 as u32, &text)
            }
        })
        .is_ok()
    }
}

/// Does something while the clipboard is open. It wants a window as its owner; this one is only a place for messages and is never seen.
fn with<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: the window belongs to this thread and goes at the end, and what is opened is closed.
    unsafe {
        let owner = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)?;
        let done = open(owner).and_then(|()| {
            let done = f();
            let _ = CloseClipboard();
            done
        });
        let _ = DestroyWindow(owner);
        done
    }
}
unsafe fn open(owner: HWND) -> Result<()> {
    // Another program may have it open for a moment.
    let mut tries = 0;
    // SAFETY: the window is there.
    while let Err(e) = unsafe { OpenClipboard(Some(owner)) } {
        tries += 1;
        if tries == 10 {
            return Err(e);
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    Ok(())
}
unsafe fn bytes(format: u32) -> Result<Vec<u8>> {
    // SAFETY: as in `read`.
    unsafe {
        let h = HGLOBAL(GetClipboardData(format)?.0);
        let from = GlobalLock(h) as *const u8;
        if from.is_null() {
            return Err(Error::from_thread());
        }
        let all = std::slice::from_raw_parts(from, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        Ok(all)
    }
}
unsafe fn put(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let to = GlobalLock(h) as *mut u8;
        if to.is_null() {
            let _ = GlobalFree(Some(h));
            return Err(Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        let _ = GlobalUnlock(h);
        SetClipboardData(format, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
            let _ = GlobalFree(Some(h));
        })
    }
}
