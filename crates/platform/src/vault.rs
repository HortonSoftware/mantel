//! What was copied is sealed on the disk, with the key Windows keeps for this user.
use crate::util::{data_dir, lock};
use smooth_core::store::write_atomic;
use std::collections::HashSet;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

/// In front of everything sealed. Whatever comes without it is read as it is.
const MARK: &[u8] = b"Mantel sealed 1\n";
/// Smooth seals in the same way, and what it has kept may be taken over.
const SMOOTHS: &[u8] = b"Smooth sealed 1\n";

/// Not in a folder somebody chose: that may be on a stick, and another computer does not have the key.
fn chosen() -> bool {
    std::env::var_os("MANTEL_HOME").is_some()
}
/// An error if Windows cannot do it. Then nothing may be written: what was copied stays in the memory only.
pub fn seal(plain: Vec<u8>) -> Result<Vec<u8>> {
    if chosen() {
        return Ok(plain);
    }
    sealed(&plain)
}
fn sealed(plain: &[u8]) -> Result<Vec<u8>> {
    crypt(plain, true).map(|s| [MARK, &s].concat()).ok_or_else(|| Error::other("Windows does not seal it"))
}
fn inside(b: &[u8]) -> Option<&[u8]> {
    b.strip_prefix(MARK).or_else(|| b.strip_prefix(SMOOTHS))
}
/// An error if it was sealed by another user, or on another computer.
pub fn unseal(b: Vec<u8>) -> Result<Vec<u8>> {
    match inside(&b) {
        Some(s) => crypt(s, false).ok_or(Error::from(ErrorKind::InvalidData)),
        None => Ok(b),
    }
}
fn crypt(b: &[u8], seal: bool) -> Option<Vec<u8>> {
    unsafe {
        let from = CRYPT_INTEGER_BLOB { cbData: b.len().try_into().ok()?, pbData: b.as_ptr() as _ };
        let mut to = CRYPT_INTEGER_BLOB::default();
        if seal { CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
            .ok()?;
        // Nothing at all comes without a place.
        let out = if to.pbData.is_null() { vec![] } else { std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec() };
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    unseal(std::fs::read(path)?)
}
/// Is this one of the pictures that were copied?
pub fn ours(path: &str) -> bool {
    Path::new(path).starts_with(data_dir().join("stash"))
}

/// The pictures other programs were given since the start, in small letters.
static LENT: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}
/// Before another program gets to see a file. One of ours becomes an ordinary picture then, and stays one:
/// nobody knows how long the other program comes back to it.
pub fn lend(path: &str) {
    if ours(path) {
        let path = Path::new(path);
        let mut lent = lock(&LENT);
        lent.get_or_insert_default().insert(key(path));
        open_up(path);
    }
}
fn open_up(path: &Path) {
    if let Some(plain) = std::fs::read(path).ok().filter(|b| inside(b).is_some()).and_then(|b| unseal(b).ok()) {
        let _ = write_atomic(path, &plain);
    }
}

/// Seals the pictures of a version that did not do so yet. Once, after the list was loaded, and not on the thread of the interface.
/// Only when all went well it is noted, so that no picture that was lent later is ever sealed again.
pub fn seal_older() {
    if !chosen() {
        older(&data_dir().join("stash"), &data_dir().join("stash.txt"), sealed);
    }
}
fn older(dir: &Path, note: &Path, seal: impl Fn(&[u8]) -> Result<Vec<u8>>) {
    if note.exists() {
        return;
    }
    let one = |path: PathBuf| -> Result<()> {
        // Nobody can be given it in the meantime.
        let lent = lock(&LENT);
        if lent.as_ref().is_some_and(|l| l.contains(&key(&path))) {
            return Ok(());
        }
        let b = match std::fs::read(&path) {
            Ok(b) if inside(&b).is_none() => b,
            // Gone since we looked, or done already.
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        write_atomic(&path, &seal(&b)?)
    };
    let done = pictures(dir, true).and_then(|all| {
        // One that is in use does not keep the others from it.
        let bad = all.into_iter().filter_map(|p| one(p).err()).last();
        bad.map_or(Ok(()), Err)
    });
    if done.is_ok() {
        let _ = write_atomic(note, b"sealed");
    }
}
/// The pictures in the folder, and in those right in it. Links lead somewhere else and are left alone.
fn pictures(dir: &Path, deeper: bool) -> Result<Vec<PathBuf>> {
    let mut out = vec![];
    let all = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(out),
        all => all?,
    };
    for e in all {
        let e = e?;
        let (path, kind) = (e.path(), e.file_type()?);
        if kind.is_dir() && deeper {
            out.extend(pictures(&path, false)?);
        } else if kind.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")) {
            out.push(path);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mantel-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn only_what_is_sealed_is_opened() {
        let safe = sealed(b"a secret").unwrap();
        assert!(safe.starts_with(MARK) && !safe.windows(6).any(|w| w == b"secret"));
        assert_eq!(unseal(safe.clone()).unwrap(), b"a secret");
        assert_eq!(unseal(b"[]".to_vec()).unwrap(), b"[]");
        assert!(unseal(safe[..safe.len() - 4].to_vec()).is_err());
        assert_eq!(unseal([SMOOTHS, &safe[MARK.len()..]].concat()).unwrap(), b"a secret", "what Smooth has kept");
        let dir = folder("one");
        let file = dir.join("a.png");
        std::fs::write(&file, &safe).unwrap();
        assert_eq!(read(&file).unwrap(), b"a secret");
        open_up(&file);
        assert_eq!(std::fs::read(&file).unwrap(), b"a secret");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn older_pictures_are_sealed_once_unless_they_were_lent() {
        let dir = folder("older");
        let (stash, note) = (dir.join("stash"), dir.join("stash.txt"));
        std::fs::create_dir_all(stash.join("a1")).unwrap();
        let [top, below, lent, text] = ["top.png", "a1/Picture.PNG", "lent.png", "a1/notes.txt"].map(|n| stash.join(n));
        for f in [&top, &below, &lent, &text] {
            std::fs::write(f, "a secret").unwrap();
        }
        lock(&LENT).get_or_insert_default().insert(key(&lent));
        let is_sealed = |f: &Path| inside(&std::fs::read(f).unwrap()).is_some();
        // Windows cannot do it: everything stays as it is, for another time.
        older(&stash, &note, |_| Err(Error::other("no")));
        assert!(!note.exists() && !is_sealed(&top) && !is_sealed(&below));
        older(&stash, &note, sealed);
        assert!(note.exists() && is_sealed(&top) && is_sealed(&below));
        assert!(!is_sealed(&lent) && !is_sealed(&text));
        assert_eq!(read(&below).unwrap(), b"a secret");
        // Lent later, it stays open.
        open_up(&top);
        older(&stash, &note, sealed);
        assert!(!is_sealed(&top));
        let _ = std::fs::remove_dir_all(dir);
    }
}
