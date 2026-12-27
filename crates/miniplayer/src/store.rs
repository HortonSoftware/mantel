//! What is kept: whether the extension has been here, and where it was on each screen.
use crate::place::Kept;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The extension has been here since it was switched on.
    pub known: bool,
    /// The program of the browser that it came from last, such as chrome.exe.
    pub browser: String,
    pub screens: BTreeMap<String, Kept>,
}

pub struct Store {
    file: PathBuf,
    pub now: State,
}
impl Store {
    /// A file that cannot be read counts as none: there is nothing in it that would be missed.
    pub fn open(folder: &Path) -> Store {
        let file = folder.join("miniplayer.json");
        let now = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Store { file, now }
    }
    /// If the disk is full, it still counts until the end of the program.
    pub fn change(&mut self, f: impl FnOnce(&mut State)) {
        f(&mut self.now);
        let new = self.file.with_extension("new");
        if let Ok(text) = serde_json::to_vec_pretty(&self.now) {
            let _ = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &self.file));
        }
    }
}
