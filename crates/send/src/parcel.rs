//! What is sent: one file as it is, or a folder. Several files go as a folder.

use crate::place::{self, numbered};
use crate::stop::Stop;
use crate::why::Why;
use crate::zip::{self, Item};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{FileTimeToLocalFileTime, FILE_ATTRIBUTE_REPARSE_POINT};
use windows::Win32::System::Time::FileTimeToSystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parcel {
    pub name: String,
    /// What is in the files together.
    pub bytes: u64,
    /// How much goes over the line.
    pub line: u64,
    pub what: What,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    File(PathBuf),
    Folder(Vec<Item>),
}

impl Parcel {
    /// Looks at everything that is to be sent. With a large folder this takes a moment.
    pub fn of(paths: &[PathBuf], stop: &Stop) -> Result<Parcel, Why> {
        let meta = |p: &Path| std::fs::metadata(place::long(p)).map_err(|_| Why::Read(name(p)));
        if let [one] = paths {
            let m = meta(one)?;
            if !m.is_dir() {
                return Ok(Parcel { name: name(one), bytes: m.len(), line: m.len(), what: What::File(one.clone()) });
            }
            let mut items = vec![];
            folder(one, "", &mut items, stop)?;
            return Self::folder(name(one), items);
        }
        let (mut items, mut taken) = (vec![], HashSet::new());
        for p in paths {
            let (m, first) = (meta(p)?, name(p));
            let name = (1..).map(|n| numbered(&first, n, m.is_dir())).find(|n| taken.insert(n.to_lowercase())).unwrap_or(first);
            if m.is_dir() {
                folder(p, &format!("{name}/"), &mut items, stop)?;
            } else {
                items.push(Item { path: p.clone(), name, size: m.len(), time: time(&m) });
            }
        }
        let what = if paths.iter().all(|p| p.is_file()) { "files" } else { "items" };
        Self::folder(format!("{} {what}", paths.len()), items)
    }
    fn folder(name: String, items: Vec<Item>) -> Result<Parcel, Why> {
        if items.is_empty() {
            return Err(Why::Nothing);
        }
        Ok(Parcel { name, bytes: items.iter().map(|i| i.size).sum(), line: zip::size(&items), what: What::Folder(items) })
    }
    pub fn files(&self) -> Option<u64> {
        match &self.what {
            What::File(_) => None,
            What::Folder(items) => Some(items.len() as u64),
        }
    }
    pub fn offer(&self) -> Value {
        json!({ "offer": match &self.what {
            What::File(_) => json!({ "file": { "filename": self.name, "filesize": self.bytes } }),
            // There is only this one word for it, also when nothing is compressed. Whoever reads zip files does not mind.
            What::Folder(i) => json!({ "directory": { "mode": "zipfile/deflated", "dirname": self.name, "zipsize": self.line, "numbytes": self.bytes, "numfiles": i.len() } }),
        } })
    }
    pub fn pour(&self, out: &mut dyn FnMut(&[u8]) -> Result<(), Why>) -> Result<(), Why> {
        match &self.what {
            What::File(path) => zip::feed(path, &self.name, self.line, out),
            What::Folder(items) => zip::pack(items, out),
        }
    }
}

fn name(path: &Path) -> String {
    // A whole drive has no name of its own.
    path.file_name().map_or_else(|| "Drive".into(), |n| n.to_string_lossy().into_owned())
}

/// All files below it, in the order of their names. What only points somewhere else is left out: it could lead in a circle, or to
/// things the person did not mean.
fn folder(at: &Path, before: &str, items: &mut Vec<Item>, stop: &Stop) -> Result<(), Why> {
    let read = |_| Why::Read(name(at));
    let mut all: Vec<_> = std::fs::read_dir(place::long(at)).map_err(read)?.collect::<Result<_, _>>().map_err(read)?;
    all.sort_by_key(|e| e.file_name());
    for e in all {
        if stop.is() {
            return Err(Why::Stopped);
        }
        let (path, own) = (e.path(), format!("{before}{}", e.file_name().to_string_lossy()));
        let m = e.metadata().map_err(|_| Why::Read(own.clone()))?;
        let link = m.file_type().is_symlink() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
        if link || own.len() > 0xffff {
            continue;
        }
        if m.is_dir() {
            folder(&path, &format!("{own}/"), items, stop)?;
        } else {
            items.push(Item { path, name: own, size: m.len(), time: time(&m) });
        }
    }
    Ok(())
}

/// When it was changed, in the time of this place, as zip files have it.
fn time(m: &Metadata) -> (u16, u16) {
    let t = m.last_write_time();
    let t = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut here, mut s) = (FILETIME::default(), SYSTEMTIME::default());
    // SAFETY: only numbers of ours are read and written.
    let ok = unsafe { FileTimeToLocalFileTime(&t, &mut here).is_ok() && FileTimeToSystemTime(&here, &mut s).is_ok() };
    if !ok || !(1980..2108).contains(&s.wYear) {
        // The first day there is.
        return (0x21, 0);
    }
    ((s.wYear - 1980) << 9 | s.wMonth << 5 | s.wDay, s.wHour << 11 | s.wMinute << 5 | (s.wSecond / 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::tests::Scratch;
    use std::fs;

    #[test]
    fn one_file_a_folder_and_several() {
        let s = Scratch::new();
        let (a, b, d, e) = (s.0.join("a.txt"), s.0.join("x").join("A.txt"), s.0.join("d"), s.0.join("empty"));
        for f in [d.join("sub"), e.clone(), s.0.join("x")] {
            fs::create_dir_all(f).unwrap();
        }
        for f in [&a, &b, &d.join("1.txt"), &d.join("sub").join("2.txt")] {
            fs::write(f, "text").unwrap();
        }
        let stop = Stop::default();
        let of = |p: &[&PathBuf]| Parcel::of(&p.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>(), &stop);
        let one = of(&[&a]).unwrap();
        assert_eq!((one.name.as_str(), one.line, one.files()), ("a.txt", 4, None));
        let names = |p: &Parcel| match &p.what {
            What::Folder(i) => i.iter().map(|i| i.name.clone()).collect::<Vec<_>>(),
            _ => vec![],
        };
        let folder = of(&[&d]).unwrap();
        assert_eq!((folder.name.as_str(), folder.bytes, names(&folder)), ("d", 8, vec!["1.txt".into(), "sub/2.txt".into()]));
        assert_eq!(folder.offer()["offer"]["directory"]["zipsize"], folder.line);
        let several = of(&[&a, &b, &d]).unwrap();
        assert_eq!((several.name.as_str(), names(&several)), ("3 items", ["a.txt", "A (2).txt", "d/1.txt", "d/sub/2.txt"].map(String::from).to_vec()));
        assert_eq!(of(&[&a, &b]).unwrap().name, "2 files");
        assert_eq!(of(&[&e]), Err(Why::Nothing));
        assert_eq!(of(&[&s.0.join("not there")]), Err(Why::Read("not there".into())));
        stop.stop();
        assert_eq!(of(&[&d]), Err(Why::Stopped));
    }
}
