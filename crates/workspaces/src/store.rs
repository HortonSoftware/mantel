//! What is kept in the folder of the module: the sets, and what was open last. Titles and folders are nobody else's business, so the
//! files are sealed by Windows for this person on this computer.
use crate::desk::{seal, unseal};
use crate::set::{Set, KEYS, LONGEST};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const SETS: &str = "sets.bin";
const DAYS: &str = "days.bin";
const MOST: usize = 50;
pub const GONE: &str = "It is not there any more.";

#[derive(Default, Serialize, Deserialize)]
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
        std::fs::write(&new, seal(&serde_json::to_vec(v)?).map_err(io::Error::other)?)?;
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
    fn write(&self) -> Result<(), String> {
        write(&self.folder, SETS, &self.kept)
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
        self.write().map(|()| id)
    }
    pub fn delete(&mut self, id: u64) -> Result<(), String> {
        let n = self.kept.sets.len();
        self.kept.sets.retain(|s| s.id != id);
        if self.kept.sets.len() == n {
            return Err(GONE.into());
        }
        self.write()
    }

    fn write_days(&self) -> Result<(), String> {
        write(&self.folder, DAYS, &self.days)
    }
    /// Once at the start. What was open at the sign-in before is now what can be offered.
    pub fn sign_in(&mut self, signed: i64) {
        if self.days.today.as_ref().is_some_and(|t| t.signed != signed) {
            self.days = Days { before: self.days.today.take(), ..Days::default() };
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
