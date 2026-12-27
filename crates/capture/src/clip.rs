//! The clipboard: a picture in the two forms that programs ask for, or a text.
use crate::shots::Picture;
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};

/// "sRGB" as a colour space of Windows.
const SRGB: u32 = u32::from_be_bytes(*b"sRGB");

/// What every Windows program understands: a header and the rows from the bottom up.
pub fn bitmap(p: &Picture) -> Vec<u8> {
    let head = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: p.w as i32,
        bV5Height: p.h as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: p.bgra.len() as u32,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: SRGB,
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let mut out = Vec::with_capacity(size_of_val(&head) + p.bgra.len());
    // The header is plain numbers without gaps.
    out.extend_from_slice(unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, size_of_val(&head)) });
    p.bgra.chunks_exact(p.w as usize * 4).rev().for_each(|row| out.extend_from_slice(row));
    out
}

/// `owner` is a window of the calling thread. `png` is the same picture as a file, which keeps better in browsers and chats.
pub fn picture(owner: HWND, p: &Picture, png: &[u8]) -> Result<()> {
    unsafe {
        let own = RegisterClipboardFormatW(w!("PNG"));
        fill(owner, &[(own, png), (CF_DIBV5.0 as u32, &bitmap(p))])
    }
}
pub fn text(owner: HWND, s: &str) -> Result<()> {
    let bytes: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    fill(owner, &[(CF_UNICODETEXT.0 as u32, &bytes)])
}
fn fill(owner: HWND, all: &[(u32, &[u8])]) -> Result<()> {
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
            all.iter().try_for_each(|(format, bytes)| {
                let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
                let to = GlobalLock(h) as *mut u8;
                if to.is_null() {
                    let _ = GlobalFree(Some(h));
                    return Err(Error::from_thread());
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
                let _ = GlobalUnlock(h);
                // From here on it belongs to the clipboard, unless that did not want it.
                SetClipboardData(*format, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
                    let _ = GlobalFree(Some(h));
                })
            })
        });
        CloseClipboard()?;
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_bitmap_for_the_clipboard_stands_on_its_head() {
        let b = bitmap(&Picture { w: 1, h: 2, bgra: vec![1, 2, 3, 255, 4, 5, 6, 255] });
        assert_eq!(b.len(), 124 + 8);
        assert_eq!(b[..4], 124u32.to_le_bytes());
        assert_eq!(b[124..], [4, 5, 6, 255, 1, 2, 3, 255]);
    }
}
