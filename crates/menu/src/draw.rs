//! Pictures of menu entries as pixels: bitmaps of all kinds, and what an entry paints itself.
use crate::entry::Pixels;
use std::ffi::c_void;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;

const LARGEST: i32 = 1024;

/// A bitmap that somebody has put beside an entry.
pub fn of_bitmap(b: HBITMAP) -> Option<Pixels> {
    // SAFETY: the structures know their sizes, and the room is as large as what is asked for.
    unsafe {
        let mut i = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut i).cast())) == 0 || !(1..=LARGEST).contains(&i.bmWidth) || !(1..=LARGEST).contains(&i.bmHeight) {
            return None;
        }
        let (w, h) = (i.bmWidth as u32, i.bmHeight as u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let mut head = header(i.bmWidth, i.bmHeight);
        let dc = CreateCompatibleDC(None);
        let got = GetDIBits(dc, b, 0, h, Some(bgra.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (got != 0).then(|| {
            settle(&mut bgra, i.bmBitsPixel == 32);
            Pixels { w, h, bgra }
        })
    }
}
fn header(w: i32, h: i32) -> BITMAPINFO {
    // Negative: the first line is the top one.
    BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() }
}
/// Makes it premultiplied, whatever it was. An old one without any transparency has the colour of its first corner for it.
fn settle(bgra: &mut [u8], deep: bool) {
    if deep && bgra.chunks_exact(4).any(|p| p[3] != 0) {
        if bgra.chunks_exact(4).any(|p| p[..3].iter().any(|c| *c > p[3])) {
            bgra.chunks_exact_mut(4).for_each(|p| (0..3).for_each(|i| p[i] = (p[i] as u16 * p[3] as u16 / 255) as u8));
        }
        return;
    }
    let ground = [bgra[0], bgra[1], bgra[2]];
    for p in bgra.chunks_exact_mut(4) {
        if p[..3] == ground {
            p.fill(0);
        } else {
            p[3] = 255;
        }
    }
}

/// What `paint` draws with GDI, which knows nothing of transparency. Painted on black and on white, the difference tells.
pub fn painted(w: i32, h: i32, paint: &mut dyn FnMut(HDC, RECT)) -> Option<Pixels> {
    if !(1..=LARGEST).contains(&w) || !(1..=LARGEST / 4).contains(&h) {
        return None;
    }
    let mut on = |ground: u8| -> Option<Vec<u8>> {
        // SAFETY: the bitmap belongs to us, is as large as it says, and is given back after everything has been drawn.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let b = CreateDIBSection(Some(dc), &header(w, h), DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let n = (w * h * 4) as usize;
            std::slice::from_raw_parts_mut(bits as *mut u8, n).fill(ground);
            let old = SelectObject(dc, b.into());
            let font = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
            SetBkMode(dc, TRANSPARENT);
            paint(dc, RECT { left: 0, top: 0, right: w, bottom: h });
            let _ = GdiFlush();
            let out = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
            SelectObject(dc, font);
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
            let _ = DeleteDC(dc);
            Some(out)
        }
    };
    let (black, white) = (on(0)?, on(255)?);
    let mut bgra = Vec::with_capacity(black.len());
    for (b, w) in black.chunks_exact(4).zip(white.chunks_exact(4)) {
        let a = 255 - (0..3).map(|i| w[i].saturating_sub(b[i])).max().unwrap_or(0);
        bgra.extend([b[0].min(a), b[1].min(a), b[2].min(a), a]);
    }
    bgra.chunks_exact(4).any(|p| p[3] != 0).then_some(Pixels { w: w as u32, h: h as u32, bgra })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::COLORREF;

    #[test]
    fn what_is_painted_with_gdi_gets_its_transparency_back() {
        let p = painted(8, 4, &mut |dc, r| unsafe {
            let brush = CreateSolidBrush(COLORREF(0x0000ff));
            FillRect(dc, &RECT { right: r.right / 2, ..r }, brush);
            let _ = DeleteObject(brush.into());
        })
        .unwrap();
        assert!(p.fits());
        assert_eq!((&p.bgra[..4], &p.bgra[28..32]), (&[0, 0, 255, 255][..], &[0, 0, 0, 0][..]));
        assert_eq!(painted(8, 4, &mut |_, _| {}), None, "nothing was painted");
        assert_eq!(painted(0, 4, &mut |_, _| {}), None);
    }
    #[test]
    fn bitmaps_of_all_kinds_end_up_premultiplied() {
        let mut straight = [200, 100, 0, 128, 0, 0, 0, 0];
        settle(&mut straight, true);
        assert_eq!(straight, [100, 50, 0, 128, 0, 0, 0, 0]);
        let mut old = [255, 255, 255, 0, 10, 20, 30, 0];
        settle(&mut old, true);
        assert_eq!(old, [0, 0, 0, 0, 10, 20, 30, 255], "without transparency the first corner is the ground");
        let good = [100, 50, 0, 128, 1, 1, 1, 255];
        let mut same = good;
        settle(&mut same, true);
        assert_eq!(same, good);
    }
}
