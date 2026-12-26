//! A scratch folder with the sample modules in it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(what: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!("mantel-test-{what}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    /// Puts a sample into the folder `modules`, as an installer would.
    pub fn install(&self, id: &str) -> PathBuf {
        let program = match id {
            "counter" => env!("CARGO_BIN_EXE_mantel-sample-counter"),
            _ => env!("CARGO_BIN_EXE_mantel-sample-stumbler"),
        };
        let to = self.0.join("modules").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(program, to.join(Path::new(program).file_name().unwrap())).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(id).join("module.json"), to.join("module.json")).unwrap();
        to
    }

    /// The module that does wrong, told how.
    pub fn stumbler(&self, fault: &str) -> PathBuf {
        let to = self.install("stumbler");
        std::fs::write(to.join("fault.txt"), fault).unwrap();
        to
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A program that has just ended can still be in use for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
