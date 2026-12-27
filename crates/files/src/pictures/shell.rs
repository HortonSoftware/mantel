//! What Windows has for a file: the icon of its kind, its own icon, or what is in it. Only in the helper.
//!
//! Nothing here opens a file whose content is elsewhere, or anything on a server, also not by way of a shortcut or a `desktop.ini`: that
//! could take forever, download, or tell a stranger's server who is asking.
use super::helper::{Answer, Ask, What};
use super::LARGEST;
use crate::out::taken_as;
use crate::path::changed;
use crate::seen::Pixels;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::WindowsProgramming::GetPrivateProfileStringW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, RT_GROUP_ICON};

/// What Windows keeps ready. In every other size it would only shrink the next larger one.
const READY: [u32; 4] = [16, 32, 48, 256];
/// Not yet, but soon.
const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);
/// Read by codecs that come with Windows. They need no process of their own here, as we are one already, and so go side by side.
const PHOTOS: [&str; 13] = ["jpg", "jpeg", "jpe", "jfif", "png", "gif", "tif", "tiff", "bmp", "dib", "jxr", "wdp", "hdp"];
/// The keys of thumbnail handlers, and of those there were before them.
const HANDLERS: [PCWSTR; 2] = [w!("{e357fccd-a995-4576-b01f-234630154e96}"), w!("{BB2E617C-0920-11d1-9A0B-00C04FC2D6C1}")];

pub(super) fn answer(ask: &Ask) -> Answer {
    let icon = |p: Option<Pixels>| p.map_or(Answer::Nothing, Answer::Got);
    match &ask.what {
        What::Kind { ending, folder } => icon(kind(ending, *folder, ask.size)),
        What::Own(p) => icon(own(p, ask.size)),
        What::Thumb(p) => thumb(p, ask.size),
    }
}

fn wide(p: &Path) -> HSTRING {
    HSTRING::from(p)
}
fn text(b: &[u16]) -> OsString {
    OsString::from_wide(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

/// As the shell wants it: `C:\...`. `None` for servers and everything else that is no drive.
fn on_drive(p: &Path) -> Option<PathBuf> {
    let mut parts = p.components();
    let Some(Component::Prefix(x)) = parts.next() else { return None };
    let (Prefix::Disk(d) | Prefix::VerbatimDisk(d)) = x.kind() else { return None };
    parts.next().filter(|c| *c == Component::RootDir)?;
    Some(PathBuf::from(format!(r"{}:\", d as char)).join(parts.as_path()))
}
/// A drive in this PC that answers quickly.
fn is_here(p: &Path) -> bool {
    on_drive(p).and_then(|p| p.ancestors().last().map(wide)).is_some_and(|root| {
        // Removable, fixed, or in memory. The names are missing where one would look for them in the crate.
        // SAFETY: a text with its end.
        matches!(unsafe { GetDriveTypeW(&root) }, 2 | 3 | 6)
    })
}
/// Whether the folder really is on such a drive, and does not lead to a server by a link.
fn is_near(folder: &Path) -> bool {
    thread_local!(static LAST: RefCell<Option<(PathBuf, bool)>> = const { RefCell::new(None) });
    if let Some(near) = LAST.with_borrow(|l| l.as_ref().filter(|l| l.0 == folder).map(|l| l.1)) {
        return near;
    }
    let near = is_here(folder) && {
        // SAFETY: the handle is closed below, and the room is as large as is said. No access is asked for, only the name.
        unsafe {
            CreateFileW(&wide(folder), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).is_ok_and(|h| {
                let mut b = vec![0u16; 1 << 15];
                let n = GetFinalPathNameByHandleW(h, &mut b, VOLUME_NAME_DOS) as usize;
                let _ = CloseHandle(h);
                // A volume without a letter has no such name. It is a disk all the same.
                n == 0 || n > b.len() || is_here(Path::new(&text(&b[..n])))
            })
        }
    };
    LAST.set(Some((folder.to_owned(), near)));
    near
}
/// The path for the shell and the attributes, if it is here with all its content. It is not opened for that.
fn here(p: &Path) -> Option<(PathBuf, u32)> {
    // The shell would drop a dot or a space at the end of a name, and show another file.
    let p = on_drive(p).filter(|p| changed(p).is_none())?;
    let Some(folder) = p.parent() else { return is_here(&p).then_some((p, FILE_ATTRIBUTE_DIRECTORY.0)) };
    if !is_near(folder) {
        return None;
    }
    let mut d = WIN32_FIND_DATAW::default();
    // SAFETY: it writes into the structure, and the search is closed.
    unsafe {
        let _ = FindClose(FindFirstFileW(&wide(&p), &mut d).ok()?);
    }
    let a = d.dwFileAttributes;
    let away = (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0;
    // Symbolic links and junctions. Files of a cloud that are here carry other marks.
    let link = a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && [0xa000_000c, 0xa000_0003].contains(&d.dwReserved0);
    (a & away == 0 && !link).then_some((p, a))
}

fn kind(ending: &str, folder: bool, size: u32) -> Option<Pixels> {
    let path = HSTRING::from(if folder || ending.is_empty() { r"C:\-\-".into() } else { format!(r"C:\-\-.{ending}") });
    let attributes = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: calls into the shell with everything alive.
    let item: IShellItem = unsafe {
        let b = taken_as(WIN32_FIND_DATAW { dwFileAttributes: attributes.0, ..Default::default() }).ok()?;
        SHCreateItemFromParsingName(&path, &b).ok()?
    };
    if !READY.contains(&size) {
        if let Some(p) = place(&item, ending).and_then(|(file, index)| extract(&file, index, size)) {
            return Some(p);
        }
    }
    whole_icon(&item, size)
}
/// The file an icon is in, and which one of it.
fn place(item: &IShellItem, ending: &str) -> Option<(PathBuf, i32)> {
    let (mut b, mut index, mut flags) = ([0u16; 1024], 0, 0);
    // SAFETY: the room is as large as is said.
    unsafe {
        let x: IExtractIconW = item.BindToHandler(None, &BHID_SFUIObject).ok()?;
        x.GetIconLocation(GIL_FORSHELL, &mut b, &mut index, &mut flags).ok()?;
        if flags & (GIL_NOTFILENAME | GIL_SIMULATEDOC) == 0 {
            return Some((text(&b).into(), index));
        }
        if ending.is_empty() {
            return None;
        }
        let mut n = b.len() as u32;
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_DEFAULTICON, &HSTRING::from(format!(".{ending}")), None, Some(PWSTR(b.as_mut_ptr())), &mut n).ok().ok()?;
    }
    parse(&text(&b))
}
/// `file,3` or `file,-120`.
fn parse(s: &OsStr) -> Option<(PathBuf, i32)> {
    let mut b: Vec<u16> = s.encode_wide().collect();
    // The call is told of no length, and expects room for a path.
    b.resize(b.len().max(MAX_PATH as usize) + 1, 0);
    // SAFETY: a text with its end, and the room it wants. It is cut in place.
    let index = unsafe { PathParseIconLocationW(PWSTR(b.as_mut_ptr())) };
    let file = expand(&text(&b));
    (!file.as_os_str().is_empty()).then_some((file, index))
}
fn expand(s: &OsStr) -> PathBuf {
    let mut b = vec![0u16; 1 << 15];
    // SAFETY: as large as it says.
    match unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) } as usize {
        n if n > 0 && n <= b.len() => text(&b).into(),
        _ => s.into(),
    }
}
/// The largest size that an icon has, if that can be told. Asked for more, Windows would stretch it.
fn largest(file: &Path, index: i32) -> Option<u32> {
    // A side of 0 stands for 256. The entries of a file are longer than those in a program.
    let most = |b: &[u8], long: usize| {
        let n = u16::from_le_bytes([*b.get(4)?, *b.get(5)?]) as usize;
        b.get(6..)?.chunks_exact(long).take(n).map(|e| if e[0] == 0 { 256 } else { e[0] as u32 }).max()
    };
    let mut b = vec![];
    File::open(file).ok()?.take(6 + 16 * 256).read_to_end(&mut b).ok()?;
    if let [0, 0, 1 | 2, 0, ..] = b[..] {
        return most(&b, 16);
    }
    /// The number of the one that is looked for, counted down, and its name once it is there.
    struct Nth(i32, Option<Vec<u16>>, u16);
    unsafe extern "system" fn each(_: HMODULE, _: PCWSTR, name: PCWSTR, to: isize) -> BOOL {
        // SAFETY: it is ours, and lives through the walk. A small number stands for itself, and anything else is a text.
        unsafe {
            let n = &mut *(to as *mut Nth);
            if n.0 == 0 {
                if name.0 as usize >> 16 == 0 {
                    n.2 = name.0 as usize as u16;
                } else {
                    n.1 = Some(name.as_wide().iter().copied().chain([0]).collect());
                }
            }
            n.0 -= 1;
            BOOL::from(n.0 >= 0)
        }
    }
    // SAFETY: only its data is mapped, nothing in it runs, and it is let go of after the last look at them.
    unsafe {
        let m = LoadLibraryExW(&wide(file), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).ok()?;
        let mut nth = Nth(index, None, index.unsigned_abs() as u16);
        if index >= 0 {
            nth.2 = 0;
            let _ = EnumResourceNamesW(Some(m), RT_GROUP_ICON, Some(each), (&raw mut nth) as isize);
        }
        let name = nth.1.as_ref().map_or(PCWSTR(nth.2 as usize as _), |n| PCWSTR(n.as_ptr()));
        let found = (!name.is_null()).then(|| FindResourceW(Some(m), name, RT_GROUP_ICON)).filter(|f| !f.is_invalid());
        let side = found.and_then(|f| {
            let (long, at) = (SizeofResource(Some(m), f) as usize, LockResource(LoadResource(Some(m), f).ok()?) as *const u8);
            if at.is_null() {
                return None;
            }
            most(std::slice::from_raw_parts(at, long), 14)
        });
        let _ = FreeLibrary(m);
        side
    }
}
/// The icon in just this size, or in its largest one if that is smaller.
fn extract(file: &Path, index: i32, size: u32) -> Option<Pixels> {
    let size = size.min(largest(file, index).unwrap_or(size));
    let mut i = HICON::default();
    // SAFETY: the icon is ours, and is given back.
    unsafe {
        let r = SHDefExtractIconW(&wide(file), index, 0, Some(&mut i), None, size);
        if i.is_invalid() {
            return None;
        }
        let p = of_icon(i);
        let _ = DestroyIcon(i);
        p.filter(|_| r == S_OK)
    }
}
/// As Explorer has it, whatever it is made of.
fn whole_icon(item: &IShellItem, size: u32) -> Option<Pixels> {
    // SAFETY: the bitmap is ours, and is given back.
    unsafe {
        let f: IShellItemImageFactory = item.cast().ok()?;
        let mut tries = 0;
        let b = loop {
            match f.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_ICONONLY) {
                // The icons of packaged apps are still being loaded when the first one is asked for.
                Err(e) if e.code() == E_PENDING && tries < 50 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                b => break b.ok()?,
            }
        };
        let p = of_bitmap(b);
        let _ = DeleteObject(b.into());
        p.and_then(|p| settle(p, Alpha::Ready))
    }
}

fn own(path: &Path, size: u32) -> Option<Pixels> {
    let (path, attributes) = here(path)?;
    let item = || -> Option<IShellItem> {
        // SAFETY: a text with its end.
        unsafe { SHCreateItemFromParsingName(&wide(&path), None).ok() }
    };
    let Some(folder) = path.parent() else { return whole_icon(&item()?, size) };
    if attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        // Only with one of these does Windows look for it.
        if attributes & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM).0 == 0 {
            return None;
        }
        return named(&path.join("desktop.ini"), w!(".ShellClassInfo"), &path, size);
    }
    match super::ending(&path).as_str() {
        "url" => named(&path, w!("InternetShortcut"), folder, size),
        "lnk" => shortcut(&path, size, item),
        _ => extract(&path, 0, size).or_else(|| whole_icon(&item()?, size)),
    }
}
/// The icon that a file of settings names.
fn named(ini: &Path, section: PCWSTR, base: &Path, size: u32) -> Option<Pixels> {
    let (ini, _) = here(ini)?;
    let ini = wide(&ini);
    let get = |key: PCWSTR| {
        let mut b = vec![0u16; 2048];
        // SAFETY: as large as it says. It only reads.
        let n = unsafe { GetPrivateProfileStringW(section, key, None, Some(&mut b), &ini) } as usize;
        text(&b[..n])
    };
    let whole = get(w!("IconResource"));
    let (file, index) = if whole.is_empty() { (expand(&get(w!("IconFile"))), get(w!("IconIndex")).to_string_lossy().trim().parse().unwrap_or(0)) } else { parse(&whole)? };
    if file.as_os_str().is_empty() {
        return None;
    }
    // A name alone is beside it, or one of Windows. Joined to a whole path, it stays that path.
    let system = std::env::var_os("SystemRoot").map(|r| Path::new(&r).join("System32"));
    let (file, _) = [Some(base.to_owned()), system].into_iter().flatten().find_map(|f| here(&f.join(&file)))?;
    extract(&file, index, size)
}
fn shortcut(path: &Path, size: u32, item: impl Fn() -> Option<IShellItem>) -> Option<Pixels> {
    let (mut to, mut icon, mut index) = (vec![0u16; 1 << 15], vec![0u16; 1 << 15], 0);
    // SAFETY: the room is as large as is said. The shortcut is only read, and not resolved.
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&wide(path), STGM_READ).ok()?;
        let _ = l.GetPath(&mut to, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32);
        let _ = l.GetIconLocation(&mut icon, &mut index);
    }
    let (to, icon) = (expand(&text(&to)), expand(&text(&icon)));
    if !icon.as_os_str().is_empty() {
        let (file, _) = here(&icon)?;
        if let Some(p) = extract(&file, index, size) {
            return Some(p);
        }
    }
    if !to.as_os_str().is_empty() {
        let (file, attributes) = here(&to)?;
        if attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
            return own(&file, size).or_else(|| kind("", true, size));
        }
        let e = super::ending(&file);
        return if e == "exe" || e == "ico" { extract(&file, 0, size) } else { None }.or_else(|| kind(&e, false, size));
    }
    // It leads to no file: an app, or a part of the settings.
    whole_icon(&item()?, size)
}

/// Whether anything makes thumbnails for such files.
fn has_handler(ending: &str) -> bool {
    thread_local!(static KNOWN: RefCell<HashMap<String, bool>> = RefCell::default());
    if ending.is_empty() {
        return false;
    }
    if let Some(k) = KNOWN.with_borrow(|k| k.get(ending).copied()) {
        return k;
    }
    let dotted = HSTRING::from(format!(".{ending}"));
    let has = HANDLERS.iter().any(|key| {
        let (mut b, mut n) = ([0u16; 64], 64);
        // SAFETY: as large as it says.
        unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_SHELLEXTENSION, &dotted, *key, Some(PWSTR(b.as_mut_ptr())), &mut n) }.is_ok()
    });
    KNOWN.with_borrow_mut(|k| k.insert(ending.into(), has));
    has
}
fn thumb(path: &Path, size: u32) -> Answer {
    thread_local!(static CACHE: RefCell<Option<IThumbnailCache>> = const { RefCell::new(None) });
    let e = super::ending(path);
    if !has_handler(&e) {
        return Answer::Never;
    }
    let Some((path, _)) = here(path) else { return Answer::Nothing };
    // SAFETY: calls into the shell with everything alive. The bitmap belongs to the shared one, which outlives the reading.
    let made = || unsafe {
        let cache = match CACHE.with_borrow(Clone::clone) {
            Some(c) => c,
            None => {
                let c: IThumbnailCache = CoCreateInstance(&LocalThumbnailCache, None, CLSCTX_INPROC_SERVER)?;
                CACHE.set(Some(c.clone()));
                c
            }
        };
        let item: IShellItem = SHCreateItemFromParsingName(&wide(&path), None)?;
        let mut flags = WTS_EXTRACT | WTS_SCALETOREQUESTEDSIZE;
        if PHOTOS.contains(&e.as_str()) {
            flags |= WTS_EXTRACTINPROC;
        }
        let mut shared: Option<ISharedBitmap> = None;
        cache.GetThumbnail(&item, size, flags, Some(&mut shared), None, None)?;
        let shared = shared.ok_or(E_FAIL)?;
        let alpha = if shared.GetFormat().is_ok_and(|f| f == WTSAT_RGB) { Alpha::None } else { Alpha::Ready };
        Ok::<_, Error>(of_bitmap(shared.GetSharedBitmap()?).and_then(|p| settle(p, alpha)))
    };
    let busy = [WTS_E_EXTRACTIONTIMEDOUT, WTS_E_SURROGATEUNAVAILABLE, WTS_E_EXTRACTIONPENDING, ERROR_SHARING_VIOLATION.to_hresult(), ERROR_LOCK_VIOLATION.to_hresult()];
    match made() {
        Ok(p) => p.map_or(Answer::Nothing, Answer::Got),
        Err(e) if busy.contains(&e.code()) => Answer::Later,
        Err(_) => Answer::Nothing,
    }
}

/// The pixels as they are.
fn of_bitmap(b: HBITMAP) -> Option<Pixels> {
    // SAFETY: the structures know their sizes, and the room is as large as what is asked for.
    unsafe {
        let mut i = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut i).cast())) == 0 {
            return None;
        }
        let (width, height) = (i.bmWidth as u32, i.bmHeight.unsigned_abs());
        if !(1..=LARGEST).contains(&width) || !(1..=LARGEST).contains(&height) {
            return None;
        }
        let mut bytes = vec![0u8; width as usize * height as usize * 4];
        // Negative: the first line is the top one.
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width as i32, biHeight: -(height as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut head = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let got = GetDIBits(dc, b, 0, height, Some(bytes.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (got as u32 == height).then_some(Pixels { width, height, bytes, thumb: false })
    }
}
fn of_icon(i: HICON) -> Option<Pixels> {
    let mut info = ICONINFO::default();
    // SAFETY: both bitmaps are made for us, and are given back.
    let (color, mask) = unsafe {
        GetIconInfo(i, &mut info).ok()?;
        let both = (of_bitmap(info.hbmColor), of_bitmap(info.hbmMask));
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        both
    };
    let mut p = color?;
    // Old ones have no transparency, but a mask that is black where they are.
    if let Some(m) = mask.filter(|m| m.bytes.len() == p.bytes.len() && p.bytes.chunks_exact(4).all(|c| c[3] == 0)) {
        masked(&mut p, &m);
    }
    settle(p, Alpha::Straight)
}
fn masked(p: &mut Pixels, mask: &Pixels) {
    p.bytes.chunks_exact_mut(4).zip(mask.bytes.chunks_exact(4)).for_each(|(c, m)| if m[0] == 0 { c[3] = 255 } else { c.fill(0) });
}

#[derive(Clone, Copy, PartialEq)]
enum Alpha {
    /// What is there is no transparency.
    None,
    /// Said to be multiplied already.
    Ready,
    Straight,
}
/// Makes it premultiplied, whatever it was. `None` if nothing can be seen of it.
fn settle(mut p: Pixels, alpha: Alpha) -> Option<Pixels> {
    let mut all = p.bytes.chunks_exact(4);
    let empty = all.clone().all(|c| c[3] == 0);
    if empty && alpha != Alpha::None && all.clone().all(|c| c == [0; 4]) {
        return None;
    }
    if empty || alpha == Alpha::None {
        p.bytes.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    } else if alpha == Alpha::Straight || all.any(|c| c[..3].iter().any(|v| *v > c[3])) {
        p.bytes.chunks_exact_mut(4).for_each(|c| (0..3).for_each(|i| c[i] = ((c[i] as u32 * c[3] as u32 + 127) / 255) as u8));
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_of_all_kinds_ends_up_premultiplied() {
        let pixels = |b: &[u8]| Pixels { width: (b.len() / 4) as u32, height: 1, bytes: b.to_vec(), thumb: false };
        let p = |b: &[u8], a| settle(pixels(b), a).map(|p| p.bytes);
        assert_eq!(p(&[200, 100, 0, 128, 9, 9, 9, 0], Alpha::Straight), Some(vec![100, 50, 0, 128, 0, 0, 0, 0]));
        assert_eq!(p(&[200, 100, 0, 128], Alpha::Ready), Some(vec![100, 50, 0, 128]), "it only said so");
        assert_eq!(p(&[100, 50, 0, 128, 1, 1, 1, 255], Alpha::Ready), Some(vec![100, 50, 0, 128, 1, 1, 1, 255]));
        assert_eq!(p(&[10, 20, 30, 0, 0, 0, 0, 0], Alpha::Ready), Some(vec![10, 20, 30, 255, 0, 0, 0, 255]), "without any it is solid");
        assert_eq!(p(&[0; 8], Alpha::None), Some(vec![0, 0, 0, 255, 0, 0, 0, 255]), "a black photo is black");
        assert_eq!(p(&[0; 8], Alpha::Ready), None);
        let mut old = pixels(&[1, 2, 3, 0, 4, 5, 6, 0]);
        masked(&mut old, &pixels(&[0, 0, 0, 0, 255, 255, 255, 0]));
        assert_eq!(old.bytes, [1, 2, 3, 255, 0, 0, 0, 0], "an old icon, with its mask");
    }
    #[test]
    fn servers_are_not_here_and_drives_are_named_as_the_shell_wants_them() {
        for far in [r"\\server\share\a.exe", r"\\?\UNC\server\share\a.exe", r"\\.\pipe\a", "a.exe", r"C:a.exe", r"\a.exe", "http://a.b/c.ico"] {
            assert_eq!(on_drive(Path::new(far)), None, "{far}");
            assert!(here(Path::new(far)).is_none(), "{far}");
        }
        assert_eq!(on_drive(Path::new(r"\\?\C:\a\b.txt")), Some(r"C:\a\b.txt".into()));
        assert_eq!(on_drive(Path::new(r"C:\")), Some(r"C:\".into()));
        let windows = std::env::var_os("SystemRoot").unwrap();
        assert!(here(&Path::new(&windows).join("explorer.exe")).is_some_and(|(_, a)| a & FILE_ATTRIBUTE_DIRECTORY.0 == 0));
        assert!(here(&Path::new(&windows).join("no such file.exe")).is_none());
    }
    #[test]
    fn the_largest_size_of_an_icon_is_known() {
        let system = Path::new(&std::env::var_os("SystemRoot").unwrap()).to_owned();
        assert_eq!(largest(&system.join("explorer.exe"), 0), Some(256));
        assert_eq!(largest(&system.join(r"System32\imageres.dll"), -3), Some(256));
        assert_eq!(largest(&system.join(r"System32\imageres.dll"), 30_000), None);
        assert_eq!(largest(&system.join("win.ini"), 0), None);
    }
    #[test]
    fn places_of_icons_are_read_with_their_number() {
        let p = |s: &str| parse(s.as_ref());
        assert_eq!(p(r"C:\a b\c.dll,-12"), Some((r"C:\a b\c.dll".into(), -12)));
        assert_eq!(p(r"C:\c.ico"), Some((r"C:\c.ico".into(), 0)));
        assert_eq!(p(""), None);
        assert!(p("%SystemRoot%\\x.dll,3").is_some_and(|(f, i)| i == 3 && f.is_absolute()));
    }
}
