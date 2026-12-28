//! Where files from the phone go. Nothing is written outside of the chosen folder and nothing there is overwritten, whatever the phone
//! calls its files. Until all is there it lies under a name of ours, and goes away again if it does not get that far. The rules are
//! those of `crates/send/src/place.rs`; a module does not depend on another one.

use crate::keep::{hex, random};
use crate::lock;
use crate::talk::Why;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// In bytes. NTFS takes 255 letters; the rest is for " (2)".
const LONGEST: usize = 200;

/// One name, as Windows can take it and as it can be shown.
pub fn name(text: &str) -> String {
    let base = text.rsplit(['/', '\\']).next().unwrap_or_default();
    let good: String = base.chars().filter(|c| !hidden(*c)).map(|c| if "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    // Windows leaves dots and spaces at the end out, and then it would be another file.
    let mut good = shorten(good.trim().trim_end_matches(['.', ' ']));
    if device(&good) {
        good.insert(0, '_');
    }
    if good.is_empty() {
        good = "received".into();
    }
    good
}
/// Characters that do not show, or turn round what stands after them: "photo[turn]gpj.exe" would look like a picture.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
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

/// The same path in the form that may be longer than 260 characters and is taken as it is written.
fn long(path: &Path) -> PathBuf {
    let Ok(path) = std::path::absolute(path) else { return path.into() };
    let Some(Component::Prefix(p)) = path.components().next() else { return path };
    match (p.kind(), path.to_str().and_then(|p| p.strip_prefix(r"\\"))) {
        (Prefix::Disk(_), _) => [r"\\?\".as_ref(), path.as_os_str()].into_iter().collect::<std::ffi::OsString>().into(),
        (Prefix::UNC(..), Some(rest)) => format!(r"\\?\UNC\{rest}").into(),
        _ => path,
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
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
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

/// Whether there is room for this many bytes. Some network drives do not say.
pub fn room(folder: &Path, bytes: u64) -> Result<(), Why> {
    // A disk without any space left makes trouble for everything else.
    const SPARE: u64 = 16 * 1024 * 1024;
    let (path, mut free) = (wide(folder), 0);
    // SAFETY: the path ends in a zero, and both live through the call.
    match unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), None, None) } {
        Ok(()) if free < bytes.saturating_add(SPARE) => Err(Why::Full),
        _ => Ok(()),
    }
}
pub fn why(e: &io::Error) -> Why {
    let full = [ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL].iter().any(|c| e.raw_os_error() == Some(c.0 as i32));
    if full || e.kind() == io::ErrorKind::StorageFull {
        Why::Full
    } else {
        Why::Failed
    }
}

/// The unfinished files that lie somewhere, on a list. If the program ends in between, the next one takes them away.
#[derive(Clone)]
pub struct Unfinished(Arc<(PathBuf, Mutex<Vec<String>>)>);

impl Unfinished {
    /// `list` is a file of ours. What an earlier program has left is on it, and goes with [`Unfinished::clear`].
    pub fn new(list: PathBuf) -> Unfinished {
        let old = fs::read_to_string(&list).unwrap_or_default();
        // Whoever could change the list must not be able to delete anything with it.
        let old = old.lines().filter(|l| Path::new(l).is_absolute() && Path::new(l).file_name().and_then(|n| n.to_str()).is_some_and(ours));
        let old = old.map(String::from).collect();
        Unfinished(Arc::new((list, Mutex::new(old))))
    }
    /// Before the first new one. What does not go now stays on the list for the next time.
    pub fn clear(&self) {
        let old = lock(&self.0 .1).clone();
        let left: Vec<String> = old.into_iter().filter(|p| !remove(Path::new(p))).collect();
        self.change(|all| *all = left);
    }
    fn change(&self, how: impl FnOnce(&mut Vec<String>)) {
        let mut all = lock(&self.0 .1);
        let before = all.clone();
        how(&mut all);
        if *all != before {
            // Without the list something could be left lying, but that is no reason not to receive.
            let _ = if all.is_empty() { fs::remove_file(&self.0 .0) } else { fs::write(&self.0 .0, all.join("\n")) };
        }
    }
    /// A file for what comes in.
    pub fn file(&self, folder: &Path) -> io::Result<(Part, File)> {
        let path = long(folder).join(format!(".mantel-{}.part", hex(&random::<4>()?)));
        self.change(|all| all.extend(path.to_str().map(String::from)));
        let part = Part { path, list: self.clone(), done: false };
        let file = OpenOptions::new().write(true).create_new(true).open(&part.path)?;
        Ok((part, file))
    }
}
fn ours(name: &str) -> bool {
    let middle = name.strip_prefix(".mantel-").and_then(|n| n.strip_suffix(".part"));
    middle.is_some_and(|m| m.len() == 8 && m.bytes().all(|b| b.is_ascii_hexdigit()))
}
/// Whether it is gone for good.
fn remove(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        // With a drive that is not connected it only looks like that.
        Err(e) => e.kind() == io::ErrorKind::NotFound && path.ancestors().last().is_some_and(|root| fs::symlink_metadata(root).is_ok()),
    }
}

/// An unfinished file. It goes away with this, unless it got its name.
pub struct Part {
    path: PathBuf,
    list: Unfinished,
    done: bool,
}
impl Part {
    /// The note that browsers put on a file from elsewhere, so that Windows asks before it starts a program. Only NTFS has a place for it.
    pub fn mark(&self) {
        let mut at = self.path.as_os_str().to_os_string();
        at.push(":Zone.Identifier");
        if let Ok(mut f) = File::create(at) {
            let _ = f.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n");
        }
    }
    /// Gives it its name, or the next one that is free.
    pub fn finish(mut self, name: &str) -> io::Result<PathBuf> {
        let folder = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let from = wide(&self.path);
        let (mut n, mut tries) = (1, 0);
        while n < 10_000 {
            let to = folder.join(numbered(name, n));
            let to_wide = wide(&to);
            // Without a flag it does not replace anything, and that is decided by Windows, not by us looking before.
            // SAFETY: both end in a zero and live through the call.
            match unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to_wide.as_ptr()), MOVE_FILE_FLAGS(0)) } {
                Ok(()) => {
                    self.done = true;
                    return Ok(plain(to));
                }
                Err(_) if fs::symlink_metadata(&to).is_ok() => n += 1,
                // The virus scanner looks at what is new.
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
        let mut tries = 0;
        while !self.done && !remove(&self.path) {
            tries += 1;
            if tries == 10 {
                // It stays on the list for the next start.
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let path = self.path.to_str().map(String::from);
        self.list.change(|all| all.retain(|p| Some(p) != path.as_ref()));
    }
}

/// "photo.jpg", "photo (2).jpg", …
fn numbered(name: &str, n: u32) -> String {
    match name.rfind('.').filter(|i| *i > 0) {
        _ if n == 1 => name.into(),
        Some(i) => format!("{} ({n}){}", &name[..i], &name[i..]),
        None => format!("{name} ({n})"),
    }
}

/// Opens a file, or shows it in its folder. Explorer does both, so that nothing ends together with this module, and whatever Windows
/// asks about files from elsewhere is asked.
pub fn open(path: &Path, folder: bool) -> Result<(), &'static str> {
    if !path.is_absolute() || !path.exists() {
        return Err("The file is not there any more.");
    }
    let line = format!("{}\"{}\"", if folder { "/select," } else { "" }, path.display());
    let done = std::process::Command::new("explorer.exe").raw_arg(line).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn();
    done.map(drop).map_err(|_| "Windows could not open it.")
}

/// What a file is, by its ending, for those that the phone can show. For others the phone goes by the ending itself.
pub fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/x-wav",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wicked_names_become_harmless() {
        for (wicked, good) in [
            ("photo.jpg", "photo.jpg"),
            (r"..\..\Windows\evil.dll", "evil.dll"),
            ("../../evil", "evil"),
            ("C:evil.txt", "C_evil.txt"),
            ("note.txt:hidden", "note.txt_hidden"),
            ("..", "received"),
            ("", "received"),
            ("a/", "received"),
            ("a. . .", "a"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("LPT³", "_LPT³"),
            ("CONTRACT", "CONTRACT"),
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
    fn halves_go_away_also_those_from_before() {
        let dir = std::env::temp_dir().join(format!("mantel-phone-land-{}", std::process::id()));
        let to = dir.join("to");
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("a.txt"), "old").unwrap();
        let names = || {
            let mut all: Vec<String> = fs::read_dir(&to).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        };
        let list = dir.join("unfinished.txt");
        let u = Unfinished::new(list.clone());
        let (p, mut f) = u.file(&to).unwrap();
        f.write_all(b"new").unwrap();
        drop(f);
        p.mark();
        assert_eq!(p.finish("a.txt").unwrap(), to.join("a (2).txt"));
        assert!(fs::read_to_string(to.join("a (2).txt:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        assert_eq!(fs::read_to_string(to.join("a.txt")).unwrap(), "old");
        drop(u.file(&to).unwrap());
        assert_eq!((names(), list.exists()), (vec!["a (2).txt".to_string(), "a.txt".into()], false));

        // The program ended in the middle, and somebody has written something else into the list.
        let (p, f) = u.file(&to).unwrap();
        drop(f);
        std::mem::forget(p);
        fs::write(&list, format!("{}\n{}", fs::read_to_string(&list).unwrap(), to.join("a.txt").display())).unwrap();
        assert_eq!(names().len(), 3);
        Unfinished::new(list.clone()).clear();
        assert_eq!((names().len(), list.exists()), (2, false));
        assert_eq!(room(&to, u64::MAX), Err(Why::Full));
        fs::remove_dir_all(&dir).unwrap();
    }
}
