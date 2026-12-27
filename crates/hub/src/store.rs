//! Files that are there in full or not at all.

use crate::lock;
use mantel_protocol::{events, Manifest, Map, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Writes beside the file and then puts it in its place in one step. Whoever dies in between leaves the old one.
/// One writer per file.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(".new");
    let mut file = File::create(&beside)?;
    file.write_all(bytes)?;
    // Or the name could reach the disk before the contents.
    file.sync_all()?;
    drop(file);
    let mut tries = 0;
    loop {
        match fs::rename(&beside, path) {
            // Something that looks at every new file has it open for a moment.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

/// Nothing if there is no file. One that cannot be read is put aside, for a person to look at, and counts as none; then `broken` is told.
pub(crate) fn read<T: for<'a> Deserialize<'a>>(path: &Path, broken: impl FnOnce()) -> io::Result<Option<T>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        // Not the same as none: writing now would take away what is there.
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Ok(Some(v)),
        Err(_) => {
            fs::rename(path, path.with_extension("broken.json"))?;
            broken();
            Ok(None)
        }
    }
}

/// The settings of all modules, one file each, with only what the person has changed. So a new default of a
/// module reaches whoever never touched the setting.
pub struct Settings {
    folder: PathBuf,
    changed: Mutex<HashMap<String, Map<String, Value>>>,
}

#[derive(Debug)]
pub enum SetError {
    /// There is no such setting.
    Unknown,
    /// It does not fit, and why.
    Unfit(String),
    Io(io::Error),
}

impl Settings {
    pub fn new(folder: PathBuf) -> Settings {
        Settings { folder, changed: Mutex::default() }
    }

    fn path(&self, module: &str) -> PathBuf {
        self.folder.join(format!("{module}.json"))
    }

    /// Runs `then` with every setting of the module, defaults included, before anybody can change one.
    pub fn all(&self, manifest: &Manifest, broken: impl FnOnce(), then: impl FnOnce(Value)) -> io::Result<()> {
        let mut changed = lock(&self.changed);
        then(all(self.of(&mut changed, manifest, broken)?, manifest));
        Ok(())
    }

    /// What the person has changed.
    fn of<'a>(&self, changed: &'a mut HashMap<String, Map<String, Value>>, manifest: &Manifest, broken: impl FnOnce()) -> io::Result<&'a mut Map<String, Value>> {
        if !changed.contains_key(&manifest.id) {
            let read = read(&self.path(&manifest.id), broken)?.unwrap_or_default();
            changed.insert(manifest.id.clone(), read);
        }
        Ok(changed.entry(manifest.id.clone()).or_default())
    }

    /// Null goes back to the default. It is on the disk before `then` runs and this returns.
    pub fn set(&self, manifest: &Manifest, key: &str, value: Value, then: impl FnOnce(Value)) -> Result<(), SetError> {
        let setting = manifest.setting(key).ok_or(SetError::Unknown)?;
        if !value.is_null() {
            setting.value.check(&value).map_err(SetError::Unfit)?;
        }
        let mut changed = lock(&self.changed);
        let mine = self.of(&mut changed, manifest, || ()).map_err(SetError::Io)?;
        let mut next = mine.clone();
        if value.is_null() {
            next.shift_remove(key);
        } else {
            next.insert(key.into(), value);
        }
        let now = all(&next, manifest);
        // Before it is written: they go out together, and none would arrive any more.
        if !events::fits(&now) {
            return Err(SetError::Unfit("all settings of a module together have to fit on a line; larger data goes as the path of a file".into()));
        }
        if next != *mine {
            let text = serde_json::to_vec_pretty(&next).map_err(|e| SetError::Io(e.into()))?;
            write(&self.path(&manifest.id), &text).map_err(SetError::Io)?;
            *mine = next;
        }
        then(now);
        Ok(())
    }
}

/// Every setting of the module. What an older or newer version left and does not fit is passed over and stays in the file.
fn all(changed: &Map<String, Value>, manifest: &Manifest) -> Value {
    let now = |s: &mantel_protocol::manifest::Setting| changed.get(&s.key).filter(|v| s.value.check(v).is_ok()).unwrap_or(&s.default).clone();
    Value::Object(manifest.settings.iter().map(|s| (s.key.clone(), now(s))).collect())
}

/// What Core remembers of a module between two starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    /// Switched off by the person. A new module is on.
    pub off: bool,
    /// The newest version that has written the data.
    pub data_version: u32,
}

pub struct Memory {
    path: PathBuf,
    modules: BTreeMap<String, Remembered>,
}

impl Memory {
    pub fn open(path: PathBuf, broken: impl FnOnce()) -> io::Result<Memory> {
        let modules = read(&path, broken)?.unwrap_or_default();
        Ok(Memory { path, modules })
    }

    pub fn of(&self, module: &str) -> Remembered {
        self.modules.get(module).cloned().unwrap_or_default()
    }

    /// If it cannot be written, nothing has changed, so the next try writes it again.
    pub fn change(&mut self, module: &str, f: impl FnOnce(&mut Remembered)) -> io::Result<()> {
        let mut next = self.of(module);
        f(&mut next);
        if next != self.of(module) {
            let mut all = self.modules.clone();
            all.insert(module.into(), next);
            write(&self.path, &serde_json::to_vec_pretty(&all)?)?;
            self.modules = all;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;

    fn manifest() -> Manifest {
        let text = json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 0 }, "program": "demo.exe", "data_version": 1,
            "settings": [
                { "key": "size", "title": "Size", "value": { "type": "integer", "minimum": 1, "maximum": 9 }, "default": 3 },
                { "key": "form", "title": "Form", "value": { "enum": ["round", "square"] }, "default": "round" }
            ]
        });
        Manifest::read(&text.to_string()).unwrap().0
    }
    fn folder(what: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mantel-store-{what}-{}", std::process::id()))
    }
    fn all(s: &Settings) -> Value {
        let mut got = Value::Null;
        s.all(&manifest(), || (), |v| got = v).unwrap();
        got
    }

    #[test]
    fn settings_are_checked_kept_and_go_back() {
        let folder = folder("checked");
        let s = Settings::new(folder.clone());
        assert_eq!(all(&s), json!({ "size": 3, "form": "round" }));
        s.set(&manifest(), "size", json!(5), |v| assert_eq!(v["size"], 5)).unwrap();
        s.set(&manifest(), "form", json!("square"), |_| ()).unwrap();
        assert!(matches!(s.set(&manifest(), "size", json!(10), |_| panic!()), Err(SetError::Unfit(_))));
        assert!(matches!(s.set(&manifest(), "colour", json!(1), |_| panic!()), Err(SetError::Unknown)));
        assert_eq!(all(&Settings::new(folder.clone())), json!({ "size": 5, "form": "square" }));
        s.set(&manifest(), "form", Value::Null, |_| ()).unwrap();
        assert_eq!(fs::read_to_string(folder.join("demo.json")).unwrap(), "{\n  \"size\": 5\n}");
        // As if an older version had allowed it.
        fs::write(folder.join("demo.json"), r#"{"size":70,"gone":1}"#).unwrap();
        let s = Settings::new(folder.clone());
        assert_eq!(all(&s), json!({ "size": 3, "form": "round" }));
        s.set(&manifest(), "form", json!("square"), |_| ()).unwrap();
        assert!(fs::read_to_string(folder.join("demo.json")).unwrap().contains("\"gone\": 1"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn settings_that_cannot_be_read_are_put_aside() {
        let folder = folder("broken");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("demo.json"), "{\"size\":").unwrap();
        // What a writer leaves that died before the last step.
        fs::write(folder.join("demo.json.new"), "{\"si").unwrap();
        let s = Settings::new(folder.clone());
        let mut told = false;
        s.all(&manifest(), || told = true, |v| assert_eq!(v["size"], 3)).unwrap();
        assert!(told);
        assert_eq!(fs::read_to_string(folder.join("demo.broken.json")).unwrap(), "{\"size\":");
        s.set(&manifest(), "size", json!(4), |_| ()).unwrap();
        assert_eq!(all(&Settings::new(folder.clone()))["size"], 4);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn memory_starts_with_everything_on() {
        let path = folder("memory").join("core.json");
        let mut m = Memory::open(path.clone(), || ()).unwrap();
        assert_eq!(m.of("demo"), Remembered { off: false, data_version: 0 });
        m.change("demo", |r| r.off = true).unwrap();
        assert!(Memory::open(path.clone(), || ()).unwrap().of("demo").off);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn memory_tries_again_what_could_not_be_written() {
        let path = folder("again").join("core.json");
        let block = path.with_file_name("core.json.new");
        fs::create_dir_all(&block).unwrap();
        let mut m = Memory::open(path.clone(), || ()).unwrap();
        assert!(m.change("demo", |r| r.data_version = 3).is_err());
        assert_eq!(m.of("demo").data_version, 0);
        fs::remove_dir(&block).unwrap();
        m.change("demo", |r| r.data_version = 3).unwrap();
        assert_eq!(Memory::open(path.clone(), || ()).unwrap().of("demo").data_version, 3);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
