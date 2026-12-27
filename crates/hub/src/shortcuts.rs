//! Which module has which keys. Runs on the thread of the supervisor, which says what becomes of the modules.
//!
//! Between modules, keys belong to one from when it is to run until it is off or held, so that they do not change hands
//! while it starts, or starts again after a crash. From Windows they are only taken while it is on.

use crate::keyboard::Keyboard;
use crate::store;
use mantel_protocol::manifest::Keys;
use mantel_protocol::names::{self, ShortcutState, ShortcutStatus};
use mantel_protocol::{Manifest, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;

/// Module and id of a shortcut.
type Which = (String, String);

struct One {
    id: String,
    title: String,
    command: String,
    input: Value,
    default: Option<Keys>,
    now: Option<Keys>,
    /// `now` is the choice of the person.
    own: bool,
    /// The number Windows knows it by, while it has the keys.
    number: Option<u32>,
    /// Another program had them at the last try.
    refused: bool,
}

#[derive(Default)]
struct Module {
    name: String,
    all: Vec<One>,
    wanted: bool,
    /// Its process, while it is on.
    on: Option<u32>,
}

/// What a press leads to.
pub struct Press {
    pub module: String,
    pub title: String,
    pub command: String,
    pub input: Value,
}

#[derive(Debug)]
pub enum ChooseError {
    Unknown,
    /// Nobody may have these keys, and why.
    Unfit(String),
    Io(io::Error),
}

pub struct Shortcuts {
    keyboard: Box<dyn Keyboard>,
    path: PathBuf,
    /// Only where it differs from the manifests: by module and shortcut, the keys or an empty text for none.
    chosen: BTreeMap<String, Map<String, Value>>,
    modules: BTreeMap<String, Module>,
    owners: HashMap<Keys, Which>,
    /// Never used twice, so that a press that was on its way does not reach another shortcut.
    last: u32,
}

/// None if nothing usable was chosen, `Some(None)` for no keys.
fn choice(v: Option<&Value>) -> Option<Option<Keys>> {
    match v?.as_str()? {
        "" => Some(None),
        text => Keys::parse(text).ok().filter(|k| k.free().is_ok()).map(Some),
    }
}

impl Shortcuts {
    pub fn open(path: PathBuf, keyboard: Box<dyn Keyboard>, broken: impl FnOnce()) -> io::Result<Shortcuts> {
        let chosen = store::read(&path, broken)?.unwrap_or_default();
        Ok(Shortcuts { keyboard, path, chosen, modules: BTreeMap::new(), owners: HashMap::new(), last: 0 })
    }

    /// The manifest of a module that does not run, or none if it is gone or no good.
    pub fn know(&mut self, id: &str, manifest: Option<&Manifest>) {
        self.rest(id);
        self.owners.retain(|_, w| w.0 != id);
        let wanted = self.modules.remove(id).is_some_and(|m| m.wanted);
        if let Some(m) = manifest {
            // Nobody would be asked before a destructive one.
            let harmless = m.shortcuts.iter().filter(|s| m.command(&s.command).is_some_and(|c| !c.destructive));
            let all = harmless.map(|s| {
                let default = s.keys.as_deref().and_then(|k| Keys::parse(k).ok()).filter(|k| k.free().is_ok());
                let own = choice(self.chosen.get(id).and_then(|c| c.get(&s.id)));
                One {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    command: s.command.clone(),
                    input: s.input.clone(),
                    own: own.is_some(),
                    now: own.unwrap_or_else(|| default.clone()),
                    default,
                    number: None,
                    refused: false,
                }
            });
            let module = Module { name: m.name.clone(), all: all.collect(), wanted, on: None };
            self.modules.insert(id.into(), module);
        }
        self.settle();
    }

    /// These are to run. Said of all at once when Core starts, or the first one would get what the person chose for the second.
    pub fn want(&mut self, ids: &[String]) {
        for id in ids {
            if let Some(m) = self.modules.get_mut(id) {
                m.wanted = true;
            }
        }
        self.settle();
    }

    /// It is off or held, and others may have its keys.
    pub fn unwant(&mut self, id: &str) {
        self.rest(id);
        if let Some(m) = self.modules.get_mut(id) {
            m.wanted = false;
        }
        self.owners.retain(|_, w| w.0 != id);
        self.settle();
    }

    pub fn on(&mut self, id: &str, process: u32) {
        if let Some(m) = self.modules.get_mut(id) {
            (m.wanted, m.on) = (true, Some(process));
            m.all.iter_mut().for_each(|s| s.refused = false);
        }
        self.settle();
    }

    /// It ends, perhaps only to start again. Other programs can have the keys meanwhile.
    pub fn rest(&mut self, id: &str) {
        let Some(m) = self.modules.get_mut(id) else { return };
        m.on = None;
        for n in m.all.iter_mut().filter_map(|s| s.number.take()) {
            self.keyboard.give_back(n);
        }
    }

    /// Somebody may have let go of keys since the last try.
    pub fn retry(&mut self) {
        self.modules.values_mut().flat_map(|m| &mut m.all).for_each(|s| s.refused = false);
        self.settle();
    }

    /// `None` is the default, an empty text no keys. It is on the disk before anything changes.
    pub fn choose(&mut self, module: &str, id: &str, keys: Option<&str>) -> Result<(), ChooseError> {
        let one = self.modules.get(module).and_then(|m| m.all.iter().find(|s| s.id == id)).ok_or(ChooseError::Unknown)?;
        let (now, text) = match keys.map(str::trim) {
            None => (one.default.clone(), None),
            Some("") => (None, Some(String::new())),
            Some(k) => {
                let k = Keys::parse(k).and_then(|k| k.free().map(|()| k)).map_err(ChooseError::Unfit)?;
                let text = k.to_string();
                (Some(k), Some(text))
            }
        };
        // What was the default anyway follows the manifest from now on.
        let text = text.filter(|_| now != one.default);
        let mut chosen = self.chosen.clone();
        let mine = chosen.entry(module.into()).or_default();
        match &text {
            Some(t) => drop(mine.insert(id.into(), t.as_str().into())),
            None => drop(mine.shift_remove(id)),
        }
        chosen.retain(|_, c| !c.is_empty());
        if chosen != self.chosen {
            store::write(&self.path, &serde_json::to_vec_pretty(&chosen).map_err(|e| ChooseError::Io(e.into()))?).map_err(ChooseError::Io)?;
            self.chosen = chosen;
        }
        if let Some(s) = self.modules.get_mut(module).and_then(|m| m.all.iter_mut().find(|s| s.id == id)) {
            if s.now != now {
                self.owners.retain(|_, w| (w.0.as_str(), w.1.as_str()) != (module, id));
                if let Some(n) = s.number.take() {
                    self.keyboard.give_back(n);
                }
                s.now = now;
            }
            s.own = text.is_some();
        }
        self.retry();
        Ok(())
    }

    /// Gives out the keys that nobody of ours has, and takes from Windows what is missing.
    fn settle(&mut self) {
        let mut waiting: Vec<(bool, Which, Keys)> = Vec::new();
        for (id, m) in self.modules.iter().filter(|(_, m)| m.wanted) {
            waiting.extend(m.all.iter().filter_map(|s| Some((!s.own, (id.clone(), s.id.clone()), s.now.clone()?))));
        }
        // What the person has chosen goes before all defaults. The sort keeps the order otherwise.
        waiting.sort_by_key(|w| w.0);
        for (_, which, keys) in waiting {
            self.owners.entry(keys).or_insert(which);
        }
        for (id, m) in self.modules.iter_mut().filter(|(_, m)| m.on.is_some()) {
            for s in m.all.iter_mut().filter(|s| s.number.is_none() && !s.refused) {
                let Some(keys) = &s.now else { continue };
                if !self.owners.get(keys).is_some_and(|w| w.0 == *id && w.1 == s.id) {
                    continue;
                }
                self.last += 1;
                if self.keyboard.take(self.last, keys) {
                    s.number = Some(self.last);
                } else {
                    s.refused = true;
                }
            }
        }
    }

    /// Nothing if the keys were given back while the news of them was on its way.
    pub fn pressed(&self, number: u32) -> Option<Press> {
        let (id, m, s) = self.modules.iter().find_map(|(id, m)| Some((id, m, m.all.iter().find(|s| s.number == Some(number))?)))?;
        let process = m.on?;
        self.keyboard.let_forward(process);
        Some(Press { module: id.clone(), title: s.title.clone(), command: s.command.clone(), input: s.input.clone() })
    }

    /// The same without the keys. Only for one that has them, so that nothing else can be reached this way.
    pub fn press(&self, module: &str, id: &str) -> Option<Press> {
        self.pressed(self.modules.get(module)?.all.iter().find(|s| s.id == id)?.number?)
    }

    /// How things are, for everybody.
    pub fn all(&self) -> names::Shortcuts {
        let status = |id: &str, m: &Module, s: &One| {
            let owner = s.now.as_ref().and_then(|k| self.owners.get(k)).filter(|w| w.0 != *id || w.1 != s.id);
            let state = match (&s.now, m.on, s.number) {
                (None, ..) => ShortcutState::None,
                (_, None, _) => ShortcutState::Off,
                (.., Some(_)) => ShortcutState::On,
                (.., None) => ShortcutState::Taken,
            };
            let by = owner.filter(|_| state == ShortcutState::Taken).and_then(|w| self.modules.get(&w.0)).map(|m| m.name.clone());
            ShortcutStatus { title: s.title.clone(), keys: s.now.as_ref().map(Keys::to_string), state, own: s.own, by }
        };
        let some = self.modules.iter().filter(|(_, m)| !m.all.is_empty());
        some.map(|(id, m)| (id.clone(), m.all.iter().map(|s| (s.id.clone(), status(id, m, s))).collect())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::Pressed;
    use mantel_protocol::json;
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    /// Who has which keys, and who was let forward. Number 0 is another program.
    type Known = (HashMap<String, u32>, Vec<u32>);

    /// What Windows would know.
    #[derive(Clone, Default)]
    struct Made(Arc<Mutex<Known>>);
    impl Made {
        fn other_has(&self, keys: &str) {
            self.0.lock().unwrap().0.insert(keys.into(), 0);
        }
        fn other_lets_go(&self, keys: &str) {
            assert_eq!(self.0.lock().unwrap().0.remove(keys), Some(0), "nobody took it away");
        }
        fn number(&self, keys: &str) -> Option<u32> {
            self.0.lock().unwrap().0.get(keys).copied()
        }
        fn ours(&self) -> HashSet<String> {
            self.0.lock().unwrap().0.iter().filter(|k| *k.1 != 0).map(|k| k.0.clone()).collect()
        }
    }
    impl Keyboard for Made {
        fn listen(&mut self, _: Pressed) -> io::Result<()> {
            Ok(())
        }
        fn take(&mut self, number: u32, keys: &Keys) -> bool {
            let mut all = self.0.lock().unwrap();
            let free = !all.0.contains_key(&keys.to_string());
            if free {
                all.0.insert(keys.to_string(), number);
            }
            free
        }
        fn give_back(&mut self, number: u32) {
            self.0.lock().unwrap().0.retain(|_, n| *n != number);
        }
        fn let_forward(&self, process: u32) {
            self.0.lock().unwrap().1.push(process);
        }
    }

    fn manifest(id: &str, keys: Value) -> Manifest {
        let text = json!({
            "id": id, "name": id.to_uppercase(), "version": "1.0.0", "protocol": { "major": 1, "minor": 1 }, "program": "x.exe", "data_version": 1,
            "commands": [{ "name": "shoot", "about": "Shoots." }, { "name": "wipe", "about": "Wipes.", "destructive": true }],
            "shortcuts": [{ "id": "shoot", "title": "Take a picture", "command": "shoot", "keys": keys }, { "id": "wipe", "title": "Wipe", "command": "wipe", "keys": "Ctrl+Shift+W" }]
        });
        Manifest::read(&text.to_string()).unwrap().0
    }

    struct Desk {
        folder: PathBuf,
        made: Made,
        s: Shortcuts,
    }
    impl Desk {
        fn new(what: &str) -> Desk {
            let folder = std::env::temp_dir().join(format!("mantel-keys-{what}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            let made = Made::default();
            let s = Shortcuts::open(folder.join("shortcuts.json"), Box::new(made.clone()), || ()).unwrap();
            Desk { folder, made, s }
        }
        /// Core starts anew: another one on the same folder.
        fn again(&mut self) {
            self.made = Made::default();
            self.s = Shortcuts::open(self.folder.join("shortcuts.json"), Box::new(self.made.clone()), || ()).unwrap();
        }
        fn begin(&mut self, modules: &[(&str, &str)]) {
            let ids: Vec<String> = modules.iter().map(|m| m.0.to_string()).collect();
            modules.iter().for_each(|m| self.s.know(m.0, Some(&manifest(m.0, json!(m.1)))));
            self.s.want(&ids);
        }
        fn at(&self, module: &str) -> (Option<String>, ShortcutState, Option<String>) {
            let s = self.s.all()[module]["shoot"].clone();
            (s.keys, s.state, s.by)
        }
    }
    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
    fn is(keys: &str, state: ShortcutState) -> (Option<String>, ShortcutState, Option<String>) {
        (Some(keys.into()), state, None)
    }

    #[test]
    fn shortcut_is_there_only_while_its_module_is_on() {
        let mut d = Desk::new("on");
        d.begin(&[("camera", "Ctrl+Shift+S")]);
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::Off));
        assert!(d.made.ours().is_empty(), "it only starts");
        d.s.on("camera", 77);
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::On));
        assert_eq!(d.made.ours(), HashSet::from(["Ctrl+Shift+S".to_string()]), "nothing for the destructive one");
        assert!(!d.s.all()["camera"].contains_key("wipe"));

        let n = d.made.number("Ctrl+Shift+S").unwrap();
        let p = d.s.pressed(n).unwrap();
        assert_eq!((p.module.as_str(), p.command.as_str()), ("camera", "shoot"));
        assert_eq!(d.made.0.lock().unwrap().1, [77], "it may come to the front");

        assert_eq!(d.s.press("camera", "shoot").unwrap().command, "shoot");
        assert!(d.s.press("camera", "wipe").is_none() && d.s.press("clock", "shoot").is_none());

        d.s.rest("camera");
        assert!(d.made.ours().is_empty() && d.s.pressed(n).is_none() && d.s.press("camera", "shoot").is_none());
        d.s.unwant("camera");
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::Off));
        d.s.on("camera", 78);
        assert_ne!(d.made.number("Ctrl+Shift+S"), Some(n), "an old press does not count");
    }

    #[test]
    fn shortcut_that_another_program_has_is_taken_until_it_is_asked_for_again() {
        let mut d = Desk::new("taken");
        d.made.other_has("Ctrl+Shift+S");
        d.begin(&[("camera", "Ctrl+Shift+S")]);
        d.s.on("camera", 1);
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::Taken));
        d.made.other_lets_go("Ctrl+Shift+S");
        // Something else happens, and nobody has asked.
        d.begin(&[("clock", "Ctrl+Alt+C")]);
        assert_eq!(d.at("camera").1, ShortcutState::Taken);
        d.s.retry();
        assert_eq!(d.at("camera").1, ShortcutState::On);
        // Its module starts again.
        d.s.rest("camera");
        d.made.other_has("Ctrl+Shift+S");
        d.s.on("camera", 2);
        assert_eq!(d.at("camera").1, ShortcutState::Taken);
        d.made.other_lets_go("Ctrl+Shift+S");
        d.s.rest("camera");
        d.s.on("camera", 3);
        assert_eq!(d.at("camera").1, ShortcutState::On);
    }

    #[test]
    fn shortcut_is_changed_kept_and_goes_back() {
        let mut d = Desk::new("changed");
        d.begin(&[("camera", "Ctrl+Shift+S")]);
        d.s.on("camera", 1);
        d.s.choose("camera", "shoot", Some("alt + CTRL+p")).unwrap();
        assert_eq!(d.at("camera"), is("Ctrl+Alt+P", ShortcutState::On));
        assert_eq!(d.made.ours(), HashSet::from(["Ctrl+Alt+P".to_string()]), "the old keys are free");
        for bad in ["S", "Win+S", "Ctrl+Alt+Delete", "Hyper+S"] {
            assert!(matches!(d.s.choose("camera", "shoot", Some(bad)), Err(ChooseError::Unfit(_))), "{bad}");
        }
        assert!(matches!(d.s.choose("camera", "wipe", Some("Ctrl+W")), Err(ChooseError::Unknown)));
        assert_eq!(d.at("camera"), is("Ctrl+Alt+P", ShortcutState::On));

        d.again();
        d.begin(&[("camera", "Ctrl+Shift+S")]);
        d.s.on("camera", 1);
        assert_eq!(d.at("camera"), is("Ctrl+Alt+P", ShortcutState::On));
        d.s.choose("camera", "shoot", Some("")).unwrap();
        assert_eq!(d.at("camera"), (None, ShortcutState::None, None));
        assert!(d.made.ours().is_empty() && d.s.all()["camera"]["shoot"].own);
        d.s.choose("camera", "shoot", None).unwrap();
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::On));
        assert_eq!(std::fs::read_to_string(d.folder.join("shortcuts.json")).unwrap(), "{}");
    }

    #[test]
    fn shortcut_with_another_default_leaves_the_choice_of_the_person() {
        let mut d = Desk::new("default");
        for (chosen, then) in [(None, "Win+Shift+S"), (Some("Ctrl+Alt+P"), "Ctrl+Alt+P")] {
            d.begin(&[("camera", "Ctrl+Shift+S")]);
            d.s.choose("camera", "shoot", chosen).unwrap();
            d.again();
            d.begin(&[("camera", "Win+Shift+S")]);
            d.s.on("camera", 1);
            assert_eq!(d.at("camera"), is(then, ShortcutState::On));
            assert_eq!(d.made.ours(), HashSet::from([then.to_string()]), "Ctrl+Shift+S goes to others");
            d.again();
        }
    }

    #[test]
    fn shortcut_that_cannot_be_written_stays_as_it_was() {
        let mut d = Desk::new("disk");
        std::fs::create_dir_all(d.folder.join("shortcuts.json.new")).unwrap();
        d.begin(&[("camera", "Ctrl+Shift+S")]);
        d.s.on("camera", 1);
        assert!(matches!(d.s.choose("camera", "shoot", Some("Ctrl+Alt+P")), Err(ChooseError::Io(_))));
        assert_eq!(d.at("camera"), is("Ctrl+Shift+S", ShortcutState::On));
    }

    #[test]
    fn shortcut_that_two_modules_want() {
        let mut d = Desk::new("two");
        let both = [("alpha", "Ctrl+Shift+S"), ("beta", "Ctrl+Shift+S")];
        d.begin(&both);
        // Whoever is ready first changes nothing.
        d.s.on("beta", 2);
        assert_eq!(d.at("beta"), (Some("Ctrl+Shift+S".into()), ShortcutState::Taken, Some("ALPHA".into())));
        assert!(d.made.ours().is_empty());
        d.s.on("alpha", 1);
        assert_eq!(d.at("alpha").1, ShortcutState::On);
        // A crash is not a goodbye.
        d.s.rest("alpha");
        assert_eq!(d.at("beta").1, ShortcutState::Taken);
        d.s.unwant("alpha");
        assert_eq!(d.at("beta"), is("Ctrl+Shift+S", ShortcutState::On));
        // Whoever has it keeps it.
        d.s.on("alpha", 3);
        assert_eq!(d.at("alpha").1, ShortcutState::Taken);

        // When Core starts, what the person chose goes first.
        d.s.choose("beta", "shoot", Some("Ctrl+Alt+P")).unwrap();
        d.s.choose("alpha", "shoot", Some("Ctrl+Alt+A")).unwrap();
        d.s.choose("beta", "shoot", Some("Ctrl+Alt+O")).unwrap();
        d.again();
        d.begin(&[("alpha", "Ctrl+Shift+S"), ("aaa", "Ctrl+Alt+O"), ("beta", "Ctrl+Shift+S")]);
        for (n, id) in ["aaa", "alpha", "beta"].into_iter().enumerate() {
            d.s.on(id, n as u32);
        }
        assert_eq!([d.at("aaa").1, d.at("alpha").1, d.at("beta").1], [ShortcutState::Taken, ShortcutState::On, ShortcutState::On]);
    }
}
