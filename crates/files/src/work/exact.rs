//! The file that was meant and no other one.
//!
//! Windows changes some paths when it gets them as text: a dot or a space at the end of a name goes, and `x.` is then `x`. So everything is
//! looked at here by a form of the path that nothing changes, and remembered by the number that the disk gives it. Windows' own object for
//! it is only used if that leads to the same number. Paths that would be changed are refused.
use crate::path::{changed, whole};
use crate::words::plain;
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};

/// What something was when it was looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// Of the drive and of the file on it. Stays when it is renamed or moved on the drive. Some servers have none.
    pub id: Option<(u64, u128)>,
    pub folder: bool,
    /// A symbolic link or a junction.
    pub link: bool,
    /// 0 for a folder, as is the time: it changes with everything that happens inside.
    pub size: u64,
    pub changed: u64,
}
impl Mark {
    /// The same file, whatever has been written to it since.
    pub fn is(&self, other: &Mark) -> bool {
        self.folder == other.folder
            && self.link == other.link
            && match (self.id, other.id) {
                (Some(a), Some(b)) => a == b,
                _ => (self.size, self.changed) == (other.size, other.changed),
            }
    }
}

pub fn quoted(name: &OsStr) -> String {
    format!("\u{201c}{}\u{201d}", plain(name))
}
pub fn named(path: &Path) -> String {
    quoted(path.file_name().unwrap_or(path.as_os_str()))
}
/// What Windows says, without a full stop too many.
pub fn says(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(n) => windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(n as u32)).message().trim().trim_end_matches('.').to_string(),
        None => e.to_string(),
    }
}

/// Nothing in this form is changed by Windows, and it may be long.
pub fn exact(path: &Path) -> PathBuf {
    let text = path.as_os_str();
    let bytes = text.as_encoded_bytes();
    if bytes.starts_with(br"\\?\") {
        return path.into();
    }
    let mut out = OsString::from(r"\\?\");
    if bytes.starts_with(br"\\") {
        out.push("UNC");
        let units: Vec<u16> = text.encode_wide().skip(1).collect();
        out.push(OsString::from_wide(&units));
    } else {
        out.push(text);
    }
    out.into()
}
/// Takes such a form back, and refuses what Windows would take for another path.
pub fn normal(path: &Path) -> Result<PathBuf, String> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    let (long, unc): (Vec<u16>, Vec<u16>) = (r"\\?\".encode_utf16().collect(), r"\\?\UNC\".encode_utf16().collect());
    let path = if units.starts_with(&unc) {
        let mut p = OsString::from(r"\\");
        p.push(OsString::from_wide(&units[unc.len()..]));
        PathBuf::from(p)
    } else if units.starts_with(&long) {
        PathBuf::from(OsString::from_wide(&units[long.len()..]))
    } else {
        path.into()
    };
    // Of a drive or a computer, and not of a device.
    let known = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..)));
    if !whole(&path) || !known || units.contains(&0) {
        return Err(format!("{} is not the full path of a file.", quoted(path.as_os_str())));
    }
    if let Some(name) = changed(&path) {
        return Err(format!("Windows would take {} for another name, so nothing was done with it.", quoted(&name)));
    }
    // A colon leads to a part of a file.
    if let Some(n) = path.components().find_map(|c| if let Component::Normal(n) = c { Some(n).filter(|n| n.as_encoded_bytes().contains(&b':')) } else { None }) {
        return Err(format!("{} is not a file of its own.", quoted(n)));
    }
    Ok(path)
}

fn mark(m: &Metadata, id: Option<(u64, u128)>) -> Mark {
    let folder = m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    let (size, changed) = if folder { (0, 0) } else { (m.file_size(), m.last_write_time()) };
    Mark { id, folder, link: m.file_type().is_symlink(), size, changed }
}
/// Only looks at what the folder and the disk know about it. Nothing is read, so nothing is downloaded. `through`: where a link leads.
fn see(path: &Path, through: bool) -> io::Result<Mark> {
    let path = exact(path);
    let more = if through { Default::default() } else { FILE_FLAG_OPEN_REPARSE_POINT };
    let open = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL | more).0)
        .open(&path);
    let file = match open {
        Ok(f) => f,
        Err(e) if through || [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory].contains(&e.kind()) => return Err(e),
        // It may not even be looked at, but its folder knows something.
        Err(_) => return std::fs::symlink_metadata(&path).map(|m| mark(&m, None)),
    };
    let handle = HANDLE(file.as_raw_handle());
    let (mut new, mut old) = (FILE_ID_INFO::default(), BY_HANDLE_FILE_INFORMATION::default());
    // SAFETY: the handle is open, and each structure is as large as is said.
    let id = unsafe {
        if GetFileInformationByHandleEx(handle, FileIdInfo, (&raw mut new).cast(), size_of::<FILE_ID_INFO>() as u32).is_ok() {
            Some((new.VolumeSerialNumber, u128::from_le_bytes(new.FileId.Identifier)))
        } else {
            GetFileInformationByHandle(handle, &mut old).ok().map(|()| (old.dwVolumeSerialNumber as u64, (old.nFileIndexHigh as u128) << 32 | old.nFileIndexLow as u128))
        }
    };
    Ok(mark(&file.metadata()?, id.filter(|i| i.1 != 0)))
}
/// `None`: nothing of this name is there.
pub fn look(path: &Path) -> io::Result<Option<Mark>> {
    match see(path, false) {
        Ok(m) => Ok(Some(m)),
        Err(e) if [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory].contains(&e.kind()) => Ok(None),
        Err(e) => Err(e),
    }
}
/// A file of which only the name is on this PC.
pub fn far(path: &Path) -> bool {
    let away = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE;
    std::fs::symlink_metadata(exact(path)).is_ok_and(|m| !m.is_dir() && m.file_attributes() & away.0 != 0)
}
/// What is to be worked on. A path that ends in a stroke has to be a folder.
pub fn thing(path: &Path) -> Result<(PathBuf, Mark), String> {
    let folder = path.as_os_str().as_encoded_bytes().ends_with(b"\\") && path.file_name().is_some();
    let path = if folder { path.components().collect() } else { path.to_path_buf() };
    let path = normal(&path)?;
    if path.file_name().is_none() {
        return Err(format!("{} is a whole drive.", quoted(path.as_os_str())));
    }
    match look(&path) {
        Ok(Some(m)) if folder && !m.folder => Err(format!("{} is no folder any more.", named(&path))),
        Ok(Some(m)) => Ok((path, m)),
        Ok(None) => Err(format!("{} is not there any more.", named(&path))),
        Err(e) => Err(format!("{}: {}.", named(&path), says(&e))),
    }
}
/// Where something is to go. A link is followed, since that is what somebody sees who opens it.
pub fn target(path: &Path) -> Result<(PathBuf, Mark), String> {
    let path = normal(path)?;
    match see(&path, true) {
        Ok(m) if m.folder => Ok((path, m)),
        Ok(_) => Err(format!("{} is no folder.", named(&path))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(format!("The folder {} is not there any more.", named(&path))),
        Err(e) => Err(format!("{}: {}.", named(&path), says(&e))),
    }
}
/// The folder and all that are above it, by every way that is known.
pub fn above(path: &Path) -> Vec<(PathBuf, Mark)> {
    let real = std::fs::canonicalize(exact(path)).unwrap_or_else(|_| path.into());
    let all = |p: &Path| p.ancestors().filter(|p| p.is_absolute()).filter_map(|p| Some((p.into(), see(p, false).ok()?))).collect::<Vec<_>>();
    [all(path), all(&real)].concat()
}

/// The path of an object of Windows, if it is a file.
pub fn path_of(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: the text is ours and freed once, after it was copied.
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(OsString::from_wide(p.as_wide()));
        CoTaskMemFree(Some(p.0 as _));
        Some(path)
    }
}
/// Windows' own object for it, once it is certain that it is one for this file. The thread needs COM.
pub fn item(path: &Path, meant: &Mark, through: bool) -> Result<IShellItem, String> {
    // SAFETY: the text lives through the call.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.map_err(|e| format!("{}: {}", named(path), e.message()))?;
    let same = path_of(&item).and_then(|p| see(&p, through).ok()).is_some_and(|m| m.is(meant));
    if same {
        Ok(item)
    } else {
        Err(format!("Windows would take {} for another file, so nothing was done with it.", named(path)))
    }
}

/// Why nothing can have this name, in a line for the person. It is not about whether there is one already.
pub fn wrong_name(name: &OsStr) -> Option<String> {
    let units: Vec<u16> = name.encode_wide().collect();
    if units.is_empty() {
        return Some("A name is needed.".into());
    }
    if units.len() > 255 {
        return Some("This name is too long.".into());
    }
    if units.iter().any(|u| *u < 32) || units.iter().any(|u| r#"\/:*?"<>|"#.encode_utf16().any(|c| c == *u)) {
        return Some(r#"A name cannot have any of these: \ / : * ? " < > |"#.into());
    }
    if [Some(&46), Some(&32)].contains(&units.last()) {
        return Some("A name cannot end in a dot or a space.".into());
    }
    // Such a name can be, but Windows drops the space as soon as the file is copied or moved.
    if units[0] == 32 {
        return Some("A name cannot begin with a space.".into());
    }
    let text = name.to_string_lossy().to_uppercase();
    let first = text.split('.').next().unwrap_or_default().trim_end();
    let port = |p: &str| first.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| "123456789\u{b9}\u{b2}\u{b3}".contains(c)));
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&first) || port("COM") || port("LPT") {
        return Some(format!("Windows keeps the name {} for itself.", quoted(OsStr::new(first))));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_refuses_names_that_cannot_be() {
        for ok in ["boat.txt", ".secret", "a b", "zw\u{f6}lf", "console", "com10", "COM", "nullable.txt", "\u{1F6A2}"] {
            assert_eq!(wrong_name(ok.as_ref()), None, "{ok}");
        }
        for no in ["", ".", "..", "a.", "a ", " a", "a/b", r"a\b", "a:b", "what?", "a*", "a|b", "a\"", "<a", "a>", "a\nb", "con", "NUL", "nul.txt", "Com1.tar.gz", "con .txt", "lpt\u{b2}"] {
            assert!(wrong_name(no.as_ref()).is_some(), "{no:?}");
        }
        assert_eq!((wrong_name("x".repeat(255).as_ref()), wrong_name("x".repeat(256).as_ref()).is_some()), (None, true));
    }
    #[test]
    fn work_takes_no_path_for_another_one() {
        let e = |s: &str| exact(Path::new(s)).to_string_lossy().into_owned();
        assert_eq!((e(r"C:\a\b."), e(r"\\server\share\x"), e(r"\\?\C:\a")), (r"\\?\C:\a\b.".into(), r"\\?\UNC\server\share\x".into(), r"\\?\C:\a".into()));
        let n = |s: &str| normal(Path::new(s)).map(|p| p.to_string_lossy().into_owned());
        for same in [r"C:\", r"C:\a\b.txt", r"\\server\share\x"] {
            assert_eq!(n(same).as_deref(), Ok(same));
            assert_eq!(n(&e(same)).as_deref(), Ok(same));
        }
        for no in [r"C:\a\b.", r"C:\a\b ", r"C:\a.\b", r"\\?\C:\a\b.", r"C:\a\..\b", r"C:\a\b:c", "b.txt", r"\b", "C:b", "C:\\a\0b", r"C:\a\b\NUL", r"\\.\C:\a"] {
            assert!(n(no).is_err(), "{no:?}: {:?}", n(no));
        }
        assert!(thing(Path::new(r"C:\")).is_err(), "a whole drive");
    }
}
