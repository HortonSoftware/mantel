//! The icon of a window, for the preview: what the window itself has, else its class, else its program. An app of the Store has it in the
//! folder of all apps. Everything here may take a moment, or as long as a disk needs to wake up, so a [`Finder`] does it on a thread of its own.
use crate::engine::Id;
use mantel_kit::compose::Bitmap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// So long a window may take to answer, in milliseconds. A program that is just starting is not slower to show for it: its class is asked next.
const PATIENCE: u32 = 40;
/// Not yet, but soon.
const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);
/// Nobody has a larger icon.
const LARGEST: u32 = 1024;

type Found = (Id, Option<(u32, u32, Vec<u8>)>);
/// Looks for icons while others draw. One that takes long only keeps the next ones waiting.
pub struct Finder {
    to: Sender<(Id, u32)>,
    from: Receiver<Found>,
}
impl Finder {
    /// This thread gets a `WM_APP` for each.
    pub fn start(thread: u32) -> Finder {
        let ((to, asks), (tell, from)) = (channel::<(Id, u32)>(), channel::<Found>());
        // Without it there are no icons, and all else goes on. It ends once nobody asks any more, and nobody waits for that.
        let _ = std::thread::Builder::new().name("mantel icons".into()).spawn(move || {
            // SAFETY: no pointers. The thread uses the shell, and ends with it.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            for (id, size) in asks {
                // Only the pixels go over to the other thread.
                let b = find(id, size).and_then(|b| Rc::try_unwrap(b).ok()).map(|b| (b.w, b.h, b.bgra));
                if tell.send((id, b)).is_err() {
                    return;
                }
                // SAFETY: no pointers.
                let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
            }
        });
        Finder { to, from }
    }
    pub fn ask(&self, id: Id, size: u32) {
        let _ = self.to.send((id, size));
    }
    /// Those that were looked for, also in vain.
    pub fn found(&self) -> impl Iterator<Item = (Id, Option<Rc<Bitmap>>)> + '_ {
        self.from.try_iter().map(|(id, b)| (id, b.map(|(w, h, px)| Bitmap::new(w, h, px))))
    }
}

/// In about this size, in pixels. None: it has none, or its program hangs.
pub fn find(id: Id, size: u32) -> Option<Rc<Bitmap>> {
    let w = HWND(id as *mut c_void);
    // SAFETY: no pointers but the buffer, which knows its size.
    let class = unsafe {
        if !IsWindow(Some(w)).as_bool() || IsHungAppWindow(w).as_bool() {
            return None;
        }
        let mut b = [0u16; 64];
        let n = GetClassNameW(w, &mut b) as usize;
        String::from_utf16_lossy(&b[..n])
    };
    // The frame around an app of the Store is a program of Windows. The app stands in what the frame says of itself.
    if class == "ApplicationFrameWindow" {
        return says(w).and_then(|app| of_app(&app, size));
    }
    let own = of_window(w);
    if own.as_ref().is_some_and(|o| o.w >= size) {
        return own;
    }
    // Windows mostly have a small one, and their program the same in large.
    match (own, of_process(w, size)) {
        (Some(o), Some(p)) if p.w > o.w && alike(&o, &p) => Some(p),
        (Some(o), _) => Some(o),
        (None, p) => p,
    }
}

/// The largest that it or its class has. They belong to its program and are not given back.
fn of_window(w: HWND) -> Option<Rc<Bitmap>> {
    let mut patient = true;
    let mut ask = |kind: u32| {
        let mut i = 0usize;
        // SAFETY: the number lives through the call.
        let answered = patient && unsafe { SendMessageTimeoutW(w, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, PATIENCE, Some(&mut i)) }.0 != 0;
        // One that is busy is not asked a second time.
        patient = answered;
        of_icon(HICON(i as *mut c_void))
    };
    // SAFETY: no pointers.
    let class = |which| of_icon(HICON(unsafe { GetClassLongPtrW(w, which) } as *mut c_void));
    ask(ICON_BIG).or_else(|| class(GCLP_HICON)).or_else(|| ask(ICON_SMALL2)).or_else(|| class(GCLP_HICONSM))
}
/// The app that a window says it belongs to.
fn says(w: HWND) -> Option<String> {
    // SAFETY: what it gives is counted, and the text is ours.
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(w).ok()?;
        let v = s.GetValue(&PKEY_AppUserModel_ID).ok()?;
        Some(v.to_string()).filter(|s| !v.is_empty() && !s.is_empty())
    }
}
fn of_process(w: HWND, size: u32) -> Option<Rc<Bitmap>> {
    // SAFETY: the handle is closed, and the buffers know their sizes.
    let (app, path) = unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let app = (GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS).then(|| text(&b));
        let mut n = b.len() as u32;
        let path = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).map(|()| text(&b[..n as usize]));
        let _ = CloseHandle(p);
        (app, path.unwrap_or_default())
    };
    app.and_then(|a| of_app(&a, size)).or_else(|| of_program(&path, size))
}
/// The first one in the file of a program. One on a server is not opened, as that could take long.
pub fn of_program(path: &str, size: u32) -> Option<Rc<Bitmap>> {
    if path.as_bytes().get(1..3) != Some(br":\") {
        return None;
    }
    let mut i = HICON::default();
    // SAFETY: the icon is ours, and is given back.
    unsafe {
        let _ = SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut i), None, size);
        let b = of_icon(i);
        if !i.is_invalid() {
            let _ = DestroyIcon(i);
        }
        b
    }
}
/// What Windows shows for a packaged app. Its name is `package!app`; whatever else a window says of itself could lead anywhere.
fn of_app(app: &str, size: u32) -> Option<Rc<Bitmap>> {
    if !app.contains('!') || app.contains(['\\', '/', ':']) {
        return None;
    }
    // SAFETY: the bitmap is ours, and is given back.
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{app}")), None).ok()?;
        let mut tries = 0;
        let b = loop {
            match f.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_ICONONLY) {
                // It is still being loaded when it is asked for the first time.
                Err(e) if e.code() == E_PENDING && tries < 10 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                b => break b.ok()?,
            }
        };
        let p = pixels(b);
        let _ = DeleteObject(b.into());
        let (w, h, px) = p?;
        Some(Bitmap::new(w, h, settle(px, None, true)?))
    }
}

/// Bytes as they are, the top line first.
fn pixels(b: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    // SAFETY: the structures know their sizes, and the room is as large as what is asked for.
    unsafe {
        let mut i = BITMAP::default();
        if b.is_invalid() || GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut i).cast())) == 0 {
            return None;
        }
        let (w, h) = (i.bmWidth.unsigned_abs(), i.bmHeight.unsigned_abs());
        if !(1..=LARGEST).contains(&w) || !(1..=LARGEST).contains(&h) {
            return None;
        }
        let mut px = vec![0u8; w as usize * h as usize * 4];
        // Negative: the first line is the top one.
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut head = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let got = GetDIBits(dc, b, 0, h, Some(px.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (got as u32 == h).then_some((w, h, px))
    }
}
fn of_icon(i: HICON) -> Option<Rc<Bitmap>> {
    if i.is_invalid() {
        return None;
    }
    let mut info = ICONINFO::default();
    // SAFETY: both bitmaps are made for us, and are given back.
    let (color, mask) = unsafe {
        GetIconInfo(i, &mut info).ok()?;
        let both = (pixels(info.hbmColor), pixels(info.hbmMask));
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        both
    };
    let (w, h, px) = color?;
    Some(Bitmap::new(w, h, settle(px, mask.map(|m| m.2), false)?))
}
/// Premultiplied, whatever it was. Old icons have no transparency but a mask, which is black where they are. `ready`: said to be
/// premultiplied, which is not always true. None if nothing can be seen of it.
fn settle(mut px: Vec<u8>, mask: Option<Vec<u8>>, ready: bool) -> Option<Vec<u8>> {
    if px.chunks_exact(4).all(|c| c[3] == 0) {
        match mask.filter(|m| m.len() == px.len()) {
            Some(m) => px.chunks_exact_mut(4).zip(m.chunks_exact(4)).for_each(|(c, m)| if m[0] == 0 { c[3] = 255 } else { c.fill(0) }),
            None if px.iter().all(|v| *v == 0) => return None,
            None => px.chunks_exact_mut(4).for_each(|c| c[3] = 255),
        }
    } else if !ready || px.chunks_exact(4).any(|c| c[..3].iter().any(|v| *v > c[3])) {
        px.chunks_exact_mut(4).for_each(|c| (0..3).for_each(|i| c[i] = ((c[i] as u32 * c[3] as u32 + 127) / 255) as u8));
    }
    px.chunks_exact(4).any(|c| c[3] != 0).then_some(px)
}

/// Whether two show the same, though not in the same size. A web app in a window of its own has another one than the browser that runs it.
fn alike(a: &Bitmap, b: &Bitmap) -> bool {
    const SIDE: u32 = 8;
    let small = |b: &Bitmap| {
        let mut out = vec![];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let part = |i: u32, all: u32| (i * all / SIDE)..((i + 1) * all / SIDE).max(i * all / SIDE + 1).min(all);
                let (mut sum, mut n) = ([0u32; 4], 0);
                for y in part(y, b.h) {
                    for x in part(x, b.w) {
                        let at = ((y * b.w + x) * 4) as usize;
                        (0..4).for_each(|c| sum[c] += u32::from(b.bgra[at + c]));
                        n += 1;
                    }
                }
                out.extend(sum.map(|s| (s / n.max(1)) as i32));
            }
        }
        out
    };
    if a.w.min(a.h) < SIDE || b.w.min(b.h) < SIDE {
        return false;
    }
    let (a, b) = (small(a), small(b));
    let off: i32 = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum();
    // The small ones are often drawn a little differently.
    off / (a.len() as i32) < 26
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_end_up_premultiplied_whatever_they_were() {
        assert_eq!(settle(vec![200, 100, 0, 128, 9, 9, 9, 0], None, false), Some(vec![100, 50, 0, 128, 0, 0, 0, 0]));
        assert_eq!(settle(vec![100, 50, 0, 128], None, true), Some(vec![100, 50, 0, 128]));
        assert_eq!(settle(vec![200, 100, 0, 128], None, true), Some(vec![100, 50, 0, 128]), "it only said so");
        assert_eq!(settle(vec![1, 2, 3, 0, 4, 5, 6, 0], Some(vec![0, 0, 0, 0, 255, 255, 255, 0]), false), Some(vec![1, 2, 3, 255, 0, 0, 0, 0]), "an old one with its mask");
        assert_eq!(settle(vec![0; 8], None, true), None, "nothing to see");
    }
    #[test]
    fn icons_of_two_sizes_are_known_to_be_the_same() {
        let disc = |side: u32, c: [u8; 4]| {
            let m = side as f32 / 2.0;
            let px = (0..side * side).flat_map(|i| if ((i % side) as f32 + 0.5 - m).hypot((i / side) as f32 + 0.5 - m) < m { c } else { [0; 4] });
            Bitmap::new(side, side, px.collect())
        };
        let (blue, red) = ([240, 120, 20, 255], [30, 40, 230, 255]);
        assert!(alike(&disc(32, blue), &disc(96, blue)));
        assert!(alike(&disc(32, blue), &disc(45, blue)));
        assert!(!alike(&disc(32, blue), &disc(96, red)));
        assert!(!alike(&disc(32, blue), &Bitmap::new(4, 4, vec![255; 64])));
    }
    #[test]
    fn icons_are_taken_from_programs_of_this_computer_only() {
        let windows = std::env::var("SystemRoot").unwrap();
        let b = of_program(&format!(r"{windows}\explorer.exe"), 56).expect("it has one");
        assert_eq!((b.w, b.h), (56, 56));
        for no in [r"\\server\share\a.exe", "a.exe", "", r"C:\no such file.exe"] {
            assert!(of_program(no, 56).is_none(), "{no}");
        }
        for no in [r"..\a!b", "x", "http://a/b!c"] {
            assert!(of_app(no, 56).is_none(), "{no}");
        }
        assert!(find(0, 56).is_none());
    }
}
