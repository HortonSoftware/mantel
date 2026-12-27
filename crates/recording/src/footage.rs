//! What background recording has on the disk: many short videos in a folder of their own, the marks on them, and a list so that nobody
//! has to open them all. The videos are what counts. Each says at its head which one it is and where it belongs, so the list can be made
//! again from them, and nothing is ever deleted that does not say so.
//!
//! A place in the footage is counted in parts of a second from the first picture ever recorded, see [`RATE`]. Time in which nothing was
//! recorded has no places, so they stay in order whatever the clock on the wall does, and none is ever used twice while the program runs.
use crate::mp4::{repair, Movie, MARK, PACKET, SOUND_RATE, VIDEO_RATE};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::*;

/// Places in a second.
pub const RATE: u64 = VIDEO_RATE as u64;
/// Every video begins and ends on the edge of a packet of sound. That many places are between two of them.
pub const STEP: u64 = PACKET as u64 * RATE / SOUND_RATE as u64;
/// The folder in the one that was chosen.
pub const NAME: &str = "Mantel footage";
/// With less than this left on the disk, old footage goes, and then there is no new one.
pub const FLOOR: u64 = 10 << 30;
/// This much is kept even then.
const KEEP: u64 = 60 * RATE;
/// Nobody knows yet where a video ends that is being written. What begins beside it does so this much later, in steps.
const AHEAD: u64 = 3600 * RATE / STEP;
const LIST: &str = "list.jsonl";
const MARKS: &str = "marks.jsonl";
const LOCK: &str = "in use";
/// The first line of both lists.
const HEAD: &str = r#"{"mantel":"footage","version":1}"#;
/// Longer than any footage is kept. It keeps numbers that make no sense out of all sums.
const MOST: u64 = 1 << 60;

/// One of the videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    /// The files are in this order, and called by it.
    pub number: u64,
    /// The number of the first one of those that follow each other without a gap.
    pub run: u64,
    /// Where it begins, and how long it is, in steps of [`STEP`].
    pub at: u64,
    pub steps: u64,
    /// When it began by the clock on the wall, in milliseconds since 1970.
    pub wall: u64,
    /// How long after its start its first picture was seen, in places. In the file it is there from the start on.
    pub lead: u32,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    /// Stands for the tracks and how they are encoded. Only those with the same can be in one video.
    pub form: u32,
    pub bytes: u64,
}
impl Info {
    pub fn from(&self) -> u64 {
        self.at * STEP
    }
    pub fn to(&self) -> u64 {
        (self.at + self.steps) * STEP
    }
    /// The clock on the wall at a place in it.
    fn wall(&self, at: u64) -> u64 {
        self.wall + at.saturating_sub(self.from()) * 1000 / RATE
    }
}

const ID: [u8; 16] = *b"Mantel footage 1";
const BOX: usize = 8 + 16 + 8 * 6 + 4 * 5 + 8;
fn sum(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}
/// A short number for the description of the tracks.
pub fn form(tracks: &[crate::mp4::Track]) -> u32 {
    let h = sum(format!("{tracks:?}").as_bytes());
    (h ^ h >> 32) as u32
}
impl Info {
    /// As it lies in the video. Without its steps it is still being written.
    pub fn head(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(BOX);
        b.extend((BOX as u32).to_be_bytes());
        b.extend(b"uuid");
        b.extend(ID);
        [self.number, self.run, self.at, self.steps, self.wall, 0].iter().for_each(|v| b.extend(v.to_be_bytes()));
        [self.lead, self.w, self.h, self.fps, self.form].iter().for_each(|v| b.extend(v.to_be_bytes()));
        let s = sum(&b);
        b.extend(s.to_be_bytes());
        b
    }
    /// None if it is not one of ours.
    fn read(f: &mut File) -> Option<Info> {
        let mut b = [0; BOX];
        f.seek(SeekFrom::Start(MARK)).ok()?;
        f.read_exact(&mut b).ok()?;
        let long = |i: usize| u64::from_be_bytes(b[24 + i * 8..][..8].try_into().unwrap());
        let short = |i: usize| u32::from_be_bytes(b[72 + i * 4..][..4].try_into().unwrap());
        if b[..4] != (BOX as u32).to_be_bytes() || &b[4..8] != b"uuid" || b[8..24] != ID || b[BOX - 8..] != sum(&b[..BOX - 8]).to_be_bytes() {
            return None;
        }
        let bytes = f.metadata().ok()?.len();
        let i = Info { number: long(0), run: long(1), at: long(2), steps: long(3), wall: long(4), lead: short(0), w: short(1), h: short(2), fps: short(3), form: short(4), bytes };
        i.sound().then_some(i)
    }
    fn sound(&self) -> bool {
        self.at < MOST / STEP && self.steps < MOST / STEP && self.wall < MOST && self.number < MOST
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The person has put it there.
    Marker,
    /// A picture was taken.
    Picture,
    /// This was saved as a video.
    Clip,
}
/// Something to find a moment by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Given by the footage.
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub at: u64,
    /// In milliseconds since 1970.
    pub time: u64,
    pub kind: Kind,
    /// The picture or the video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}
impl Mark {
    pub fn new(kind: Kind, time: u64, file: Option<String>) -> Mark {
        Mark { id: 0, at: 0, time, kind, file }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// How long all of it may be, in places.
    pub long: u64,
    pub bytes: u64,
    /// How much stays free on the disk.
    pub floor: u64,
}

/// Footage without a gap, all of it of the same size and kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub from: u64,
    pub to: u64,
    /// By the clock on the wall, in milliseconds since 1970. The next one can begin earlier than this one ended, if the clock was set back.
    pub start: u64,
    pub end: u64,
    /// How long nothing was recorded before it. None for the first one, and 0 if the clock says less than nothing.
    pub gap: Option<u64>,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
}
/// All there is at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    /// Oldest first.
    pub sessions: Vec<Session>,
    /// By their place.
    pub marks: Vec<Mark>,
    pub bytes: u64,
}
impl Listing {
    pub fn seconds(&self) -> f64 {
        self.sessions.iter().map(|s| s.to - s.from).sum::<u64>() as f64 / RATE as f64
    }
    /// What the clock on the wall showed at a place.
    pub fn wall(&self, at: u64) -> Option<u64> {
        let s = self.sessions.iter().rev().find(|s| s.from <= at && at <= s.to)?;
        Some(s.start + (at - s.from) * 1000 / RATE)
    }
    /// The newest place at which the clock on the wall showed this.
    pub fn at(&self, wall: u64) -> Option<u64> {
        let s = self.sessions.iter().rev().find(|s| s.start <= wall && wall <= s.end)?;
        Some((s.from + (wall - s.start) * RATE / 1000).min(s.to))
    }
}

/// What has become different. Told on the thread that did it, which should not be kept waiting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// There is more, up to this place.
    Added(u64),
    /// Nothing before this place is there any more.
    Removed(u64),
    Marks,
    /// All of it was deleted.
    Cleared,
    /// It is not used any more. Another folder may be.
    Closed,
}
type Hears = Arc<dyn Fn(Change) + Send + Sync>;
/// Listens until it is dropped.
pub struct Watch(Footage, u64);
impl Drop for Watch {
    fn drop(&mut self) {
        lock(&self.0 .0.hears).retain(|h| h.0 != self.1);
    }
}

/// Reaches the footage from any thread. All copies are the same one.
#[derive(Clone)]
pub struct Footage(Arc<Shared>);
struct Shared {
    all: Mutex<All>,
    hears: Mutex<Vec<(u64, Hears)>>,
    next: AtomicU64,
}
/// Says whether footage is the same as before, without keeping it.
pub struct Trace(Weak<Shared>);
type Free = Box<dyn Fn(&Path) -> u64 + Send>;
/// A video that is being written.
struct Open {
    number: u64,
    at: u64,
    /// Where it ends, once that is known.
    end: Option<u64>,
}
struct All {
    dir: PathBuf,
    parts: VecDeque<Info>,
    marks: Vec<Mark>,
    limits: Limits,
    /// Of new parts, runs and marks.
    number: u64,
    mark: u64,
    /// Where the next run begins, unless something is being written.
    end: u64,
    open: Vec<Open>,
    /// All was deleted. What belongs to a run up to this number is not wanted any more, also if somebody still writes it.
    cleared: u64,
    /// The marks are not on the disk as they are here.
    behind: bool,
    /// Not in the footage any more, but somebody still reads them so that they cannot be deleted.
    stuck: Vec<Info>,
    /// How many lines the list has.
    lines: usize,
    free: Free,
    /// Nobody else can open it as long as it is here.
    held: Option<File>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn other(why: &str) -> io::Error {
    io::Error::other(why.to_string())
}
fn file(number: u64) -> String {
    format!("footage-{number:010}.mp4")
}
/// The number in a name, and whether it is still being written. None if we would never call anything so.
fn number(name: &str) -> Option<(u64, bool)> {
    let (n, part) = name.strip_suffix(".part").map_or((name, false), |n| (n, true));
    let i = n.strip_prefix("footage-")?.strip_suffix(".mp4")?.parse().ok()?;
    (file(i) == n).then_some((i, part))
}
const LINKED: u32 = FILE_ATTRIBUTE_REPARSE_POINT.0;

/// Opens a plain file, and never one that a link leads to. Others may read it meanwhile, and delete it. `alone`: it must have no other
/// name either, because it is written to.
fn plain(path: &Path, access: u32, alone: bool) -> io::Result<File> {
    let f = File::options().access_mode(access).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path)?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i).map_err(io::Error::from)? };
    if i.dwFileAttributes & (LINKED | FILE_ATTRIBUTE_DIRECTORY.0) != 0 || alone && i.nNumberOfLinks != 1 {
        return Err(other("this is not a file of its own"));
    }
    Ok(f)
}
const READ: u32 = GENERIC_READ.0;
const BOTH: u32 = GENERIC_READ.0 | GENERIC_WRITE.0;

/// Opens one of ours, and makes sure that it is.
fn ours(path: &Path, number: u64, access: u32, alone: bool) -> io::Result<(File, Info)> {
    let mut f = plain(path, access, alone)?;
    let i = Info::read(&mut f).filter(|i| i.number == number).ok_or(io::ErrorKind::InvalidData)?;
    f.seek(SeekFrom::Start(0))?;
    Ok((f, i))
}
#[derive(Debug, PartialEq)]
enum Went {
    Gone,
    /// It is there, and may go later.
    Busy,
    /// It is somebody else's.
    Not,
}
/// Deletes the very file that was looked at, and only if it is ours.
fn remove(path: &Path, number: u64) -> Went {
    let f = match ours(path, number, READ | DELETE.0, false) {
        Ok((f, _)) => f,
        Err(e) => {
            return match e.kind() {
                io::ErrorKind::NotFound => Went::Gone,
                io::ErrorKind::InvalidData | io::ErrorKind::Other | io::ErrorKind::UnexpectedEof => Went::Not,
                _ => Went::Busy,
            }
        }
    };
    let h = HANDLE(f.as_raw_handle());
    let now = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0) };
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // Who still reads it can go on, and its name is gone at once. Where the disk cannot do that, the name goes with the last reader.
    let done = unsafe {
        SetFileInformationByHandle(h, FileDispositionInfoEx, &now as *const _ as _, size_of_val(&now) as u32)
            .or_else(|_| SetFileInformationByHandle(h, FileDispositionInfo, &plain as *const _ as _, size_of_val(&plain) as u32))
    };
    if done.is_ok() {
        Went::Gone
    } else {
        Went::Busy
    }
}

/// Finishes a video that was cut off. None if it is not ours, or there is nothing in it; then it is gone. After an error it is still there
/// and can be finished later.
fn rescue(dir: &Path, number: u64, repair: fn(File) -> io::Result<bool>) -> io::Result<Option<Info>> {
    let to = dir.join(file(number));
    let part = part(&to);
    let nothing = |e: &io::Error| matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof);
    let (f, mut i) = match ours(&part, number, BOTH, true) {
        Err(e) if nothing(&e) || matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::Other) => return Ok(None),
        r => r?,
    };
    let mut again = f.try_clone()?;
    let whole = match repair(f) {
        Err(e) if !nothing(&e) => return Err(e),
        r => r.is_ok(),
    };
    let m = match Movie::read(&mut again) {
        Err(e) if !nothing(&e) => return Err(e),
        r => r.ok().filter(|m| whole && m.whole && m.video().is_some()),
    };
    // As far as there are pictures and sound. What a track has too much is left out by whoever reads it.
    let each = |m: &Movie, t: usize| m.len(t) / if m.video() == Some(t) { STEP } else { PACKET as u64 };
    let steps = m.and_then(|m| (0..m.tracks.len()).map(|t| each(&m, t)).min()).unwrap_or(0);
    if steps == 0 {
        drop(again);
        remove(&part, number);
        return Ok(None);
    }
    i.steps = steps;
    again.seek(SeekFrom::Start(MARK))?;
    again.write_all(&i.head())?;
    again.sync_data()?;
    i.bytes = again.metadata()?.len();
    drop(again);
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(&part, &to)?;
    Ok(Some(i))
}
fn part(p: &Path) -> PathBuf {
    p.with_extension("mp4.part")
}

/// The lines of one of our lists. An error if there is something else in its place.
fn lines(path: &Path) -> io::Result<Vec<String>> {
    let mut f = match plain(path, READ, false) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        f => f?,
    };
    let mut b = vec![];
    f.read_to_end(&mut b)?;
    let text = String::from_utf8_lossy(&b);
    let mut l = text.lines();
    match l.next() {
        Some(HEAD) => Ok(l.map(String::from).collect()),
        _ => Err(other("There is a file in the folder that has the name of one of ours.")),
    }
}
/// Beside the old one first, and in its place when all of it is on the disk.
fn replace<T: Serialize>(path: &Path, all: impl Iterator<Item = T>) -> io::Result<()> {
    let mut b = format!("{HEAD}\n");
    for v in all {
        b += &serde_json::to_string(&v)?;
        b.push('\n');
    }
    // A name that nothing has, so nothing is written over.
    let (mut f, new) = (0..)
        .map(|n| path.with_extension(format!("{n}.new")))
        .find_map(|p| match File::options().write(true).create_new(true).open(&p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
            r => Some(r.map(|f| (f, p))),
        })
        .ok_or(io::ErrorKind::AlreadyExists)??;
    let done = f.write_all(b.as_bytes()).and_then(|_| f.sync_all());
    drop(f);
    let done = done.and_then(|_| fs::rename(&new, path));
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done
}
fn append<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    let mut f = plain(path, BOTH, true)?;
    f.seek(SeekFrom::End(0))?;
    f.write_all(format!("{}\n", serde_json::to_string(v)?).as_bytes())
}

impl All {
    fn path(&self, number: u64) -> PathBuf {
        self.dir.join(file(number))
    }
    fn bytes(&self) -> u64 {
        self.parts.iter().chain(&self.stuck).map(|p| p.bytes).sum()
    }
    fn steps(&self) -> u64 {
        self.parts.iter().map(|p| p.steps).sum()
    }
    /// Takes the oldest out of the list until it is within its limits, and so much is free on the disk. They still have to be deleted.
    fn trim(&mut self, floor: u64) -> Vec<Info> {
        let mut out = vec![];
        let (mut steps, mut bytes) = (self.steps(), self.bytes());
        // The next one, which is being written, needs its room as well.
        let next = self.parts.back().map_or(0, |p| p.bytes / 4 * 5);
        let mut need = floor.saturating_sub((self.free)(&self.dir));
        while let Some(p) = self.parts.front() {
            let long = (steps - p.steps) * STEP;
            let more = self.parts.len() > 1;
            if !(more && (long >= self.limits.long || bytes + next > self.limits.bytes || need > 0 && long >= KEEP)) {
                break;
            }
            (steps, bytes, need) = (steps - p.steps, bytes - p.bytes, need.saturating_sub(p.bytes));
            out.extend(self.parts.pop_front());
        }
        out
    }
    /// Marks go with what they are on.
    fn forget(&mut self) -> bool {
        let from = self.parts.front().map_or(self.end, |p| p.from());
        let was = self.marks.len();
        self.marks.retain(|m| m.at >= from);
        self.marks.len() != was
    }
    fn write_list(&mut self) -> io::Result<()> {
        self.lines = self.parts.len();
        replace(&self.dir.join(LIST), self.parts.iter())
    }
    fn write_marks(&mut self) -> io::Result<()> {
        let done = replace(&self.dir.join(MARKS), self.marks.iter());
        self.behind = done.is_err();
        done
    }
    /// Nobody writes to this one any more. Its places are not given away again.
    fn closed(&mut self, number: u64) {
        if let Some(i) = self.open.iter().position(|o| o.number == number) {
            self.end = self.end.max(self.open.remove(i).end.unwrap_or(0));
        }
    }
    /// Puts it where it belongs. One that began later can be finished first.
    fn insert(&mut self, i: Info) {
        self.end = self.end.max(i.at + i.steps);
        let n = self.parts.partition_point(|p| p.at <= i.at);
        self.parts.insert(n, i);
    }
}

impl Footage {
    /// Whether there is any in this folder.
    pub fn is_in(root: &Path) -> bool {
        root.join(NAME).is_dir()
    }
    /// In a folder of its own in this one, which has to be there.
    pub fn open(root: &Path, limits: Limits) -> io::Result<Footage> {
        Self::open_with(root, limits, Box::new(|dir| crate::tape::free(&dir.join("x"))))
    }
    /// With another way to know how much room there is, for tests.
    pub fn open_with(root: &Path, limits: Limits, free: Free) -> io::Result<Footage> {
        let dir = root.join(NAME);
        match fs::create_dir(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let a = fs::symlink_metadata(&dir)?;
        if !a.is_dir() || a.file_attributes() & LINKED != 0 {
            return Err(other("The folder for the footage is a link."));
        }
        let held = File::options()
            .access_mode(READ)
            .create(true)
            .write(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(dir.join(LOCK))
            .map_err(|_| other("Another Mantel uses this folder."))?;
        let (list, marks) = (lines(&dir.join(LIST))?, lines(&dir.join(MARKS))?);
        let known: HashMap<u64, Info> = list.iter().filter_map(|l| serde_json::from_str::<Info>(l).ok()).filter(|i| i.sound() && i.steps > 0).map(|i| (i.number, i)).collect();
        let (mut parts, mut most): (Vec<Info>, u64) = (vec![], 0);
        for e in fs::read_dir(&dir)?.flatten() {
            let Some((n, part)) = e.file_name().to_str().and_then(number) else { continue };
            most = most.max(n);
            // What the folder says is enough here, so that nothing has to be opened.
            let Some(m) = e.metadata().ok().filter(|m| m.is_file() && m.file_attributes() & LINKED == 0) else { continue };
            parts.extend(match known.get(&n) {
                _ if part => rescue(&dir, n, repair).ok().flatten(),
                Some(i) if i.bytes == m.len() => Some(*i),
                _ => ours(&e.path(), n, READ, false).ok().map(|o| o.1).filter(|i| i.steps > 0),
            });
        }
        parts.sort_by_key(|p| (p.at, p.number));
        // Nothing of ours lies over what came before it. If something does, nobody can find it there, so it goes.
        let (mut end, mut stuck) = (0, vec![]);
        parts.retain(|p| {
            let fits = p.at >= end;
            if fits {
                end = p.at + p.steps;
            } else {
                stuck.push(*p);
            }
            fits
        });
        let mut marks: Vec<Mark> = marks.iter().filter_map(|l| serde_json::from_str(l).ok()).filter(|m: &Mark| m.at <= end * STEP).collect();
        marks.sort_by_key(|m| m.at);
        let mark = marks.iter().map(|m| m.id).max().unwrap_or(0);
        let same = parts.len() == list.len() && parts.iter().all(|p| known.get(&p.number) == Some(p));
        let mut all = All { dir, parts: parts.into(), marks, limits, number: most, mark, end, open: vec![], cleared: 0, behind: false, stuck, lines: list.len(), free, held: Some(held) };
        all.forget();
        if !same || list.is_empty() {
            all.write_list()?;
        }
        all.write_marks()?;
        let f = Footage(Arc::new(Shared { all: Mutex::new(all), hears: Mutex::default(), next: AtomicU64::new(0) }));
        f.tidy();
        Ok(f)
    }
    /// Tells those who look at it that it is not in use any more. The folder is free when the last copy of this is gone.
    pub fn retire(&self) {
        self.tell(Change::Closed);
    }
    /// As if the program had ended.
    #[cfg(test)]
    pub fn close(&self) {
        let mut a = lock(&self.0.all);
        a.held = None;
        a.parts.clear();
        a.marks.clear();
        drop(a);
        self.tell(Change::Closed);
    }
    fn tell(&self, c: Change) {
        let all: Vec<Hears> = lock(&self.0.hears).iter().map(|h| h.1.clone()).collect();
        all.iter().for_each(|h| h(c));
    }
    /// Hears of every change until what it gives back is dropped.
    pub fn watch(&self, hears: impl Fn(Change) + Send + Sync + 'static) -> Watch {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        lock(&self.0.hears).push((id, Arc::new(hears)));
        Watch(self.clone(), id)
    }

    /// Deletes what is too much.
    fn tidy(&self) {
        let floor = lock(&self.0.all).limits.floor;
        self.tidy_to(floor);
    }
    fn tidy_to(&self, floor: u64) {
        let (out, dir) = {
            let mut a = lock(&self.0.all);
            let old = a.trim(floor);
            if !old.is_empty() && a.forget() {
                let _ = a.write_marks();
            }
            let gone = !old.is_empty();
            let mut out = std::mem::take(&mut a.stuck);
            out.extend(old);
            if out.is_empty() {
                return;
            }
            ((out, gone, a.parts.front().map_or(a.end * STEP, |p| p.from())), a.dir.clone())
        };
        let (all, gone, from) = out;
        self.delete(&dir, all);
        if gone {
            self.tell(Change::Removed(from));
        }
    }
    /// How many of them are still there, because somebody has them open.
    fn delete(&self, dir: &Path, all: Vec<Info>) -> usize {
        let stuck: Vec<Info> = all.into_iter().filter(|p| remove(&dir.join(file(p.number)), p.number) == Went::Busy).collect();
        let n = stuck.len();
        lock(&self.0.all).stuck.extend(stuck);
        n
    }
    pub fn limit(&self, limits: Limits) {
        lock(&self.0.all).limits = limits;
        self.tidy();
    }
    /// Whether there is room on the disk for more, after old footage has made some if it has to. `again`: after there was none, so that it
    /// does not change its mind all the time.
    pub fn room(&self, again: bool) -> bool {
        let floor = lock(&self.0.all).limits.floor;
        let more = floor + floor / 10;
        let enough = || {
            let a = lock(&self.0.all);
            (a.free)(&a.dir) >= if again { more } else { floor }
        };
        enough() || {
            self.tidy_to(more);
            enough()
        }
    }
    pub fn trace(&self) -> Trace {
        Trace(Arc::downgrade(&self.0))
    }
    pub fn is(&self, t: &Trace) -> bool {
        std::ptr::eq(t.0.as_ptr(), Arc::as_ptr(&self.0))
    }

    /// A new video, which is in the footage only when it is given to [`Footage::add`]. The number and its bytes are filled in. Without a
    /// run it begins one, at a place that nothing had yet and nothing gets that is being written.
    pub fn begin(&self, mut i: Info, run: Option<(u64, u64)>, tracks: Vec<crate::mp4::Track>) -> io::Result<(Info, PathBuf, crate::mp4::Writer<File>)> {
        let mut a = lock(&self.0.all);
        if a.held.is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let free = a.open.iter().map(|o| o.end.unwrap_or(o.at + AHEAD)).fold(a.end, u64::max);
        loop {
            a.number += 1;
            i.number = a.number;
            (i.run, i.at) = run.unwrap_or((i.number, free));
            i.steps = 0;
            let to = a.path(i.number);
            let part = part(&to);
            if to.exists() {
                continue;
            }
            match File::options().read(true).write(true).create_new(true).share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0).open(&part) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                f => {
                    let w = crate::mp4::Writer::marked(f?, tracks, &i.head())?;
                    a.open.push(Open { number: i.number, at: i.at, end: None });
                    return Ok((i, part, w));
                }
            }
        }
    }
    /// This one is whole now, and nobody writes to it any more. Whatever is too old or too much goes.
    pub fn add(&self, mut i: Info, part: &Path) -> io::Result<()> {
        let mut a = lock(&self.0.all);
        a.closed(i.number);
        if i.run <= a.cleared {
            remove(part, i.number);
            return Ok(());
        }
        let to = a.path(i.number);
        if to.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(part, &to)?;
        i.bytes = fs::metadata(&to)?.len();
        a.insert(i);
        a.lines += 1;
        // The list is made again if this fails.
        let _ = if a.lines > a.parts.len() * 4 + 2000 { a.write_list() } else { append(&a.dir.join(LIST), &i) };
        if a.behind {
            let _ = a.write_marks();
        }
        drop(a);
        // First what is too much. Whoever hears of the new one may look whether there is room.
        self.tidy();
        self.tell(Change::Added(i.to()));
        Ok(())
    }
    /// It is known now where this one will end.
    pub fn ends(&self, number: u64, end: u64) {
        if let Some(o) = lock(&self.0.all).open.iter_mut().find(|o| o.number == number) {
            o.end = Some(end);
        }
    }
    /// Nothing before this place is given away again.
    pub fn used(&self, steps: u64) {
        let mut a = lock(&self.0.all);
        a.end = a.end.max(steps);
    }
    /// After an error: what is in a video that was begun becomes part of the footage, if that is still possible. Nobody may write to it.
    pub fn salvage(&self, number: u64) {
        let mut a = lock(&self.0.all);
        a.closed(number);
        // If it cannot be finished now, the next start does it.
        let Ok(Some(i)) = rescue(&a.dir, number, repair) else { return };
        if i.run <= a.cleared {
            remove(&a.path(number), number);
            return;
        }
        a.insert(i);
        // The list is made again if this fails.
        let _ = append(&a.dir.join(LIST), &i);
        drop(a);
        self.tell(Change::Added(i.to()));
    }
    /// A video that never came to be.
    pub fn drop_part(&self, part: &Path, number: u64) {
        lock(&self.0.all).closed(number);
        remove(part, number);
    }

    /// Puts a mark at a place. It gets an id. If its file cannot be written now, that is done with the next mark or video.
    pub fn mark(&self, mut m: Mark, at: u64) -> io::Result<u64> {
        let mut a = lock(&self.0.all);
        if a.held.is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        a.mark += 1;
        (m.id, m.at) = (a.mark, at);
        let id = m.id;
        if !a.behind {
            a.behind = append(&a.dir.join(MARKS), &m).is_err();
        }
        let i = a.marks.partition_point(|o| o.at <= at);
        a.marks.insert(i, m);
        if a.behind {
            let _ = a.write_marks();
        }
        drop(a);
        self.tell(Change::Marks);
        Ok(id)
    }
    /// Takes one away. False if there is none like that.
    pub fn unmark(&self, id: u64) -> io::Result<bool> {
        let mut a = lock(&self.0.all);
        let was = a.marks.len();
        a.marks.retain(|m| m.id != id);
        if a.marks.len() == was {
            return Ok(false);
        }
        a.write_marks()?;
        drop(a);
        self.tell(Change::Marks);
        Ok(true)
    }
    /// Deletes all of it, with its marks. What was begun before is not taken any more either.
    pub fn clear(&self) -> io::Result<()> {
        let (all, cut, dir) = {
            let mut a = lock(&self.0.all);
            a.cleared = a.number;
            let mut all: Vec<Info> = std::mem::take(&mut a.stuck);
            all.extend(a.parts.drain(..));
            a.marks.clear();
            // Also what is in no list, such as a video that could not be finished.
            let known: HashSet<u64> = all.iter().map(|i| i.number).collect();
            let mut cut = vec![];
            for e in fs::read_dir(&a.dir)?.flatten() {
                let Some((n, part)) = e.file_name().to_str().and_then(number) else { continue };
                let Some(m) = e.metadata().ok().filter(|m| m.is_file() && m.file_attributes() & LINKED == 0) else { continue };
                if part && a.open.iter().all(|o| o.number != n) {
                    cut.push(n);
                } else if !part && !known.contains(&n) {
                    all.push(Info { number: n, bytes: m.len(), ..Info::default() });
                }
            }
            (all, cut, a.dir.clone())
        };
        let left = self.delete(&dir, all) + cut.into_iter().filter(|n| remove(&part(&dir.join(file(*n))), *n) == Went::Busy).count();
        let done = {
            let mut a = lock(&self.0.all);
            a.write_list().and_then(|_| a.write_marks())
        };
        self.tell(Change::Cleared);
        done?;
        match left {
            0 => Ok(()),
            n => Err(other(&format!("{n} parts are open in another program and could not be deleted yet."))),
        }
    }

    /// All sessions and marks.
    pub fn list(&self) -> Listing {
        let a = lock(&self.0.all);
        let mut out = Listing { sessions: vec![], marks: a.marks.clone(), bytes: a.bytes() };
        let mut last: Option<&Info> = None;
        for p in &a.parts {
            let end = p.wall(p.to());
            // Nothing is missing, and the clock went on as it should.
            let on = last.is_some_and(|l| l.run == p.run && l.to() == p.from() && l.form == p.form && l.wall(l.to()).abs_diff(p.wall) < 2000);
            match out.sessions.last_mut() {
                Some(s) if on => (s.to, s.end) = (p.to(), end),
                was => {
                    let gap = was.map(|s| p.wall.saturating_sub(s.end));
                    out.sessions.push(Session { from: p.from(), to: p.to(), start: p.wall, end, gap, w: p.w, h: p.h, fps: p.fps });
                }
            }
            last = Some(p);
        }
        out
    }
    /// Where it goes on from a place, which is later than that if there is a gap, and where the video with that ends. The next video
    /// begins with a key.
    pub fn next(&self, at: u64) -> Option<(u64, u64)> {
        let a = lock(&self.0.all);
        a.parts.get(a.parts.partition_point(|p| p.to() <= at)).map(|p| (at.max(p.from()), p.to()))
    }
    /// How long all of it is, in places.
    pub fn long(&self) -> u64 {
        lock(&self.0.all).steps() * STEP
    }
    /// Where the last seconds before `to` begin. It goes back over a gap of up to a minute, but not over a longer one: nobody means last
    /// evening with "just now".
    pub fn back(&self, to: u64, seconds: u32) -> Option<u64> {
        let a = lock(&self.0.all);
        let mut want = seconds as u64 * RATE;
        let mut from = None;
        let mut next: Option<&Info> = None;
        for p in a.parts.iter().rev().filter(|p| p.from() < to) {
            if next.is_some_and(|n| n.run != p.run && n.wall.abs_diff(p.wall(p.to())) > 60_000) {
                break;
            }
            let long = p.to().min(to) - p.from();
            from = Some(p.to().min(to) - long.min(want));
            want = want.saturating_sub(long);
            if want == 0 {
                break;
            }
            next = Some(p);
        }
        from
    }
    /// The videos with what lies between two places, all of them open. They can be read to the end even if they are deleted meanwhile.
    pub fn take(&self, from: u64, to: u64) -> Vec<(Info, File)> {
        let (some, dir) = {
            let a = lock(&self.0.all);
            let first = a.parts.partition_point(|p| p.to() <= from);
            (a.parts.range(first..).take_while(|p| p.from() < to).copied().collect::<Vec<_>>(), a.dir.clone())
        };
        // One that has just gone is as if it had gone before.
        some.into_iter().filter_map(|p| Some((p, ours(&dir.join(file(p.number)), p.number, READ, false).ok()?.0))).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mp4::{Kind as What, Part, Track, Writer};
    use crate::read::tests::Folder;

    pub const ROOM: Limits = Limits { long: 3600 * RATE, bytes: 1 << 40, floor: 0 };
    fn tracks() -> Vec<Track> {
        vec![Track { kind: What::Video { w: 64, h: 64 }, name: "Screen".into(), config: vec![1, 2, 3], main: true }]
    }
    /// Ten seconds of nothing in particular.
    const TEN: u64 = 469;
    fn info(wall: u64) -> Info {
        Info { wall, w: 64, h: 64, fps: 60, form: form(&tracks()), ..Info::default() }
    }
    fn fill(w: &mut Writer<File>, bytes: usize) {
        let mut p = Part::new(0);
        p.add(&vec![7; bytes], (TEN * STEP) as u32, true);
        w.add(&[p]).unwrap();
    }
    fn put(f: &Footage, wall: u64, run: Option<(u64, u64)>, bytes: usize) -> Info {
        let (mut i, part, mut w) = f.begin(info(wall), run, tracks()).unwrap();
        fill(&mut w, bytes);
        i.steps = TEN;
        w.mark(&i.head()).unwrap();
        drop(w.finish().unwrap());
        f.add(i, &part).unwrap();
        i
    }
    /// That many parts without a gap.
    pub fn run(f: &Footage, wall: u64, parts: u64, bytes: usize) {
        let mut on = None;
        for n in 0..parts {
            let i = put(f, wall + n * TEN * STEP * 1000 / RATE, on, bytes);
            on = Some((i.run, i.at + i.steps));
        }
    }
    fn names(d: &Folder) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(d.0.join(NAME)).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| n.starts_with("footage")).collect();
        v.sort();
        v
    }

    #[test]
    fn footage_goes_by_its_length_and_not_by_the_clock() {
        let d = Folder::new("foot-hours");
        let f = Footage::open_with(&d.0, Limits { long: 60 * RATE, ..ROOM }, Box::new(|_| u64::MAX)).unwrap();
        // Last evening still counts this morning.
        run(&f, 1_000_000, 4, 100);
        run(&f, 60_000_000, 2, 100);
        let l = f.list();
        assert_eq!((l.sessions.len(), l.sessions[1].gap.unwrap() / 1000), (2, 58_959));
        f.mark(Mark::new(Kind::Marker, 0, None), STEP).unwrap();
        let kept = f.mark(Mark::new(Kind::Marker, 0, None), TEN * STEP * 3).unwrap();
        run(&f, 60_100_000, 3, 100);
        let l = f.list();
        // As much as was asked for, and at most one part more.
        assert!((60.0..70.1).contains(&l.seconds()), "{}", l.seconds());
        assert_eq!(names(&d).len(), 6);
        assert_eq!(l.marks.iter().map(|m| m.id).collect::<Vec<_>>(), [kept], "the other one went with its footage");
        assert_eq!(l.at(l.wall(l.sessions[1].from + RATE).unwrap()), Some(l.sessions[1].from + RATE));
    }
    #[test]
    fn footage_never_takes_more_room_than_it_may() {
        let d = Folder::new("foot-bytes");
        let f = Footage::open_with(&d.0, Limits { bytes: 1_000_000, ..ROOM }, Box::new(|_| u64::MAX)).unwrap();
        let most = Arc::new(AtomicU64::new(0));
        for n in 0..30 {
            run(&f, n * 10_000, 1, 100_000);
            let on: u64 = names(&d).iter().map(|n| fs::metadata(d.0.join(NAME).join(n)).unwrap().len()).sum();
            most.fetch_max(on, Ordering::Relaxed);
        }
        let most = most.load(Ordering::Relaxed);
        assert!((700_000..900_000).contains(&most), "with room for the one that is being written: {most}");
        // Less from now on.
        f.limit(Limits { bytes: 300_000, ..ROOM });
        assert_eq!(names(&d).len(), 1);
    }
    #[test]
    fn old_footage_goes_when_the_disk_is_nearly_full_but_not_the_last_minute() {
        let d = Folder::new("foot-floor");
        let free = Arc::new(AtomicU64::new(u64::MAX));
        let n = free.clone();
        let f = Footage::open_with(&d.0, Limits { floor: 1_000_000, ..ROOM }, Box::new(move |_| n.load(Ordering::Relaxed))).unwrap();
        run(&f, 0, 20, 100_000);
        assert!(names(&d).len() == 20 && f.room(false));
        // Two or three of them are enough.
        free.store(780_000, Ordering::Relaxed);
        run(&f, 900_000, 1, 100_000);
        assert_eq!((names(&d).len(), f.room(false)), (18, false));
        free.store(0, Ordering::Relaxed);
        run(&f, 900_000, 3, 100_000);
        assert_eq!(names(&d).len(), 6, "a minute");
        free.store(1_050_000, Ordering::Relaxed);
        assert!(f.room(false) && !f.room(true));
    }
    #[test]
    fn old_footage_has_made_room_before_anybody_is_told() {
        let d = Folder::new("foot-room");
        let disk = Arc::new(AtomicU64::new(u64::MAX));
        let n = disk.clone();
        // What is deleted is free again.
        let free = move |dir: &Path| n.load(Ordering::Relaxed).saturating_sub(fs::read_dir(dir).unwrap().flatten().map(|e| e.metadata().map_or(0, |m| m.len())).sum());
        let f = Footage::open_with(&d.0, Limits { floor: 1_000_000, ..ROOM }, Box::new(free)).unwrap();
        run(&f, 0, 20, 100_000);
        let (say, hear) = std::sync::mpsc::channel();
        let (say, g) = (Mutex::new(say), f.clone());
        let w = f.watch(move |c| {
            if matches!(c, Change::Added(_)) {
                lock(&say).send(g.room(false)).unwrap();
            }
        });
        disk.store(3_000_000, Ordering::Relaxed);
        run(&f, 900_000, 2, 100_000);
        assert_eq!(hear.try_iter().collect::<Vec<_>>(), [true, true]);
        let was = names(&d).len();
        assert!((18..20).contains(&was), "{was}");
        // Another program takes some more, and nothing new comes. A little more than needed goes, so that it does not stop again at once.
        disk.fetch_sub(100_000, Ordering::Relaxed);
        assert!(f.room(false) && f.room(true) && names(&d).len() < was);
        disk.store(0, Ordering::Relaxed);
        assert!(!f.room(false) && names(&d).len() == 6, "the last minute stays");
        drop(w);
    }
    #[test]
    fn what_lies_over_something_else_does_not_stay_on_the_disk() {
        let d = Folder::new("foot-over");
        let f = Footage::open(&d.0, ROOM).unwrap();
        let i = put(&f, 0, None, 100);
        put(&f, 5000, Some((i.run, i.at + TEN / 2)), 100);
        run(&f, 100_000, 1, 100);
        f.close();
        let f = Footage::open(&d.0, ROOM).unwrap();
        assert_eq!((f.list().sessions.len(), names(&d).len()), (2, 2));
    }
    #[test]
    fn a_video_that_cannot_be_finished_now_stays_for_the_next_start() {
        let d = Folder::new("foot-later");
        let f = Footage::open(&d.0, ROOM).unwrap();
        let (i, part, mut w) = f.begin(info(0), None, tracks()).unwrap();
        fill(&mut w, 5000);
        drop(w);
        assert!(rescue(&d.0.join(NAME), i.number, |_| Err(io::ErrorKind::StorageFull.into())).is_err() && part.exists());
        f.close();
        let f = Footage::open(&d.0, ROOM).unwrap();
        assert!(!part.exists() && f.list().sessions.len() == 1);
        // One that nobody writes any more goes with all the others.
        let (i, part, mut w) = f.begin(info(0), None, tracks()).unwrap();
        fill(&mut w, 5000);
        drop(w);
        lock(&f.0.all).closed(i.number);
        f.clear().unwrap();
        assert!(!part.exists() && names(&d).is_empty());
    }
    #[test]
    fn a_mark_that_cannot_be_written_yet_is_not_lost() {
        let d = Folder::new("foot-mark");
        let f = Footage::open(&d.0, ROOM).unwrap();
        run(&f, 0, 1, 100);
        let held = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(d.0.join(NAME).join(MARKS)).unwrap();
        for at in [1, 2] {
            f.mark(Mark::new(Kind::Marker, 0, None), at * STEP).unwrap();
        }
        assert_eq!(f.list().marks.len(), 2);
        drop(held);
        run(&f, 20_000, 1, 100);
        f.close();
        assert_eq!(Footage::open(&d.0, ROOM).unwrap().list().marks.len(), 2);
    }
    #[test]
    fn a_clock_that_goes_back_changes_no_order() {
        let d = Folder::new("foot-clock");
        let f = Footage::open(&d.0, ROOM).unwrap();
        run(&f, 7_200_000, 2, 100);
        run(&f, 3_600_000, 2, 100);
        // It is set back in the middle, too.
        let i = put(&f, 9_000_000, None, 100);
        put(&f, 1_000_000, Some((i.run, i.at + i.steps)), 100);
        let l = f.list();
        assert_eq!(l.sessions.iter().map(|s| s.start).collect::<Vec<_>>(), [7_200_000, 3_600_000, 9_000_000, 1_000_000]);
        assert_eq!((l.sessions[1].gap, l.sessions[3].gap), (Some(0), Some(0)));
        assert!(l.sessions.windows(2).all(|s| s[0].to == s[1].from));
        f.close();
        assert_eq!(Footage::open(&d.0, ROOM).unwrap().list(), l);
        // The oldest is the one that was recorded first, not the one with the earliest time.
        fs::remove_file(d.0.join(NAME).join(LIST)).unwrap();
        let f = Footage::open(&d.0, Limits { long: 25 * RATE, ..ROOM }).unwrap();
        assert!(Footage::open(&d.0, ROOM).is_err(), "somebody has it open");
        assert_eq!(f.list().sessions.iter().map(|s| s.start / 100_000).collect::<Vec<_>>(), [36, 90, 10]);
    }
    #[test]
    fn the_list_is_made_again_and_cut_off_parts_are_finished() {
        let d = Folder::new("foot-crash");
        let f = Footage::open(&d.0, ROOM).unwrap();
        run(&f, 1000, 3, 5000);
        f.mark(Mark::new(Kind::Marker, 5, None), 3 * STEP).unwrap();
        // The power goes in the middle of the fourth, and one had only just begun.
        let (_, part, mut w) = f.begin(info(99_000), None, tracks()).unwrap();
        fill(&mut w, 5000);
        drop(w);
        let mut torn = File::options().append(true).open(&part).unwrap();
        torn.write_all(&[0, 0, 9, 9, b'm', b'o', b'o', b'f', 1, 2]).unwrap();
        drop(torn);
        let (_, empty, w) = f.begin(info(99_000), None, tracks()).unwrap();
        drop(w);
        let was = f.list();
        f.close();
        let dir = d.0.join(NAME);
        fs::remove_file(dir.join(LIST)).unwrap();
        let f = Footage::open(&d.0, ROOM).unwrap();
        let l = f.list();
        assert_eq!((l.sessions.len(), &l.sessions[0], &l.marks), (2, &was.sessions[0], &was.marks));
        assert!((l.sessions[1].to - l.sessions[1].from).abs_diff(TEN * STEP) <= STEP, "all that was written");
        assert!(!part.exists() && !empty.exists());
        // A line that was torn costs nothing either.
        f.close();
        let mut t = fs::read(dir.join(LIST)).unwrap();
        t.truncate(t.len() - 20);
        fs::write(dir.join(LIST), t).unwrap();
        assert_eq!(Footage::open(&d.0, ROOM).unwrap().list(), l);
    }
    #[test]
    fn nothing_that_is_not_ours_is_touched() {
        let d = Folder::new("foot-foreign");
        let dir = d.0.join(NAME);
        fs::create_dir_all(dir.join("footage-0000000003.mp4")).unwrap();
        fs::write(d.0.join("holiday.mp4"), b"outside").unwrap();
        // Names like ours, and names nearly like ours.
        for n in ["footage-0000000001.mp4", "footage-0000000002.mp4.part", "footage-4.mp4", "footage-0000000005.mp4.bak", "footage--000000006.mp4", "notes.txt", "list.0.new"] {
            fs::write(dir.join(n), format!("somebody's {n}")).unwrap();
        }
        let f = Footage::open(&d.0, Limits { long: 20 * RATE, ..ROOM }).unwrap();
        run(&f, 0, 2, 100);
        assert!(names(&d).contains(&"footage-0000000004.mp4".to_string()), "it goes around them");
        // One of ours under another number, and a link in the place of one of ours.
        let ours = dir.join("footage-0000000004.mp4");
        fs::copy(&ours, dir.join("footage-0000000050.mp4")).unwrap();
        fs::copy(&ours, d.0.join("kept.mp4")).unwrap();
        fs::remove_file(&ours).unwrap();
        let linked = std::os::windows::fs::symlink_file(d.0.join("kept.mp4"), &ours).is_ok();
        f.close();
        let f = Footage::open(&d.0, Limits { long: 20 * RATE, ..ROOM }).unwrap();
        run(&f, 100_000, 6, 100);
        f.clear().unwrap();
        for n in ["footage-0000000001.mp4", "footage-0000000002.mp4.part", "footage-4.mp4", "footage-0000000005.mp4.bak", "footage--000000006.mp4", "notes.txt", "list.0.new"] {
            assert_eq!(fs::read(dir.join(n)).unwrap(), format!("somebody's {n}").as_bytes());
        }
        assert!(dir.join("footage-0000000003.mp4").is_dir() && dir.join("footage-0000000050.mp4").exists() && d.0.join("kept.mp4").exists());
        assert!(!linked || fs::symlink_metadata(&ours).is_ok());
        println!("with a link: {linked}");
        // A list that leads to one that is not ours.
        f.close();
        let i = Info { number: 1, run: 1, at: 0, steps: 5, bytes: 33, ..info(0) };
        let bytes = fs::metadata(dir.join("footage-0000000001.mp4")).unwrap().len();
        fs::write(dir.join(LIST), format!("{HEAD}\n{}\n", serde_json::to_string(&Info { bytes, ..i }).unwrap())).unwrap();
        let f = Footage::open(&d.0, ROOM).unwrap();
        assert!(f.take(0, 100).is_empty());
        f.clear().unwrap();
        assert!(dir.join("footage-0000000001.mp4").exists());
        // Something else with the name of our list stays as it is, and there is no footage here.
        f.close();
        fs::write(dir.join(LIST), b"milk, bread").unwrap();
        assert!(Footage::open(&d.0, ROOM).is_err());
        assert_eq!(fs::read(dir.join(LIST)).unwrap(), b"milk, bread");
    }
    #[test]
    fn a_folder_that_is_a_link_is_not_used() {
        let d = Folder::new("foot-link");
        let to = d.0.join("elsewhere");
        fs::create_dir_all(&to).unwrap();
        // A junction needs no rights, unlike a link.
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.0.join(NAME)).arg(&to).output().unwrap();
        assert!(made.status.success());
        assert!(Footage::open(&d.0, ROOM).is_err());
        assert_eq!(fs::read_dir(&to).unwrap().count(), 0);
        fs::remove_dir(d.0.join(NAME)).unwrap();
    }
    #[test]
    fn eight_hours_are_there_at_once() {
        let d = Folder::new("foot-long");
        let f = Footage::open(&d.0, Limits { long: 9 * 3600 * RATE, ..ROOM }).unwrap();
        let mut on = None;
        for n in 0..2880u64 {
            // Without waiting for the disk each time, as [`Writer::finish`] would.
            let (mut i, part, mut w) = f.begin(info(n * 10_005), on, tracks()).unwrap();
            i.steps = TEN;
            w.mark(&i.head()).unwrap();
            drop(w);
            f.add(i, &part).unwrap();
            on = Some((i.run, i.at + i.steps));
        }
        let was = f.list();
        assert_eq!((was.sessions.len(), was.seconds().round()), (1, 28_815.0));
        f.close();
        let t = std::time::Instant::now();
        let f = Footage::open(&d.0, Limits { long: 9 * 3600 * RATE, ..ROOM }).unwrap();
        let with = t.elapsed();
        assert_eq!(f.list(), was);
        f.close();
        fs::remove_file(d.0.join(NAME).join(LIST)).unwrap();
        let t = std::time::Instant::now();
        let f = Footage::open(&d.0, Limits { long: 9 * 3600 * RATE, ..ROOM }).unwrap();
        println!("8 hours open in {with:?}, and without the list in {:?}", t.elapsed());
        assert_eq!(f.list(), was);
        assert!(with.as_millis() < 1000, "{with:?}");
        assert!(size_of::<Info>() * 2880 < 300_000);
    }
    #[test]
    fn whoever_reads_keeps_what_is_deleted_meanwhile() {
        let d = Folder::new("foot-reader");
        let f = Footage::open(&d.0, Limits { long: 20 * RATE, ..ROOM }).unwrap();
        let (say, hear) = std::sync::mpsc::channel();
        let say = Mutex::new(say);
        let w = f.watch(move |c| lock(&say).send(c).unwrap());
        run(&f, 0, 2, 5000);
        let mut held = f.take(0, 5 * RATE);
        run(&f, 100_000, 4, 5000);
        assert!(f.take(0, 5 * RATE).is_empty(), "it is out of the list");
        let m = Movie::read(&mut held[0].1).unwrap();
        let mut b = vec![0; 5000];
        held[0].1.seek(SeekFrom::Start(m.samples[0][0].at)).unwrap();
        held[0].1.read_exact(&mut b).unwrap();
        assert_eq!(b, [7; 5000]);
        let all: Vec<Change> = hear.try_iter().collect();
        assert!(all.contains(&Change::Added(2 * TEN * STEP)) && all.contains(&Change::Removed(TEN * STEP)), "{all:?}");
        drop(w);
        f.clear().unwrap();
        assert!(hear.try_recv().is_err() && names(&d).is_empty() && f.list().sessions.is_empty());
    }
}
