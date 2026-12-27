//! Where everything lies.

use mantel_protocol::manifest::FILE;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Another folder than `%LOCALAPPDATA%\Mantel`, for tests and scratch copies.
pub const HOME_VARIABLE: &str = "MANTEL_HOME";

const ERROR_SHARING_VIOLATION: i32 = 32;

#[derive(Clone, Debug)]
pub struct Home {
    folder: PathBuf,
    /// The modules that came with this Core and lie beside it. They are exchanged together with it, so they always fit.
    package: Option<PathBuf>,
}

impl Home {
    pub fn current() -> io::Result<Home> {
        let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(folder) = set(HOME_VARIABLE) {
            // A scratch copy has its own modules in there, and those only.
            return Ok(Home::at(std::path::absolute(folder)?));
        }
        let folder = set("LOCALAPPDATA").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "neither MANTEL_HOME nor LOCALAPPDATA is set"))?;
        let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("modules")));
        Ok(Home { package: beside, ..Home::at(folder.join("Mantel")) })
    }

    pub fn at(folder: impl Into<PathBuf>) -> Home {
        Home { folder: folder.into(), package: None }
    }

    pub fn path(&self) -> &Path {
        &self.folder
    }
    /// Where modules are looked for, the first place first. One folder per module, named like its id. The file system thereby sees to it
    /// that no id is there twice in one place.
    pub fn modules(&self) -> impl Iterator<Item = PathBuf> + use<'_> {
        self.package.iter().cloned().chain([self.folder.join("modules")])
    }
    /// The folder of a module. What came with Core counts more than what was put into the data folder.
    pub fn module(&self, id: &str) -> PathBuf {
        let beside = self.package.as_ref().map(|p| p.join(id)).filter(|p| p.join(FILE).is_file());
        beside.unwrap_or_else(|| self.folder.join("modules").join(id))
    }
    /// Where a module in this folder starts. Not in the folder itself if that came with Core: an update has to be able to move it.
    pub fn workplace(&self, folder: &Path) -> PathBuf {
        if self.package.as_ref().is_some_and(|p| folder.starts_with(p)) {
            crate::process::neutral()
        } else {
            folder.into()
        }
    }
    pub fn data(&self, module: &str) -> PathBuf {
        self.folder.join("data").join(module)
    }
    pub fn settings(&self) -> PathBuf {
        self.folder.join("settings")
    }
    /// Which modules are off, and the version of their data.
    pub fn memory(&self) -> PathBuf {
        self.folder.join("core.json")
    }
    /// The keys that the person has chosen.
    pub fn shortcuts(&self) -> PathBuf {
        self.folder.join("shortcuts.json")
    }
    pub fn log(&self) -> PathBuf {
        self.folder.join("log")
    }

    /// Two Cores on one folder would write over each other, whatever their pipes are called. Windows lets go of
    /// the file however the process ends.
    pub(crate) fn claim(&self) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(self.folder.join("core.lock")).map_err(|e| {
            if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
                io::Error::new(io::ErrorKind::AddrInUse, "another Core uses this folder")
            } else {
                e
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_module_starts_in_the_package() {
        let package = PathBuf::from(r"C:\Programs\Mantel\modules");
        let home = Home { package: Some(package.clone()), ..Home::at(r"C:\Data\Mantel") };
        assert_eq!(home.workplace(&package.join("demo")), crate::process::neutral());
        let own = home.path().join("modules").join("demo");
        assert_eq!(home.workplace(&own), own);
    }
}
