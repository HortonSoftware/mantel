//! Pictures as a pointer of Windows. They go through the format of `.cur` and `.ani` files, in memory, because only that knows movement.
//! Making one shows nothing.
use crate::draw::Image;
use windows::core::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Once around, in the sixtieths of a second that Windows counts in.
const ROUND: u32 = 72;

fn words(out: &mut Vec<u8>, all: &[u32]) {
    all.iter().for_each(|v| out.extend(v.to_le_bytes()));
}
fn shorts(out: &mut Vec<u8>, all: &[u16]) {
    all.iter().for_each(|v| out.extend(v.to_le_bytes()));
}
/// The picture and its mask, both from the bottom to the top.
fn bitmap(i: &Image) -> Vec<u8> {
    let (n, row) = (i.size as usize, i.size.div_ceil(32) as usize * 4);
    let mut out = Vec::with_capacity(40 + n * n * 4 + row * n);
    words(&mut out, &[40, i.size, i.size * 2]);
    shorts(&mut out, &[1, 32]);
    words(&mut out, &[0, (n * n * 4 + row * n) as u32, 0, 0, 0, 0]);
    i.bgra.chunks_exact(n * 4).rev().for_each(|r| out.extend(r));
    for r in i.bgra.chunks_exact(n * 4).rev() {
        let mut bits = vec![0u8; row];
        r.chunks_exact(4).enumerate().filter(|(_, p)| p[3] == 0).for_each(|(x, _)| bits[x / 8] |= 0x80 >> (x % 8));
        out.extend(bits);
    }
    out
}
/// A whole `.cur` file.
fn file(i: &Image) -> Vec<u8> {
    let b = bitmap(i);
    let mut out = vec![];
    shorts(&mut out, &[0, 2, 1]);
    // 0 means 256 or more; the picture itself says how large it is.
    let side = if i.size > 255 { 0 } else { i.size as u8 };
    out.extend([side, side, 0, 0]);
    shorts(&mut out, &[i.hot.0 as u16, i.hot.1 as u16]);
    words(&mut out, &[b.len() as u32, 22]);
    out.extend(b);
    out
}
/// What Windows makes a pointer of: a resource for a still one, and an `.ani` file for one that moves.
pub fn bytes(all: &[Image]) -> Vec<u8> {
    let mut out = vec![];
    if let [one] = all {
        shorts(&mut out, &[one.hot.0 as u16, one.hot.1 as u16]);
        out.extend(bitmap(one));
        return out;
    }
    let chunk = |name: &[u8], data: &[u8]| {
        let mut c = name.to_vec();
        words(&mut c, &[data.len() as u32]);
        c.extend(data);
        c.resize(c.len().next_multiple_of(2), 0);
        c
    };
    let n = all.len() as u32;
    let mut head = vec![];
    // The last one: the pictures are files of pointers.
    words(&mut head, &[36, n, n, 0, 0, 0, 0, (ROUND / n.max(1)).max(1), 1]);
    let mut frames = b"fram".to_vec();
    all.iter().for_each(|i| frames.extend(chunk(b"icon", &file(i))));
    let mut body = b"ACON".to_vec();
    body.extend(chunk(b"anih", &head));
    body.extend(chunk(b"LIST", &frames));
    out.extend(chunk(b"RIFF", &body));
    out
}
/// Whoever gets it has to destroy it.
pub fn make(all: &[Image]) -> Result<HCURSOR> {
    let size = all.first().ok_or_else(Error::empty)?.size as i32;
    // SAFETY: the bytes live through the call and Windows is told how many there are. A `Vec` of this size lies on whole words.
    unsafe { CreateIconFromResourceEx(&bytes(all), false, 0x0003_0000, size, size, LR_DEFAULTCOLOR) }.map(|i| HCURSOR(i.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{draw, Colours};
    use crate::shapes::{Shape, Style, ALL};
    use windows::Win32::Graphics::Gdi::*;

    /// One picture of a pointer, as Windows paints it on white.
    fn painted(c: HCURSOR, size: u32, step: u32) -> Vec<u8> {
        // SAFETY: everything made here is let go of again, and the pixels are as many as the picture has.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info =
                BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: size as i32, biHeight: -(size as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut p = std::ptr::null_mut();
            let b = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut p, None, 0).unwrap();
            let was = SelectObject(dc, b.into());
            let all = std::slice::from_raw_parts_mut(p as *mut u8, (size * size * 4) as usize);
            all.fill(255);
            DrawIconEx(dc, 0, 0, HICON(c.0), 0, 0, step, None, DI_NORMAL).unwrap();
            let _ = GdiFlush();
            let out = all.to_vec();
            SelectObject(dc, was);
            let _ = DeleteObject(b.into());
            let _ = DeleteDC(dc);
            out
        }
    }
    /// Makes pointers and looks at them. None of them is ever set.
    #[test]
    fn windows_takes_every_pointer_as_it_was_drawn() {
        for shape in ALL {
            for size in [32, 40, 72, 256, 384] {
                if size > 72 && !matches!(shape, Shape::Arrow | Shape::Wait) {
                    continue;
                }
                let all = draw(Style::Soft, shape, size, Colours::WHITE, false);
                let c = make(&all).unwrap();
                let mut i = ICONINFO::default();
                // SAFETY: the pointer is ours, and so are the two pictures that come with it.
                unsafe {
                    GetIconInfo(HICON(c.0), &mut i).unwrap();
                    let mut b = BITMAP::default();
                    GetObjectW(i.hbmMask.into(), size_of::<BITMAP>() as i32, Some((&raw mut b).cast()));
                    let _ = (DeleteObject(i.hbmMask.into()), DeleteObject(i.hbmColor.into()));
                    assert_eq!((b.bmWidth, i.xHotspot, i.yHotspot, i.fIcon.as_bool()), (size as i32, all[0].hot.0, all[0].hot.1, false), "{shape:?} at {size}");
                }
                for step in [0, all.len() / 2, all.len() - 1] {
                    let seen = painted(c, size, step as u32);
                    let far = seen
                        .chunks_exact(4)
                        .zip(all[step].bgra.chunks_exact(4))
                        .flat_map(|(s, w)| (0..3).map(move |i| s[i].abs_diff(((w[i] as u32 * w[3] as u32 + 255 * (255 - w[3] as u32)) / 255) as u8)));
                    assert!(far.max().unwrap() <= 3, "{shape:?} at {size}, step {step}");
                }
                // SAFETY: made above and used nowhere else.
                unsafe { DestroyCursor(c).unwrap() };
            }
        }
    }
}
