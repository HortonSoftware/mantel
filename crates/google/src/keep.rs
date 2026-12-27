//! What lies on the disk. Every file is protected by Windows for this user on this computer (DPAPI), and written beside the
//! old one first. There are three: the project of the person, the sign-in, and the little that has to outlive a restart.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

/// Something that must not be printed, so that no log and no failed test ever shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
    pub fn show(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    // SAFETY: the buffer is ours and outlives the call.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(bytes)
}

/// Mixed in, so that a file is not opened by a program that tries DPAPI on whatever it finds. It is no secret.
const ENTROPY: &[u8] = b"mantel-google";

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

/// Copies what Windows gave us, and wipes and frees its own.
fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows filled in the block, it is ours now, and it is freed once.
    unsafe {
        let s = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let bytes = s.to_vec();
        s.fill(0);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
    }
}

pub fn protect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: everything lives through the call, and the inputs are only read.
    unsafe { CryptProtectData(&blob(bytes), PCWSTR::null(), Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(take(out))
}

pub fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as above.
    unsafe { CryptUnprotectData(&blob(bytes), None, Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(take(out))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Client,
    Account,
    State,
}

pub struct Folder(PathBuf);

impl Folder {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }
    pub fn path(&self, file: File) -> PathBuf {
        self.0.join(match file {
            File::Client => "client.dat",
            File::Account => "account.dat",
            File::State => "state.dat",
        })
    }
    /// One that cannot be read is as good as none: it is from another user or computer, or broken.
    pub fn read<T: DeserializeOwned>(&self, file: File) -> Option<T> {
        let bytes = unprotect(&std::fs::read(self.path(file)).ok()?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
    pub fn write(&self, file: File, what: &impl Serialize) -> io::Result<()> {
        let bytes = protect(&serde_json::to_vec(what)?)?;
        let path = self.path(file);
        let new = path.with_extension("new");
        write_through(&new, &bytes)?;
        std::fs::rename(new, path)
    }
    pub fn delete(&self, file: File) -> io::Result<()> {
        let path = self.path(file);
        let mut result = Ok(());
        for p in [path.with_extension("new"), path] {
            match std::fs::remove_file(p) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => result = Err(e),
                _ => {}
            }
        }
        result
    }
}

/// On the disk before it takes the place of the old one, or a power cut could leave an empty file with the right name.
fn write_through(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    io::Write::write_all(&mut f, bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_protected_and_go_away() {
        let dir = std::env::temp_dir().join(format!("mantel-google-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = Folder::new(&dir);
        let secret = Secret::new("made-up-refresh-token");
        f.write(File::Account, &secret).unwrap();
        let raw = std::fs::read(f.path(File::Account)).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"made-up"));
        assert_eq!(f.read::<Secret>(File::Account).unwrap(), secret);
        assert!(!format!("{secret:?}").contains("made"));

        let mut broken = raw;
        let middle = broken.len() / 2;
        broken[middle] ^= 1;
        std::fs::write(f.path(File::Account), broken).unwrap();
        assert!(f.read::<Secret>(File::Account).is_none());
        f.delete(File::Account).unwrap();
        f.delete(File::Account).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
