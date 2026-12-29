//! What is kept in the folder of the module: which screens are arranged and how, where the windows were before, and which programs the
//! person has made float or arranged. No titles.
use crate::engine::Saved;
use std::path::{Path, PathBuf};

pub struct Store {
    file: PathBuf,
    last: Vec<u8>,
}
impl Store {
    /// One that cannot be read is put aside, and all begins anew.
    pub fn open(folder: &Path) -> std::io::Result<(Store, Saved)> {
        std::fs::create_dir_all(folder)?;
        let file = folder.join("tiling.json");
        let last = std::fs::read(&file).unwrap_or_default();
        let saved = serde_json::from_slice(&last).unwrap_or_else(|_| {
            if !last.is_empty() {
                let _ = std::fs::rename(&file, folder.join("tiling.broken.json"));
            }
            Saved::default()
        });
        Ok((Store { file, last }, saved))
    }
    /// Only if something is different. Without a disk it goes on until the end of the program.
    pub fn save(&mut self, s: &Saved) {
        let Ok(text) = serde_json::to_vec_pretty(s) else { return };
        if text != self.last {
            let new = self.file.with_extension("new");
            if std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, &self.file)).is_ok() {
                self.last = text;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, View};
    use crate::layout::Layout;
    use crate::world::{Dry, World};

    #[test]
    fn what_is_set_is_there_again_and_a_broken_file_is_no_end() {
        let folder = std::env::temp_dir().join(format!("mantel-tiling-store-{}", std::process::id()));
        let (mut s, saved) = Store::open(&folder).unwrap();
        let mut e = Engine::new(saved);
        e.see(1, View { screens: Dry.screens(), ..View::default() });
        e.set_on("made-up-2", true);
        e.set_layout("made-up-2", Layout::Spiral);
        s.save(&e.saved());
        let e = Engine::new(Store::open(&folder).unwrap().1);
        assert_eq!((e.on("made-up-2"), e.layout("made-up-2"), e.on("made-up-1")), (true, Layout::Spiral, false));
        std::fs::write(folder.join("tiling.json"), "{").unwrap();
        assert_eq!(Store::open(&folder).unwrap().1, Saved::default());
        assert!(folder.join("tiling.broken.json").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
