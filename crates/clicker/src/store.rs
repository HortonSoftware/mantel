//! What is kept in the folder of the module: how it clicks now, and the presets. Nothing in it says that it was running, so nothing can
//! start by itself after a restart.
use crate::plan::{Button, End, Kind, Plan};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "clicker.json";
const MOST: usize = 50;
pub const LONGEST: usize = 40;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Never given twice.
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub plan: Plan,
    /// How often something was started with it, and when for the last time.
    #[serde(default)]
    pub uses: u64,
    #[serde(default)]
    pub last: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    now: Plan,
    next: u64,
    presets: Vec<Preset>,
}
impl Default for Kept {
    /// To begin with. They can be deleted, and do not come back.
    fn default() -> Self {
        let one = |id, name: &str, plan| Preset { id, name: name.into(), plan, uses: 0, last: 0 };
        let p = Plan::default;
        let presets = vec![
            one(1, "Steady", p()),
            one(2, "Fast", Plan { rate: 50.0, end: End::Clicks(5000), ..p() }),
            one(3, "Hold", Plan { rate: 1.0, per: crate::plan::Per::Minute, kind: Kind::Hold, button: Button::Left, ..p() }),
        ];
        Kept { now: p(), next: 4, presets }
    }
}

pub struct Store {
    file: PathBuf,
    kept: Kept,
}

impl Store {
    pub fn open(folder: &Path) -> io::Result<Store> {
        std::fs::create_dir_all(folder)?;
        let file = folder.join(FILE);
        let mut kept: Kept = match std::fs::read(&file) {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(k) => k,
                Err(_) => {
                    // Kept, in case somebody wants to look what was in it.
                    std::fs::rename(&file, folder.join("clicker.broken.json"))?;
                    Kept::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Kept::default(),
            Err(e) => return Err(e),
        };
        kept.now = kept.now.fit();
        kept.presets.truncate(MOST);
        for p in &mut kept.presets {
            p.plan = std::mem::take(&mut p.plan).fit();
        }
        kept.next = kept.next.max(kept.presets.iter().map(|p| p.id + 1).max().unwrap_or(1));
        Ok(Store { file, kept })
    }
    /// Beside the old one first, so that there always is a whole one.
    fn write(&self) -> Result<(), String> {
        let new = self.file.with_extension("new");
        let put = || std::fs::write(&new, serde_json::to_vec_pretty(&self.kept)?).and_then(|()| std::fs::rename(&new, &self.file));
        put().map_err(|e| format!("It could not be saved: {e}"))
    }

    pub fn now(&self) -> &Plan {
        &self.kept.now
    }
    pub fn change(&mut self, f: impl FnOnce(&mut Plan)) -> Result<(), String> {
        let mut p = self.kept.now.clone();
        f(&mut p);
        let p = p.fit();
        if p == self.kept.now {
            return Ok(());
        }
        self.kept.now = p;
        self.write()
    }

    /// The one that is used most first; of those that are used as often, the one that was used last.
    pub fn presets(&self) -> Vec<&Preset> {
        let mut all: Vec<_> = self.kept.presets.iter().collect();
        all.sort_by_key(|p| (Reverse(p.uses), Reverse(p.last), p.id));
        all
    }
    pub fn get(&self, id: u64) -> Option<&Preset> {
        self.kept.presets.iter().find(|p| p.id == id)
    }
    /// The one that is just what is set now.
    pub fn current(&self) -> Option<u64> {
        self.presets().iter().find(|p| p.plan == self.kept.now).map(|p| p.id)
    }
    pub fn take(&mut self, id: u64) -> Result<(), String> {
        let plan = self.get(id).ok_or("This preset is not there any more.")?.plan.clone();
        self.change(|p| *p = plan)
    }
    /// What is set now, under this name. If there is one that is called so, it is changed.
    pub fn save(&mut self, name: &str) -> Result<u64, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("A preset needs a name.".into());
        }
        let name: String = name.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
        let now = self.kept.now.clone();
        if let Some(p) = self.kept.presets.iter_mut().find(|p| p.name.to_lowercase() == name.to_lowercase()) {
            (p.name, p.plan) = (name, now);
            let id = p.id;
            return self.write().map(|()| id);
        }
        if self.kept.presets.len() >= MOST {
            return Err(format!("There are {MOST} presets already."));
        }
        let id = self.kept.next;
        self.kept.next += 1;
        self.kept.presets.push(Preset { id, name, plan: now, uses: 0, last: 0 });
        self.write().map(|()| id)
    }
    pub fn delete(&mut self, id: u64) -> Result<(), String> {
        let n = self.kept.presets.len();
        self.kept.presets.retain(|p| p.id != id);
        if self.kept.presets.len() == n {
            return Err("This preset is not there any more.".into());
        }
        self.write()
    }
    /// Something was started with what is set now.
    pub fn used(&mut self, at: u64) {
        let Some(id) = self.current() else { return };
        if let Some(p) = self.kept.presets.iter_mut().find(|p| p.id == id) {
            (p.uses, p.last) = (p.uses + 1, at);
        }
        // Only the order hangs on it.
        let _ = self.write();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct Folder(pub PathBuf);
    impl Folder {
        pub fn new() -> Folder {
            static N: AtomicU32 = AtomicU32::new(0);
            Folder(std::env::temp_dir().join(format!("mantel-clicker-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn names(s: &Store) -> Vec<String> {
        s.presets().iter().map(|p| p.name.clone()).collect()
    }

    #[test]
    fn presets_are_kept_and_the_most_used_comes_first() {
        let f = Folder::new();
        let mut s = Store::open(&f.0).unwrap();
        assert_eq!(names(&s), ["Steady", "Fast", "Hold"]);
        s.change(|p| p.rate = 3.0).unwrap();
        assert_eq!(s.current(), None);
        let id = s.save("  Harbour ").unwrap();
        assert_eq!((s.current(), names(&s)), (Some(id), ["Steady", "Fast", "Hold", "Harbour"].map(String::from).to_vec()));
        s.used(100);
        s.take(2).unwrap();
        assert_eq!((s.now().rate, s.now().end), (50.0, End::Clicks(5000)));
        s.used(200);
        assert_eq!(names(&s), ["Fast", "Harbour", "Steady", "Hold"], "as often, but later");
        s.take(id).unwrap();
        s.used(300);
        // The same name in other letters is the same preset, and keeps its place.
        s.change(|p| p.rate = 4.0).unwrap();
        assert_eq!(s.save("HARBOUR"), Ok(id));
        assert_eq!((s.get(id).unwrap().plan.rate, s.get(id).unwrap().uses), (4.0, 2));
        let again = Store::open(&f.0).unwrap();
        assert_eq!((names(&again), again.kept == s.kept), (["HARBOUR", "Fast", "Steady", "Hold"].map(String::from).to_vec(), true));
        for id in again.kept.presets.iter().map(|p| p.id) {
            s.delete(id).unwrap();
        }
        assert!(s.delete(id).is_err() && s.take(id).is_err() && s.save(" ").is_err());
        assert!(names(&Store::open(&f.0).unwrap()).is_empty(), "deleted ones do not come back");
        assert!(s.save("New").unwrap() > id, "no number is given twice");
    }
    #[test]
    fn a_file_from_elsewhere_passes_no_limit() {
        let f = Folder::new();
        std::fs::create_dir_all(&f.0).unwrap();
        let file = f.0.join(FILE);
        std::fs::write(&file, r#"{"now":{"rate":1e9,"spread":4000,"running":true},"next":1,"presets":[{"id":9,"name":"Wild","plan":{"rate":-1,"end":{"clicks":99999999999}}}]}"#).unwrap();
        let mut s = Store::open(&f.0).unwrap();
        assert_eq!((s.now().rate, s.now().spread, s.get(9).unwrap().plan.rate), (500.0, 50, 10.0));
        assert_eq!(s.get(9).unwrap().plan.clicks(), crate::plan::MOST_CLICKS);
        assert_eq!(s.save("Next"), Ok(10));
        std::fs::write(&file, "{").unwrap();
        assert_eq!(names(&Store::open(&f.0).unwrap()).len(), 3);
        assert!(f.0.join("clicker.broken.json").exists());
    }
}
