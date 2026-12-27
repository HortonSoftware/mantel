//! What is kept in the folder of the module: the sets, and what was open last. Titles and folders are nobody else's business, so the
//! files are sealed by Windows for this person on this computer.
use crate::desk::{seal, unseal};
use crate::set::{Set, KEYS, LONGEST};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const SETS: &str = "sets.bin";
const DAYS: &str = "days.bin";
const MOST: usize = 50;
/// A sign-in shorter than this, in milliseconds, may only be one of several restarts.
const LIVED: i64 = 10 * 60_000;
pub const GONE: &str = "It is not there any more.";

#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    next: u64,
    sets: Vec<Set>,
}

/// What was open at some time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    /// Which sign-in that was.
    pub signed: i64,
    pub time: u64,
    pub set: Set,
}
/// Whether that sign-in had lasted for a while at this time. It counts from 1601, in ten millionths of a second.
pub fn lived(signed: i64, at: u64) -> bool {
    at as i64 > signed / 10_000 - 11_644_473_600_000 + LIVED
}
#[derive(Default, Serialize, Deserialize)]
struct Days {
    today: Option<Snap>,
    /// The last one of the sign-in before.
    before: Option<Snap>,
    /// It has been offered, whatever came of it.
    offered: bool,
    /// When, while the offer stands.
    offer: Option<u64>,
}

pub struct Store {
    folder: PathBuf,
    kept: Kept,
    days: Days,
}

fn read<T: DeserializeOwned + Default>(folder: &Path, name: &str) -> io::Result<T> {
    let file = folder.join(name);
    let sealed = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    match unseal(&sealed).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) => Ok(v),
        None => {
            // Kept, in case it can be read again, such as after a password was set back.
            std::fs::rename(&file, folder.join(format!("{name}.broken")))?;
            Ok(T::default())
        }
    }
}
/// Beside the old one first, so that there always is a whole one.
fn write<T: Serialize>(folder: &Path, name: &str, v: &T) -> Result<(), String> {
    let (file, new) = (folder.join(name), folder.join(format!("{name}.new")));
    let put = || -> io::Result<()> {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(&seal(&serde_json::to_vec(v)?).map_err(io::Error::other)?)?;
        // Or after a power cut the new name could stand for a file with nothing in it.
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, &file)
    };
    put().map_err(|e| format!("It could not be saved: {}", e.kind()))
}

impl Store {
    pub fn open(folder: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(folder)?;
        let mut kept: Kept = read(folder, SETS)?;
        kept.next = kept.next.max(kept.sets.iter().map(|s| s.id + 1).max().unwrap_or(1));
        Ok(Store { folder: folder.into(), kept, days: read(folder, DAYS)? })
    }
    /// What could not be written does not count, or trying again would keep it twice.
    fn write(&mut self, old: Kept) -> Result<(), String> {
        write(&self.folder, SETS, &self.kept).inspect_err(|_| self.kept = old)
    }

    pub fn sets(&self) -> &[Set] {
        &self.kept.sets
    }
    pub fn get(&self, id: u64) -> Option<&Set> {
        self.kept.sets.iter().find(|s| s.id == id)
    }
    pub fn with_key(&self, key: u8) -> Option<&Set> {
        self.kept.sets.iter().find(|s| s.key == Some(key))
    }
    pub fn free_key(&self) -> Option<u8> {
        (1..=KEYS).find(|k| self.with_key(*k).is_none())
    }
    /// A new one if its id is 0. The shortcut is taken from the one that had it.
    pub fn save(&mut self, mut set: Set) -> Result<u64, String> {
        set.name = set.name.trim().chars().filter(|c| !c.is_control()).take(LONGEST).collect();
        if set.name.is_empty() {
            return Err("It needs a name.".into());
        }
        if set.items.is_empty() {
            return Err("Nothing belongs to it yet.".into());
        }
        let at = self.kept.sets.iter().position(|s| s.id == set.id);
        if set.id != 0 && at.is_none() {
            return Err(GONE.into());
        }
        if at.is_none() && self.kept.sets.len() >= MOST {
            return Err(format!("There are {MOST} already."));
        }
        let old = self.kept.clone();
        for s in &mut self.kept.sets {
            s.key.take_if(|k| Some(*k) == set.key);
        }
        let id = match at {
            Some(at) => {
                let id = set.id;
                self.kept.sets[at] = set;
                id
            }
            None => {
                set.id = self.kept.next;
                self.kept.next += 1;
                self.kept.sets.push(set);
                self.kept.next - 1
            }
        };
        self.write(old).map(|()| id)
    }
    pub fn delete(&mut self, id: u64) -> Result<(), String> {
        let old = self.kept.clone();
        self.kept.sets.retain(|s| s.id != id);
        if self.kept.sets.len() == old.sets.len() {
            return Err(GONE.into());
        }
        self.write(old)
    }

    fn write_days(&self) -> Result<(), String> {
        write(&self.folder, DAYS, &self.days)
    }
    /// Once at the start. What was open at the sign-in before is now what can be offered.
    pub fn sign_in(&mut self, signed: i64) {
        if let Some(today) = self.days.today.take_if(|t| t.signed != signed) {
            // After an update Windows may start twice. The few windows of the time between are not what was open yesterday.
            let fuller = |b: &Snap| !lived(today.signed, today.time) && today.set.items.len() < b.set.items.len();
            let before = self.days.before.take().filter(fuller).unwrap_or(today);
            self.days = Days { before: Some(before), ..Days::default() };
            // If the disk is full it is done again at the next start, and offered again.
            let _ = self.write_days();
        }
    }
    pub fn today(&mut self, snap: Snap) {
        self.days.today = Some(snap);
        let _ = self.write_days();
    }
    pub fn before(&self) -> Option<&Snap> {
        self.days.before.as_ref()
    }
    /// Still to be offered.
    pub fn unasked(&self) -> bool {
        self.days.before.is_some() && !self.days.offered
    }
    /// None: there is no need to.
    pub fn offer(&mut self, at: Option<u64>) {
        (self.days.offered, self.days.offer) = (true, at);
        let _ = self.write_days();
    }
    pub fn offered(&self) -> Option<u64> {
        self.days.offer
    }
    /// The person does not want it to be kept.
    pub fn forget(&mut self) {
        if self.days.today.is_some() || self.days.before.is_some() {
            self.days = Days::default();
            let _ = self.write_days();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::geom::area;
    use crate::matching::tests::{item, set};
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct Folder(pub PathBuf);
    impl Folder {
        pub fn new() -> Folder {
            static N: AtomicU32 = AtomicU32::new(0);
            Folder(std::env::temp_dir().join(format!("mantel-workspaces-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn new(name: &str, key: Option<u8>) -> Set {
        Set { id: 0, name: name.into(), key, ..set(vec![item("boat.exe", "Harbour at dusk", area(0, 0, 900, 600))]) }
    }

    #[test]
    fn sets_are_kept_and_cannot_be_read_by_others() {
        let f = Folder::new();
        let mut s = Store::open(&f.0).unwrap();
        let (a, b) = (s.save(new(" Work ", Some(1))).unwrap(), s.save(new("Code", Some(2))).unwrap());
        assert_eq!((s.get(a).unwrap().name.as_str(), s.free_key()), ("Work", Some(3)));
        // The shortcut goes with the last word.
        s.save(Set { key: Some(1), ..s.get(b).unwrap().clone() }).unwrap();
        assert_eq!((s.with_key(1).map(|s| s.id), s.get(a).unwrap().key, s.free_key()), (Some(b), None, Some(2)));
        let raw = std::fs::read(f.0.join(SETS)).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"Harbour") && !raw.windows(4).any(|w| w == b"Work"));
        let mut again = Store::open(&f.0).unwrap();
        assert_eq!(again.sets(), s.sets());
        again.delete(b).unwrap();
        assert!(again.delete(b).is_err() && again.save(Set { id: b, ..new("Code", None) }).is_err());
        assert!(again.save(new(" ", None)).is_err() && again.save(Set { items: vec![], ..new("X", None) }).is_err());
        assert!(again.save(new("New", None)).unwrap() > b, "no number is given twice");
        std::fs::write(f.0.join(SETS), "{").unwrap();
        assert!(Store::open(&f.0).unwrap().sets().is_empty() && f.0.join("sets.bin.broken").exists());
    }
    #[test]
    fn what_could_not_be_written_is_not_there_twice_later() {
        let f = Folder::new();
        let mut s = Store::open(&f.0).unwrap();
        let a = s.save(new("Work", Some(1))).unwrap();
        // Nothing can be written where a folder stands.
        let way = f.0.join("sets.bin.new");
        std::fs::create_dir(&way).unwrap();
        assert!(s.save(new("Code", Some(1))).is_err() && s.delete(a).is_err());
        assert_eq!((s.sets().len(), s.with_key(1).map(|s| s.id)), (1, Some(a)));
        std::fs::remove_dir(&way).unwrap();
        s.save(new("Code", None)).unwrap();
        assert_eq!(Store::open(&f.0).unwrap().sets().len(), 2);
    }
    #[test]
    fn a_restart_in_between_does_not_take_the_place_of_yesterday() {
        let f = Folder::new();
        // Signed in at this time, in the way of Windows.
        let day = |d: i64| (11_644_473_600_000 + 1_790_000_000_000 + d * 86_400_000) * 10_000;
        let at = |d: i64, minutes: u64| 1_790_000_000_000 + d as u64 * 86_400_000 + minutes * 60_000;
        let snap = |d: i64, minutes, n: usize| Snap { signed: day(d), time: at(d, minutes), set: Set { items: vec![item("boat.exe", "", area(0, 0, 900, 600)); n], ..new("x", None) } };
        let many = |s: &Store| s.before().unwrap().set.items.len();
        let mut s = Store::open(&f.0).unwrap();
        s.today(snap(0, 300, 5));
        s.sign_in(day(1));
        s.offer(Some(9));
        s.today(snap(1, 1, 1));
        s.sign_in(day(2));
        assert_eq!((many(&s), s.unasked(), s.offered()), (5, true, None));
        // Whoever has worked with one window all day had one window.
        s.today(snap(2, 300, 1));
        s.sign_in(day(3));
        assert_eq!(many(&s), 1);
    }
    #[test]
    fn the_day_before_is_offered_once() {
        let f = Folder::new();
        let snap = |signed, name: &str| Snap { signed, time: 5, set: new(name, None) };
        let mut s = Store::open(&f.0).unwrap();
        s.sign_in(1);
        assert!(!s.unasked() && s.before().is_none(), "the first time there is nothing");
        s.today(snap(1, "One"));
        s.today(snap(1, "Two"));
        let mut s = Store::open(&f.0).unwrap();
        s.sign_in(1);
        assert!(!s.unasked(), "only the module has been started anew");
        let mut s = Store::open(&f.0).unwrap();
        s.sign_in(2);
        assert!(s.unasked() && s.before().unwrap().set.name == "Two");
        s.offer(Some(9));
        s.today(snap(2, "Three"));
        let mut s = Store::open(&f.0).unwrap();
        s.sign_in(2);
        assert_eq!((s.unasked(), s.offered(), s.before().unwrap().set.name.as_str()), (false, Some(9), "Two"));
        s.offer(None);
        s.sign_in(3);
        assert!(s.unasked() && s.before().unwrap().set.name == "Three");
        s.forget();
        assert!(!s.unasked() && Store::open(&f.0).unwrap().before().is_none());
    }
}
