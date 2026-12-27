//! Where received things go. Nothing is written outside the chosen folder and nothing there is overwritten, whatever the other side
//! calls its files. Until all is there it lies under a name of ours, and goes away again if it does not get that far.

use crate::keys::{hex, random};
use crate::lock;
use crate::why::{hidden, Why};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// NTFS takes 255. The rest is for " (2)".
const LONGEST: usize = 200;
const DEEPEST: usize = 64;

/// One name, as Windows can take it and as it can be shown.
pub fn name(text: &str) -> String {
    let base = text.rsplit(['/', '\\']).next().unwrap_or_default();
    let good: String = base.chars().filter(|c| !hidden(*c)).map(|c| if "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    // Windows leaves dots and spaces at the end out, and then it would be another file.
    let good = good.trim().trim_end_matches(['.', ' ']);
    let mut good = shorten(good);
    if device(&good) {
        good.insert(0, '_');
    }
    if good.is_empty() {
        good = "received".into();
    }
    good
}
/// Keeps the ending, because it says what the file is.
fn shorten(name: &str) -> String {
    if name.len() <= LONGEST {
        return name.into();
    }
    let ending = name.rfind('.').map(|i| &name[i..]).filter(|e| e.len() <= 32).unwrap_or("");
    let mut end = LONGEST - ending.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", name[..end].trim_end_matches(['.', ' ']))
}
/// CON and the like are devices in every folder, whatever stands after a dot.
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

/// A path within a zip file, part by part. None: it wants to go somewhere else, so somebody is up to something.
pub fn inside(path: &str) -> Option<Vec<String>> {
    let bad = path.contains('\0') || path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':');
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    if bad || parts.is_empty() || parts.len() > DEEPEST || parts.iter().any(|p| p.trim_end() == "..") {
        return None;
    }
    Some(parts.into_iter().map(name).collect())
}

/// The same path in the form that may be longer than 260 characters and is taken as it is written.
pub fn long(path: &Path) -> PathBuf {
    let Ok(path) = std::path::absolute(path) else { return path.into() };
    let Some(Component::Prefix(p)) = path.components().next() else { return path };
    let text = path.as_os_str();
    match p.kind() {
        Prefix::Disk(_) => [r"\\?\".as_ref(), text].into_iter().collect::<std::ffi::OsString>().into(),
        Prefix::UNC(..) => match path.to_str().and_then(|p| p.strip_prefix(r"\\")) {
            Some(rest) => format!(r"\\?\UNC\{rest}").into(),
            None => path,
        },
        _ => path,
    }
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// How much may still be written there. None: Windows does not say, for example on some network drives.
pub fn free(folder: &Path) -> Option<u64> {
    let (path, mut n) = (wide(folder), 0);
    // SAFETY: the path ends in a zero, and both live through the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut n), None, None) }.ok()?;
    Some(n)
}

/// The Downloads folder, wherever the person has put it.
pub fn downloads() -> Option<PathBuf> {
    // SAFETY: Windows gives a string that ends in a zero, and it is freed once.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(windows::core::HSTRING::from_wide(p.as_wide()).to_os_string());
        CoTaskMemFree(Some(p.0.cast()));
        Some(path)
    }
}

/// The unfinished things that lie somewhere, on a list. If the program ends in between, the next one takes them away.
#[derive(Clone)]
pub struct Unfinished(Arc<Listed>);
struct Listed {
    file: PathBuf,
    all: Mutex<Vec<String>>,
    /// Those that an earlier program has left.
    old: Mutex<Vec<String>>,
}

impl Unfinished {
    /// `list` is a file of ours.
    pub fn new(list: PathBuf) -> Unfinished {
        let old = fs::read_to_string(&list).unwrap_or_default();
        // Whoever could change the list must not be able to delete anything with it.
        let old = old.lines().filter(|l| Path::new(l).is_absolute() && Path::new(l).file_name().and_then(|n| n.to_str()).is_some_and(ours));
        let old: Vec<String> = old.map(String::from).collect();
        let all = Unfinished(Arc::new(Listed { file: list, all: Mutex::new(old.clone()), old: Mutex::new(old) }));
        all.change(|_| ());
        all
    }
    /// Takes away what an earlier program has left. What does not go now stays on the list for the next time. A share that is not there
    /// can take long to say so.
    pub fn clear(&self) {
        let old = std::mem::take(&mut *lock(&self.0.old));
        for path in old {
            if remove(Path::new(&path)) {
                self.change(|all| all.retain(|p| *p != path));
            }
        }
    }
    fn change(&self, how: impl FnOnce(&mut Vec<String>)) {
        let mut all = lock(&self.0.all);
        how(&mut all);
        // Without the list something could be left lying, but that is no reason not to receive.
        let _ = if all.is_empty() { fs::remove_file(&self.0.file) } else { fs::write(&self.0.file, all.join("\n")) };
    }
    fn begin(&self, folder: &Path) -> Part {
        let path = long(folder).join(format!(".mantel-{}.part", hex(&random::<4>())));
        self.change(|all| all.extend(path.to_str().map(String::from)));
        Part { path, list: self.clone(), done: false }
    }
    /// A file for what comes in.
    pub fn file(&self, folder: &Path) -> io::Result<(Part, File)> {
        let p = self.begin(folder);
        let f = OpenOptions::new().read(true).write(true).create_new(true).open(&p.path)?;
        Ok((p, f))
    }
    /// A folder for what is unpacked.
    pub fn folder(&self, folder: &Path) -> io::Result<Part> {
        let p = self.begin(folder);
        fs::create_dir(&p.path)?;
        Ok(p)
    }
}
fn ours(name: &str) -> bool {
    let middle = name.strip_prefix(".mantel-").and_then(|n| n.strip_suffix(".part"));
    middle.is_some_and(|m| m.len() == 8 && m.bytes().all(|b| b.is_ascii_hexdigit()))
}
/// Whether it is gone for good.
fn remove(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path).is_ok(),
        Ok(_) => fs::remove_file(path).is_ok(),
        // With a drive that is not connected it only looks like that.
        Err(e) => e.kind() == io::ErrorKind::NotFound && path.ancestors().last().is_some_and(|root| fs::symlink_metadata(root).is_ok()),
    }
}

/// Something unfinished. It goes away with this, unless it got its name.
pub struct Part {
    path: PathBuf,
    list: Unfinished,
    done: bool,
}
impl Part {
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Gives it its name, or the next one that is free.
    pub fn finish(mut self, name: &str) -> io::Result<PathBuf> {
        let folder = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let from = wide(&self.path);
        let folders = self.path.is_dir();
        let (mut n, mut tries) = (1, 0);
        while n < 10_000 {
            let to = folder.join(numbered(name, n, folders));
            let to_wide = wide(&to);
            // Without a flag it does not replace anything, and that is decided by Windows, not by us looking before.
            // SAFETY: both end in a zero and live through the call.
            match unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to_wide.as_ptr()), MOVE_FILE_FLAGS(0)) } {
                Ok(()) => {
                    self.done = true;
                    return Ok(plain(to));
                }
                // For folders Windows says "access denied".
                Err(_) if fs::symlink_metadata(&to).is_ok() => n += 1,
                // The virus scanner looks at what is new, and as long as it does, a folder keeps its name.
                Err(e) if tries < 100 && [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION].iter().any(|b| b.to_hresult() == e.code()) => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}
impl Drop for Part {
    fn drop(&mut self) {
        // The virus scanner may have it open for a moment. If it takes longer, it stays on the list for the next start.
        let mut tries = 0;
        while !self.done && !remove(&self.path) {
            tries += 1;
            if tries == 10 {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let path = self.path.to_str().map(String::from);
        self.list.change(|all| all.retain(|p| Some(p) != path.as_ref()));
    }
}
/// As people and other programs write it.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(p) => match p.strip_prefix(r"UNC\") {
            Some(p) => format!(r"\\{p}").into(),
            None => p.into(),
        },
        None => path,
    }
}

/// "photo.jpg", "photo (2).jpg", …
pub fn numbered(name: &str, n: u32, folder: bool) -> String {
    match name.rfind('.').filter(|i| *i > 0 && !folder) {
        _ if n == 1 => name.into(),
        Some(i) => format!("{} ({n}){}", &name[..i], &name[i..]),
        None => format!("{name} ({n})"),
    }
}

/// The note that browsers put on a file from elsewhere, so that Windows asks before it starts a program. Only NTFS has a place for it.
pub fn mark(path: &Path) {
    let mut at = path.as_os_str().to_os_string();
    at.push(":Zone.Identifier");
    if let Ok(mut f) = File::create(at) {
        let _ = f.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

/// Whether there is room for this many bytes.
pub fn room(folder: &Path, bytes: u64) -> Result<(), Why> {
    // A disk without any space left makes trouble for everything else.
    const SPARE: u64 = 16 * 1024 * 1024;
    match free(folder) {
        Some(f) if f < bytes.saturating_add(SPARE) => Err(Why::Full),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own that goes away.
    pub struct Scratch(pub PathBuf);
    impl Scratch {
        pub fn new() -> Scratch {
            let p = std::env::temp_dir().join(format!("mantel-send-{}-{}", std::process::id(), hex(&random::<4>())));
            fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(long(&self.0));
        }
    }
    pub fn names(folder: &Path) -> Vec<String> {
        let mut all: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn wicked_names_become_harmless() {
        for (wicked, good) in [
            ("photo.jpg", "photo.jpg"),
            (r"..\..\Windows\evil.dll", "evil.dll"),
            ("../../evil", "evil"),
            (r"C:\evil.txt", "evil.txt"),
            ("C:evil.txt", "C_evil.txt"),
            ("note.txt:hidden", "note.txt_hidden"),
            ("..", "received"),
            (".", "received"),
            ("", "received"),
            ("a/", "received"),
            ("   ", "received"),
            ("a. . .", "a"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("Com1 .log", "_Com1 .log"),
            ("LPT³", "_LPT³"),
            ("CONTRACT", "CONTRACT"),
            ("COM10", "COM10"),
            ("a\0b\r\n\t.txt", "ab.txt"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("a?*<>|\"b", "a______b"),
            (".gitignore", ".gitignore"),
        ] {
            assert_eq!(name(wicked), good, "{wicked:?}");
        }
        let long = name(&format!("{}.jpeg", "ä".repeat(400)));
        assert!(long.len() <= LONGEST && long.ends_with("ä.jpeg"));
    }
    #[test]
    fn a_path_in_a_zip_file_stays_inside() {
        let parts = |p: &[&str]| Some(p.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(inside("a/b/c.txt"), parts(&["a", "b", "c.txt"]));
        assert_eq!(inside(r"a\.\b//c"), parts(&["a", "b", "c"]));
        assert_eq!(inside("a/NUL/b:c"), parts(&["a", "_NUL", "b_c"]));
        for bad in ["", "/", "/etc/x", r"\x", r"\\server\share\x", "C:/x", "c:x", "../x", "a/../../x", r"a\..\x", "a/.. /x", "a\0b", "./.", &"a/".repeat(65)] {
            assert_eq!(inside(bad), None, "{bad:?}");
        }
    }
    #[test]
    fn nothing_is_overwritten_and_halves_go_away() {
        let s = Scratch::new();
        let list = s.0.join("list");
        let to = s.0.join("to");
        fs::create_dir(&to).unwrap();
        fs::write(to.join("a.txt"), "old").unwrap();
        fs::create_dir(to.join("dir.d")).unwrap();
        let u = Unfinished::new(list.clone());
        let (p, mut f) = u.file(&to).unwrap();
        f.write_all(b"new").unwrap();
        drop(f);
        assert!(list.is_file());
        assert_eq!(p.finish("a.txt").unwrap(), to.join("a (2).txt"));
        assert_eq!(u.folder(&to).unwrap().finish("dir.d").unwrap(), to.join("dir.d (2)"));
        assert_eq!(fs::read_to_string(to.join("a.txt")).unwrap(), "old");
        drop(u.file(&to).unwrap());
        let half = u.folder(&to).unwrap();
        fs::write(half.path().join("x"), "x").unwrap();
        drop(half);
        assert_eq!(names(&to), ["a (2).txt", "a.txt", "dir.d", "dir.d (2)"]);
        assert!(!list.exists());

        // The program ended in the middle.
        let (p, f) = u.file(&to).unwrap();
        drop(f);
        let path = p.path().to_path_buf();
        fs::write(&list, format!("{}\n{}\n.mantel-00000000.part", fs::read_to_string(&list).unwrap(), to.join("a.txt").display())).unwrap();
        std::mem::forget(p);
        assert!(path.exists());
        Unfinished::new(list.clone()).clear();
        assert_eq!(names(&to), ["a (2).txt", "a.txt", "dir.d", "dir.d (2)"]);
        assert!(!list.exists());
    }
    #[test]
    fn a_half_that_does_not_go_away_is_not_forgotten() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = Scratch::new();
        let (list, to) = (s.0.join("list"), s.0.join("to"));
        fs::create_dir(&to).unwrap();
        let u = Unfinished::new(list.clone());
        let (p, f) = u.file(&to).unwrap();
        drop(f);
        // Somebody reads it and does not let it be deleted.
        let held = OpenOptions::new().read(true).share_mode(3).open(p.path()).unwrap();
        drop(p);
        assert_eq!((names(&to).len(), list.is_file()), (1, true));
        // The next start does not get it either, and what comes and goes meanwhile changes nothing about it.
        let u = Unfinished::new(list.clone());
        u.clear();
        drop(u.file(&to).unwrap());
        assert_eq!((names(&to).len(), list.is_file()), (1, true));
        drop(held);
        Unfinished::new(list.clone()).clear();
        assert_eq!((names(&to).len(), list.is_file()), (0, false));

        // A drive that is not there, and a folder that is gone from one that is.
        let letter = ('A'..='Z').rev().find(|l| fs::symlink_metadata(format!(r"\\?\{l}:\")).is_err()).unwrap();
        let away = format!(r"\\?\{letter}:\x\.mantel-00000000.part");
        fs::write(&list, format!("{away}\n{}", long(&s.0.join("gone").join(".mantel-00000001.part")).display())).unwrap();
        Unfinished::new(list.clone()).clear();
        assert_eq!(fs::read_to_string(&list).unwrap(), away);
    }
    /// As long as somebody has a file in it open, Windows does not let a folder have another name.
    #[test]
    fn a_folder_that_is_looked_at_gets_its_name_later() {
        let s = Scratch::new();
        let u = Unfinished::new(s.0.join("list"));
        let part = u.folder(&s.0).unwrap();
        fs::write(part.path().join("x"), "x").unwrap();
        let held = File::open(part.path().join("x")).unwrap();
        let t = std::thread::spawn(move || part.finish("done"));
        std::thread::sleep(Duration::from_millis(250));
        assert!(!t.is_finished());
        drop(held);
        assert_eq!(names(&t.join().unwrap().unwrap()), ["x"]);
    }
    #[test]
    fn a_disk_that_is_too_small_is_noticed_before() {
        let s = Scratch::new();
        assert_eq!(room(&s.0, 1), Ok(()));
        assert_eq!(room(&s.0, u64::MAX), Err(Why::Full));
        assert_eq!(Why::save(&io::Error::from_raw_os_error(112)), Why::Full);
        assert_eq!(Why::save(&io::ErrorKind::PermissionDenied.into()), Why::Save);
    }
    #[test]
    fn long_paths_and_shares_are_written_so_that_windows_takes_them() {
        assert_eq!(long(Path::new(r"C:\a\b")), Path::new(r"\\?\C:\a\b"));
        assert_eq!(long(Path::new(r"\\server\share\a")), Path::new(r"\\?\UNC\server\share\a"));
        assert_eq!(plain(r"\\?\UNC\server\share\a".into()), Path::new(r"\\server\share\a"));
        assert_eq!(plain(r"\\?\C:\a".into()), Path::new(r"C:\a"));
    }
}
