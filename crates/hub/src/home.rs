//! Where everything lies.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Another folder than `%LOCALAPPDATA%\Mantel`, for tests and scratch copies.
pub const HOME_VARIABLE: &str = "MANTEL_HOME";

const ERROR_SHARING_VIOLATION: i32 = 32;

#[derive(Clone, Debug)]
pub struct Home(PathBuf);

impl Home {
    pub fn current() -> io::Result<Home> {
        let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let folder = set(HOME_VARIABLE).or_else(|| set("LOCALAPPDATA").map(|p| p.join("Mantel")));
        folder.map(Home).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "neither MANTEL_HOME nor LOCALAPPDATA is set"))
    }

    pub fn at(folder: impl Into<PathBuf>) -> Home {
        Home(folder.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
    /// One folder per module, named like its id. The file system thereby sees to it that no id is there twice.
    pub fn modules(&self) -> PathBuf {
        self.0.join("modules")
    }
    pub fn data(&self, module: &str) -> PathBuf {
        self.0.join("data").join(module)
    }
    pub fn settings(&self) -> PathBuf {
        self.0.join("settings")
    }
    /// Which modules are off, and the version of their data.
    pub fn memory(&self) -> PathBuf {
        self.0.join("core.json")
    }
    /// The keys that the person has chosen.
    pub fn shortcuts(&self) -> PathBuf {
        self.0.join("shortcuts.json")
    }
    pub fn log(&self) -> PathBuf {
        self.0.join("log")
    }

    /// Two Cores on one folder would write over each other, whatever their pipes are called. Windows lets go of
    /// the file however the process ends.
    pub(crate) fn claim(&self) -> io::Result<File> {
        fs::create_dir_all(&self.0)?;
        OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(self.0.join("core.lock")).map_err(|e| {
            if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
                io::Error::new(io::ErrorKind::AddrInUse, "another Core uses this folder")
            } else {
                e
            }
        })
    }
}
