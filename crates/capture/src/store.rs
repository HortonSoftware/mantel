//! The saved pictures: PNG files in a folder, and a small list of them. The files are what counts. If the list is lost or broken it
//! is made again from them.
use crate::png;
use crate::shots::Picture;
use mantel_protocol::files::{File, FileKind, Files, LATEST, PAGE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const LIST: &str = "index.json";
/// Small pictures of the pictures, each called like its file. They can be made anew at any time.
const THUMBS: &str = "thumbs";
/// What every name begins with.
const NAME: &str = "Capture ";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub file: String,
    pub w: u32,
    pub h: u32,
    /// Milliseconds since 1970.
    pub time: u64,
    /// 0 in a list from before this was kept, until it is looked up.
    #[serde(default)]
    pub bytes: u64,
}
#[derive(Default, Serialize, Deserialize)]
struct List {
    version: u32,
    /// Ids are never used twice.
    next: u64,
    pictures: Vec<Entry>,
}

/// A picture as the files that will be on the disk.
pub struct Made {
    w: u32,
    h: u32,
    png: Vec<u8>,
    thumb: Option<Vec<u8>>,
}
impl Made {
    pub fn of(p: &Picture) -> io::Result<Made> {
        // Without a small one the large one is shown, only slower.
        Ok(Made { w: p.w, h: p.h, png: png::encode(p).map_err(io::Error::other)?, thumb: png::thumb(p).ok() })
    }
    pub fn file(&self) -> &[u8] {
        &self.png
    }
}

pub struct Store {
    folder: PathBuf,
    list: List,
}

/// Beside the old file first, and in its place once all of it is on the disk. So there is always a whole one.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = path.with_file_name(name);
    let done = fs::File::create(&new).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all())).and_then(|()| fs::rename(&new, path));
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done
}

impl Store {
    pub fn open(folder: &Path) -> io::Result<Store> {
        fs::create_dir_all(folder)?;
        // Half of a file, from a program that was ended while it wrote. Only names that are given here are touched.
        for f in fs::read_dir(folder)?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name == format!("{LIST}.new") || (name.starts_with(NAME) && name.ends_with(".png.new")) {
                let _ = fs::remove_file(f.path());
            }
        }
        let path = folder.join(LIST);
        let read = fs::read(&path).ok().map(|b| serde_json::from_slice::<List>(&b));
        if let Some(Err(_)) = read {
            // Kept, in case somebody wants to see what became of it.
            let _ = fs::rename(&path, folder.join("index.broken.json"));
        }
        let mut s = Store { folder: folder.into(), list: read.and_then(|r| r.ok()).unwrap_or(List { version: 1, next: 1, pictures: vec![] }) };
        s.meet()?;
        Ok(s)
    }
    /// Files that somebody took away leave the list, and new ones join it.
    fn meet(&mut self) -> io::Result<()> {
        let was = self.list.pictures.clone();
        let folder = self.folder.clone();
        // One look at the folder and not one for each file, because there may be thousands.
        let mut there: HashMap<String, fs::Metadata> = fs::read_dir(&folder)?.flatten().filter_map(|f| Some((f.file_name().into_string().ok()?, f.metadata().ok().filter(|m| m.is_file())?))).collect();
        self.list.pictures.retain_mut(|e| {
            there.remove(&e.file).is_some_and(|m| {
                e.bytes = m.len();
                true
            })
        });
        self.list.next = self.list.next.max(1 + self.list.pictures.iter().map(|e| e.id).max().unwrap_or(0));
        let mut new = vec![];
        for (name, m) in there.into_iter().filter(|(name, _)| name.to_ascii_lowercase().ends_with(".png")) {
            let mut head = [0; 24];
            let size = fs::File::open(folder.join(&name)).and_then(|mut f| f.read_exact(&mut head)).ok().and_then(|()| png::size(&head));
            let time = m.modified().map_or(0, since);
            new.extend(size.map(|(w, h)| Entry { id: 0, file: name, w, h, time, bytes: m.len() }));
        }
        new.sort_by(|a, b| (a.time, &a.file).cmp(&(b.time, &b.file)));
        for e in new {
            self.list.pictures.push(Entry { id: self.list.next, ..e });
            self.list.next += 1;
        }
        self.list.pictures.sort_by_key(|e| (e.time, e.id));
        for f in fs::read_dir(folder.join(THUMBS)).into_iter().flatten().flatten() {
            let of = f.file_name().to_string_lossy().trim_end_matches(".jpg").to_string();
            if !folder.join(of).is_file() {
                let _ = fs::remove_file(f.path());
            }
        }
        if self.list.pictures != was {
            self.keep()?;
        }
        Ok(())
    }
    fn keep(&self) -> io::Result<()> {
        write(&self.folder.join(LIST), &serde_json::to_vec_pretty(&self.list)?)
    }
    pub fn folder(&self) -> &Path {
        &self.folder
    }
    pub fn path(&self, e: &Entry) -> PathBuf {
        self.folder.join(&e.file)
    }
    pub fn last(&self) -> Option<&Entry> {
        self.list.pictures.last()
    }
    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.list.pictures.iter().find(|e| e.id == id)
    }

    fn thumb(&self, e: &Entry) -> PathBuf {
        self.folder.join(THUMBS).join(format!("{}.jpg", e.file))
    }
    /// As others see it.
    fn file(&self, e: &Entry) -> File {
        let text = |p: PathBuf| p.to_string_lossy().into_owned();
        let name = Path::new(&e.file).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        File {
            id: e.id,
            kind: FileKind::Picture,
            path: text(self.path(e)),
            thumb: Some(self.thumb(e)).filter(|t| t.is_file()).map(text),
            name,
            time: e.time,
            width: e.w,
            height: e.h,
            bytes: e.bytes,
            seconds: None,
        }
    }
    /// The newest ones, and how many there are.
    pub fn latest(&self) -> Files {
        Files { files: self.list.pictures.iter().rev().take(LATEST).map(|e| self.file(e)).collect(), count: Some(self.list.pictures.len() as u64) }
    }
    /// The next ones after a picture, newest first. `None` if there is no such picture any more.
    pub fn older(&self, before: Option<u64>, limit: usize) -> Option<Files> {
        let end = match before {
            Some(id) => self.list.pictures.iter().position(|e| e.id == id)?,
            None => self.list.pictures.len(),
        };
        Some(Files { files: self.list.pictures[..end].iter().rev().take(limit.min(PAGE)).map(|e| self.file(e)).collect(), count: None })
    }

    pub fn add(&mut self, p: &Made) -> io::Result<Entry> {
        let e = self.add_file(p.w, p.h, &p.png, now())?;
        if let Some(t) = &p.thumb {
            let _ = fs::create_dir_all(self.folder.join(THUMBS)).and_then(|()| write(&self.thumb(&e), t));
        }
        Ok(e)
    }
    fn add_file(&mut self, w: u32, h: u32, file: &[u8], time: u64) -> io::Result<Entry> {
        let name = name(time);
        let free = (1..).map(|n| if n == 1 { format!("{name}.png") } else { format!("{name} ({n}).png") }).find(|f| !self.folder.join(f).exists());
        let e = Entry { id: self.list.next, file: free.unwrap_or_default(), w, h, time, bytes: file.len() as u64 };
        write(&self.path(&e), file)?;
        self.list.next += 1;
        self.list.pictures.push(e.clone());
        // The picture is there. Without the list it is found again, and saying that it failed would have it saved twice.
        let _ = self.keep();
        Ok(e)
    }
    /// False if there is no such picture.
    pub fn delete(&mut self, id: u64) -> io::Result<bool> {
        let Some(e) = self.get(id).cloned() else { return Ok(false) };
        match fs::remove_file(self.path(&e)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let _ = fs::remove_file(self.thumb(&e));
        self.list.pictures.retain(|e| e.id != id);
        self.keep()?;
        Ok(true)
    }
}

fn since(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
pub fn now() -> u64 {
    since(SystemTime::now())
}

/// Milliseconds since 1970 as the clock on the wall shows them.
fn local(time: u64) -> SYSTEMTIME {
    let t = (time + 11_644_473_600_000) * 10_000;
    let (mut utc, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut out);
    }
    out
}
fn twelve(hour: u16) -> (u16, &'static str) {
    ((hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
}
/// What a picture is called: "Capture 2026-03-09 at 4.00.05 PM".
pub fn name(time: u64) -> String {
    named(local(time))
}
fn named(t: SYSTEMTIME) -> String {
    let (h, half) = twelve(t.wHour);
    format!("{NAME}{}-{:02}-{:02} at {h}.{:02}.{:02} {half}", t.wYear, t.wMonth, t.wDay, t.wMinute, t.wSecond)
}
/// "4:00 PM", with the day in front if it was not today.
pub fn when(time: u64) -> String {
    let now = local(unsafe {
        let f = GetSystemTimeAsFileTime();
        ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000 - 11_644_473_600_000
    });
    said(local(time), now)
}
fn said(t: SYSTEMTIME, now: SYSTEMTIME) -> String {
    let (h, half) = twelve(t.wHour);
    let clock = format!("{h}:{:02} {half}", t.wMinute);
    if (t.wYear, t.wMonth, t.wDay) == (now.wYear, now.wMonth, now.wDay) {
        return clock;
    }
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(t.wMonth.clamp(1, 12) - 1) as usize];
    format!("{month} {}, {clock}", t.wDay)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mantel-capture-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }
    fn small() -> Vec<u8> {
        png::encode(&Picture { w: 2, h: 1, bgra: vec![9; 8] }).unwrap()
    }

    #[test]
    fn the_index_survives_what_happens_to_the_files() {
        let folder = scratch("index");
        let time = 1_790_000_000_000;
        let mut s = Store::open(&folder).unwrap();
        let one = s.add_file(2, 1, &small(), time).unwrap();
        let two = s.add_file(2, 1, &small(), time).unwrap();
        assert_ne!(one.file, two.file, "the same second");
        assert_eq!((one.id, two.id), (1, 2));
        assert_eq!(Store::open(&folder).unwrap().last(), Some(&two));
        // Somebody deletes one and puts another there.
        fs::remove_file(s.path(&two)).unwrap();
        fs::write(folder.join("harbour.png"), small()).unwrap();
        fs::write(folder.join("notes.png"), b"no picture").unwrap();
        let mut s = Store::open(&folder).unwrap();
        assert!(s.get(1).is_some() && s.get(2).is_none());
        assert_eq!(s.get(3).map(|e| (e.file.as_str(), e.w, e.h)), Some(("harbour.png", 2, 1)));
        assert!(s.delete(3).unwrap() && !s.delete(3).unwrap());
        assert!(!folder.join("harbour.png").exists());
        assert_eq!(s.add_file(2, 1, &small(), time + 5000).unwrap().id, 4, "an id is not used again");
        // The list is broken: it is made again, and the broken one is kept.
        fs::write(folder.join(LIST), b"{\"version\":1,").unwrap();
        let s = Store::open(&folder).unwrap();
        assert_eq!(s.list.pictures.len(), 2);
        assert!(folder.join("index.broken.json").exists());
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".new")).collect();
        assert!(left.is_empty(), "nothing half written stays");
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn files_are_offered_newest_first_and_in_pages() {
        let folder = scratch("offered");
        let mut s = Store::open(&folder).unwrap();
        let made = Made::of(&Picture { w: 1200, h: 600, bgra: vec![200; 1200 * 600 * 4] }).unwrap();
        let first = s.add(&made).unwrap();
        // The same time for all of the rest, so the ids decide.
        for _ in 0..LATEST + 10 {
            s.add_file(2, 1, &small(), first.time + 5000).unwrap();
        }
        let latest = s.latest();
        assert_eq!((latest.files.len(), latest.count), (LATEST, Some(LATEST as u64 + 11)));
        assert!(latest.files.windows(2).all(|w| mantel_protocol::files::newer(&w[0]) > mantel_protocol::files::newer(&w[1])));
        let rest = s.older(latest.files.last().map(|f| f.id), 500).unwrap();
        assert_eq!(rest.files.iter().map(|f| f.id).collect::<Vec<_>>(), (1..=11).rev().collect::<Vec<_>>());
        assert_eq!(s.older(Some(6), 2).unwrap().files.iter().map(|f| f.id).collect::<Vec<_>>(), [5, 4]);
        assert!(s.older(Some(9999), 2).is_none());
        let one = rest.files.last().unwrap();
        assert_eq!((one.width, one.height, one.bytes), (1200, 600, fs::metadata(&one.path).unwrap().len()));
        assert!(one.name.starts_with(NAME) && !one.name.ends_with(".png"));
        let small = png::load(Path::new(one.thumb.as_ref().unwrap())).unwrap();
        assert_eq!((small.w, small.h), (480, 240));
        // The small one goes with the large one, also if somebody else took that away.
        assert!(s.delete(1).unwrap() && !Path::new(one.thumb.as_ref().unwrap()).exists());
        let e = s.add(&made).unwrap();
        fs::remove_file(s.path(&e)).unwrap();
        let s = Store::open(&folder).unwrap();
        assert!(!s.thumb(&e).exists() && s.get(e.id).is_none());
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn halves_of_files_go_when_the_store_opens() {
        let folder = scratch("halves");
        fs::create_dir_all(&folder).unwrap();
        for f in ["Capture 2026-03-09 at 4.00.05 PM.png.new", "index.json.new", "harbour.png.new"] {
            fs::write(folder.join(f), b"half").unwrap();
        }
        assert!(Store::open(&folder).unwrap().last().is_none());
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().map(|f| f.file_name()).collect();
        assert_eq!(left, ["harbour.png.new"], "that one is somebody else's");
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_picture_that_is_there_counts_as_saved_without_the_list() {
        let folder = scratch("no-list");
        let mut s = Store::open(&folder).unwrap();
        fs::create_dir(folder.join(LIST)).unwrap();
        let e = s.add_file(2, 1, &small(), 1_790_000_000_000).unwrap();
        assert!(s.path(&e).is_file());
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_failed_write_leaves_the_old_file() {
        let folder = scratch("write");
        fs::create_dir_all(folder.join("taken")).unwrap();
        fs::write(folder.join("a"), b"old").unwrap();
        write(&folder.join("a"), b"new").unwrap();
        assert_eq!(fs::read(folder.join("a")).unwrap(), b"new");
        assert!(write(&folder.join("taken"), b"x").is_err(), "a folder is in its place");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn times_are_said_as_on_a_clock_with_twelve_hours() {
        let at = |d, h, m| SYSTEMTIME { wYear: 2026, wMonth: 3, wDay: d, wHour: h, wMinute: m, wSecond: 5, ..Default::default() };
        assert_eq!(said(at(9, 16, 0), at(9, 20, 0)), "4:00 PM");
        assert_eq!(said(at(9, 0, 7), at(10, 20, 0)), "Mar 9, 12:07 AM");
        assert_eq!(said(at(9, 12, 0), at(9, 20, 0)), "12:00 PM");
        assert_eq!(named(at(9, 16, 0)), "Capture 2026-03-09 at 4.00.05 PM");
    }
}
