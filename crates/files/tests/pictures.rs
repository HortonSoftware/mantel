//! The pictures with the program as their helper. Nothing is shown.
use mantel_files::pictures::{Limits, Real};
use mantel_files::seen::{Pictures, Pixels, Want};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

fn real(limits: Limits) -> Real {
    Real::with(env!("CARGO_BIN_EXE_mantel-files").into(), vec![("MANTEL_FILES_MADE".into(), "1".into())], limits, Arc::new(|| {}))
}
fn want(path: impl Into<PathBuf>, size: u32, thumb: bool) -> Want {
    Want { path: path.into(), folder: false, away: false, changed: 1, size, thumb }
}
fn quiet(r: &Real) {
    let end = Instant::now() + Duration::from_secs(60);
    while !r.quiet() {
        assert!(Instant::now() < end, "no end");
        std::thread::sleep(Duration::from_millis(1));
    }
}
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("mantel-files-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Red on the left and blue on the right. A PNG is clear in its upper half.
fn picture(to: &Path, w: u32, h: u32, seed: u32) {
    let png = to.extension().unwrap() == "png";
    let mut b = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = ((x ^ y).wrapping_mul(seed * 7 + 1) % 40) as u8;
            let a = if png && y < h / 2 { 0 } else { 255 };
            b.extend(if x < w / 2 { [v, v, 220, a] } else { [220, v, v, a] });
        }
    }
    // SAFETY: the buffer is as large as said.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let s = f.CreateStream().unwrap();
        s.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0).unwrap();
        let e = f.CreateEncoder(if png { &GUID_ContainerFormatPng } else { &GUID_ContainerFormatJpeg }, std::ptr::null()).unwrap();
        e.Initialize(&s, WICBitmapEncoderNoCache).unwrap();
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut()).unwrap();
        let frame = frame.unwrap();
        frame.Initialize(None).unwrap();
        frame.SetSize(w, h).unwrap();
        let from = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, &b).unwrap();
        frame.WriteSource(&from, std::ptr::null()).unwrap();
        frame.Commit().unwrap();
        e.Commit().unwrap();
    }
}
fn at(p: &Pixels, x: f32, y: f32) -> [u8; 4] {
    let i = ((p.height as f32 * y) as usize * p.width as usize + (p.width as f32 * x) as usize) * 4;
    p.bytes[i..i + 4].try_into().unwrap()
}
/// As large as it says, premultiplied, and there is something to see.
fn is_right(p: &Pixels) -> bool {
    let mut all = p.bytes.chunks_exact(4);
    p.bytes.len() == (p.width * p.height * 4) as usize && all.clone().all(|c| c[..3].iter().all(|v| *v <= c[3])) && all.any(|c| c[3] > 200)
}

#[test]
fn handlers_that_crash_or_hang_take_only_themselves_along() {
    let r = real(Limits { answer: Duration::from_millis(1500), ..Default::default() });
    let all: Vec<Want> = ["1.fine", "a.crash", "2.fine", "b.hang", "3.fine", "4.fine", "5.fine"].map(|n| want(format!(r"C:\-\{n}"), 32, true)).to_vec();
    r.want(all.clone());
    quiet(&r);
    for w in &all {
        let p = r.get(w).unwrap_or_else(|| panic!("{:?}", w.path));
        assert_eq!(p.width == 1, w.path.extension().unwrap() == "fine", "{:?}", w.path);
    }
}

#[test]
fn the_helper_goes_when_nothing_is_wanted() {
    let r = real(Limits { idle: Duration::from_millis(100), ..Default::default() });
    r.want(vec![want(r"C:\-\a.fine", 32, true)]);
    quiet(&r);
    let end = Instant::now() + Duration::from_secs(5);
    while r.running() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn icons_and_thumbnails_of_windows_are_right() {
    let s = Scratch::new("pictures");
    let r = real(Limits::default());
    let (jpg, png, bad) = (s.0.join("a.jpg"), s.0.join("b.png"), s.0.join("bad.jpg"));
    picture(&jpg, 800, 400, 1);
    picture(&png, 400, 400, 1);
    std::fs::write(&bad, "no picture").unwrap();
    // Internet shortcuts with an icon in Windows, and with one on a server.
    let url = |n: &str, icon: &str| {
        let p = s.0.join(n);
        std::fs::write(&p, format!("[InternetShortcut]\r\nURL=https://example.com/\r\nIconFile={icon}\r\nIconIndex=0\r\n")).unwrap();
        p
    };
    let (near, far) = (url("near.url", r"%SystemRoot%\explorer.exe"), url("far.url", r"\\server.invalid\share\a.ico"));
    let explorer = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
    let made = |n: &str, size| Want { folder: n == "x", ..want(Path::new(r"C:\-").join(n), size, false) };
    let mut all: Vec<Want> = ["x.txt", "x.zip", "x.jpg", "x.exe", "x.qqzz", "x"].iter().flat_map(|n| [16, 20, 24, 32, 40, 48, 64, 96, 256].map(|z| made(n, z))).collect();
    all.extend([want(&explorer, 24, false), want(&explorer, 256, false), want(&near, 24, false), want(&far, 24, false), made("x.url", 24)]);
    all.extend([&jpg, &png, &bad].map(|p| want(p, 96, true)));
    r.want(all.clone());
    quiet(&r);
    let get = |w: &Want| r.get(w).unwrap_or_else(|| panic!("{w:?}"));
    if let Some(to) = std::env::var_os("MANTEL_FILES_SHEET") {
        for (i, w) in all.iter().enumerate() {
            let p = get(w);
            std::fs::write(Path::new(&to).join(format!("{i}-{}x{}.raw", p.width, p.height)), &p.bytes).unwrap();
        }
    }
    for w in &all {
        let p = get(w);
        assert!(is_right(&p), "{w:?}");
        assert!(w.thumb || (p.width, p.height) == (w.size, w.size), "{w:?}: {} x {}", p.width, p.height);
    }
    assert_eq!(get(&want(&near, 24, false)), get(&want(&explorer, 24, false)));
    assert_eq!(get(&want(&far, 24, false)), get(&made("x.url", 24)), "no server is asked");
    let p = get(&want(&jpg, 96, true));
    assert_eq!((p.width, p.height), (96, 48));
    assert!(at(&p, 0.2, 0.5)[2] > 180 && at(&p, 0.8, 0.5)[0] > 180 && at(&p, 0.5, 0.5)[3] == 255);
    let p = get(&want(&png, 96, true));
    assert_eq!((at(&p, 0.5, 0.2), at(&p, 0.2, 0.8)[3]), ([0; 4], 255), "clear above, solid below");
    assert_eq!(get(&want(&bad, 96, true)), get(&made("x.jpg", 96)), "the icon of its kind");
}

/// An icon of one size, all red.
fn icon(to: &Path, side: u8) {
    let n = side as u32;
    let long = 40 + n * n * 4 + n.div_ceil(32) * 4 * n;
    let mut b = vec![0, 0, 1, 0, 1, 0, side, side, 0, 0, 1, 0, 32, 0];
    b.extend([long, 22, 40, n, n * 2].iter().flat_map(|v| v.to_le_bytes()));
    b.extend([1, 0, 32, 0]);
    b.extend([0u8; 24]);
    b.extend([0, 0, 220, 255].repeat((n * n) as usize));
    b.resize(22 + long as usize, 0);
    std::fs::write(to, b).unwrap();
}
#[test]
fn a_small_icon_is_not_stretched_and_a_picture_says_whether_it_is_the_content() {
    let s = Scratch::new("small");
    // This is not about how long Windows may take, and on a busy PC it takes longer.
    let r = real(Limits { answer: Duration::from_secs(60), first: Duration::from_secs(60), ..Limits::default() });
    let (small, jpg) = (s.0.join("small.ico"), s.0.join("a.jpg"));
    icon(&small, 32);
    picture(&jpg, 400, 400, 1);
    // Beside a photo with nearly the same name there is one that Windows would take for it.
    let odd = s.0.join("a.jpg.");
    std::fs::write(PathBuf::from(format!(r"\\?\{}", odd.display())), "x").unwrap();
    let all = [want(&small, 112, true), want(&small, 24, false), want(&jpg, 112, true), want(&odd, 112, true), want(r"C:\-\x.jpg", 112, false)];
    r.want(all.to_vec());
    quiet(&r);
    let get = |i: usize| r.get(&all[i]).unwrap_or_else(|| panic!("{:?}", all[i]));
    assert_eq!((get(0).width, get(1).width, get(0).thumb), (32, 24, false));
    assert!(at(&get(0), 0.5, 0.5)[2] > 200);
    assert!(get(2).thumb && !get(4).thumb);
    assert!(!get(3).thumb, "the other file is not shown for it");
    std::fs::remove_file(format!(r"\\?\{}", odd.display())).unwrap();
}

/// With where it leads and the icon it names.
fn shortcut(at: &Path, to: &str, icon: &str) {
    // SAFETY: calls into the shell with everything alive.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        // One that leads nowhere is made as well, only with an error.
        let _ = l.SetPath(&HSTRING::from(to));
        l.SetIconLocation(&HSTRING::from(icon), 0).unwrap();
        l.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(at), true).unwrap();
    }
}

#[test]
fn shortcuts_and_folders_have_the_icon_they_name_unless_it_is_on_a_server() {
    let s = Scratch::new("named");
    let r = real(Limits::default());
    let explorer = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
    let (e, far) = (explorer.to_str().unwrap(), r"\\server.invalid\share\a.ico");
    let link = |n: &str, to: &str, icon: &str| {
        shortcut(&s.0.join(n), to, icon);
        want(s.0.join(n), 24, false)
    };
    let folder = |n: &str, icon: &str| {
        let f = s.0.join(n);
        std::fs::create_dir(&f).unwrap();
        std::fs::write(f.join("desktop.ini"), format!("[.ShellClassInfo]\r\nIconResource={icon},0\r\n")).unwrap();
        // SAFETY: a text with its end.
        unsafe { SetFileAttributesW(&HSTRING::from(f.as_path()), FILE_ATTRIBUTE_SYSTEM).unwrap() };
        Want { folder: true, ..want(f, 24, false) }
    };
    let own = [link("program.lnk", e, ""), link("icon.lnk", s.0.to_str().unwrap(), e), folder("near", r"%SystemRoot%\explorer.exe")];
    let kind = [link("far.lnk", e, far), link("far too.lnk", far, ""), folder("far", far)];
    let plain = [want(&explorer, 24, false), want(r"C:\-\x.lnk", 24, false), Want { folder: true, ..want(r"C:\-\x", 24, false) }];
    let start = Instant::now();
    r.want([&own[..], &kind, &plain].concat());
    quiet(&r);
    assert!(start.elapsed() < Duration::from_secs(5), "nobody was waited for");
    let get = |w: &Want| r.get(w).unwrap_or_else(|| panic!("{w:?}"));
    own.iter().for_each(|w| assert!(get(w) == get(&plain[0]), "{w:?}"));
    kind.iter().for_each(|w| assert!(get(w) == get(&plain[if w.folder { 2 } else { 1 }]), "{w:?}"));
}

/// Numbers, with `--ignored --nocapture`.
#[test]
#[ignore = "measures"]
fn how_long_pictures_take() {
    let s = Scratch::new("measure");
    let files: Vec<PathBuf> = (0..200).map(|i| s.0.join(format!("{i}.jpg"))).collect();
    std::thread::scope(|t| {
        for (k, part) in files.chunks(25).enumerate() {
            t.spawn(move || part.iter().enumerate().for_each(|(i, f)| picture(f, 1600, 1200, (k * 25 + i) as u32)));
        }
    });
    // The second time Windows has them in its store.
    for round in 1..=2 {
        let r = real(Limits::default());
        let start = Instant::now();
        let icon = want(r"C:\-\a.txt", 32, false);
        r.want(vec![icon.clone()]);
        while r.get(&icon).is_none() {
            std::thread::sleep(Duration::from_micros(200));
        }
        println!("{round}: first icon {:?}", start.elapsed());
        let start = Instant::now();
        r.want(["pdf", "zip", "png", "mp4", "docx", "rs", "json", "exe", "dll", "log"].map(|e| want(format!(r"C:\-\a.{e}"), 24, false)).to_vec());
        quiet(&r);
        println!("{round}: ten more kinds {:?}", start.elapsed());
        let all: Vec<Want> = files.iter().map(|f| want(f, 128, true)).collect();
        let start = Instant::now();
        r.want(all.clone());
        println!("{round}: the wish itself {:?}", start.elapsed());
        let mut first = None;
        while !r.quiet() {
            first = first.or_else(|| all.iter().any(|w| r.get(w).is_some_and(|p| p.height == 96)).then(|| start.elapsed()));
            std::thread::sleep(Duration::from_micros(500));
        }
        println!("{round}: first thumbnail {first:?}, all 200 {:?}, {} KB kept", start.elapsed(), r.bytes() / 1024);
        assert!(all.iter().all(|w| r.get(w).is_some_and(|p| (p.width, p.height) == (128, 96))));
        let start = Instant::now();
        assert!(all.iter().all(|w| r.get(w).is_some()));
        println!("{round}: looking up 200 {:?}", start.elapsed());
    }
}

/// The first icon that comes from a packaged app is not ready when it is asked for, if others are asked for at the same time.
#[test]
fn every_kind_has_its_icon_from_a_new_helper_on() {
    for _ in 0..4 {
        let r = real(Limits::default());
        let folder = Want { folder: true, ..want(r"C:\-\a", 30, false) };
        r.want(vec![folder.clone()]);
        quiet(&r);
        let all: Vec<Want> = ["dll", "png", "csv", "json", "jpg", "txt"].map(|e| want(format!(r"C:\-\a.{e}"), 30, false)).to_vec();
        r.want(all.clone());
        quiet(&r);
        for w in all.iter().chain([&folder]) {
            assert!(r.get(w).is_some_and(|p| is_right(&p)), "{:?}", w.path);
        }
    }
}
