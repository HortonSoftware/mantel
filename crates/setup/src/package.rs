//! A package: the folder that `scripts/package.ps1` makes. `package.json` in it names its version and every file with its checksum, and
//! nothing else is ever copied.
use crate::files::{write, wrong};
use crate::places::{Places, PROGRAM};
use crate::{sign, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const LIST: &str = "package.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Package {
    pub version: String,
    pub files: Vec<Entry>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    /// With `/` between the folders.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// `0.6.0`, and nothing more or less.
pub fn version(s: &str) -> Option<[u32; 3]> {
    let mut n = s.split('.').map(|p| p.parse::<u32>().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit())));
    let v = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(v)
}

/// Stays within the folder, and means the same to everybody.
fn good(path: &str) -> bool {
    let part = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.ends_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    path.split('/').all(part) && !path.eq_ignore_ascii_case(LIST)
}

impl Package {
    pub fn read(folder: &Path) -> Result<Package> {
        let path = folder.join(LIST);
        let b = fs::read(&path).map_err(|_| format!("There is no package in {}.", folder.display()))?;
        let p: Package = serde_json::from_slice(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b)).map_err(|_| "The package is damaged: its list cannot be read.".to_string())?;
        let mut names: Vec<String> = p.files.iter().map(|f| f.path.to_lowercase()).collect();
        names.sort();
        let twice = names.windows(2).any(|w| w[0] == w[1]);
        let whole = ["mantel.exe", "mantel-core.exe", PROGRAM].iter().all(|n| names.iter().any(|f| f == n));
        if twice || !whole || version(&p.version).is_none() || !p.files.iter().all(|f| good(&f.path)) {
            return Err("The package is damaged: its list makes no sense.".into());
        }
        Ok(p)
    }

    /// Each file is written, and then read again from where it lies now.
    pub fn copy(&self, p: &Places, from: &Path, to: &Path) -> Result<()> {
        for f in &self.files {
            p.step()?;
            let (a, b) = (from.join(&f.path), to.join(&f.path));
            let bytes = fs::read(&a).map_err(|e| wrong("The package is damaged. This could not be read", &a, e))?;
            // Not copied by Windows, which would take along the mark of a file from the internet.
            write(&b, &bytes)?;
            let there = fs::read(&b).map_err(|e| wrong("This could not be read", &b, e))?;
            if there.len() as u64 != f.size || !sign::hex(&sign::sha256(&there)?).eq_ignore_ascii_case(&f.sha256) {
                return Err(format!("The package is damaged: {} is not what it should be.", f.path));
            }
        }
        p.step()?;
        write(&to.join(LIST), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }
}

/// Modules of a package that would not read what a newer one has written, by the notes of Core.
pub fn behind(p: &Places, folder: &Path) -> Vec<String> {
    let json = |path: &Path| fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let Some(notes) = json(&p.data().join("core.json")) else { return vec![] };
    let mut out = vec![];
    for (id, m) in notes.as_object().into_iter().flatten() {
        let (wrote, reads) = (m["data_version"].as_u64(), json(&folder.join("modules").join(id).join("module.json")));
        if let (Some(w), Some(r)) = (wrote, reads) {
            if r["data_version"].as_u64().is_some_and(|r| r < w) {
                out.push(r["name"].as_str().unwrap_or(id).to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_a_package_stay_in_its_folder() {
        assert!(["mantel.exe", "modules/capture/module.json", "tools/import-toru.ps1"].iter().all(|p| good(p)));
        for bad in ["", "/a", "a//b", "../a", "a/../b", r"a\b", "C:/a", "a.", "a:b", "package.json", ".a", "con /a"] {
            assert!(!good(bad), "{bad}");
        }
    }
    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(version("0.10.0") > version("0.9.9"));
        for bad in ["", "1.2", "1.2.3.4", "v1.2.3", "1.2.3-beta", "1.+2.3"] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }
}
