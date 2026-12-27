//! What lies on the disk: who we are and which phone is ours, protected by Windows for this user on this computer (DPAPI).
//! No notification is ever kept.

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| io::Error::other("Windows gives no random numbers"))?;
    Ok(bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// Our certificate and its key. Never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}
impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Identity(…)")
    }
}

/// The phone that we are paired with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    /// SHA-256 of its certificate, as hex.
    pub print: String,
    pub name: String,
    /// Where it was found or said that it could be. The one that worked last comes first.
    pub addresses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub identity: Identity,
    #[serde(default)]
    pub phone: Option<Paired>,
}

/// Mixed in, so that the file is not opened by a program that tries DPAPI on whatever it finds. It is no secret.
const ENTROPY: &[u8] = b"mantel-phone";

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
fn protect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: everything lives through the call, and the inputs are only read.
    unsafe { CryptProtectData(&blob(bytes), PCWSTR::null(), Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(take(out))
}
fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as above.
    unsafe { CryptUnprotectData(&blob(bytes), None, Some(&blob(ENTROPY)), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(take(out))
}

/// Reads who we are, or makes it up at the first start.
pub fn open(folder: &Path) -> io::Result<Kept> {
    let path = file(folder);
    // One that cannot be read is from another user or computer, or broken. Then the phone has to be paired again.
    if let Some(kept) = std::fs::read(&path).ok().and_then(|b| unprotect(&b).ok()).and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(kept);
    }
    let kept = Kept { identity: crate::tls::identity()?, phone: None };
    write(folder, &kept)?;
    Ok(kept)
}

/// On the disk before it takes the place of the old one, or a power cut could leave an empty file with the right name.
pub fn write(folder: &Path, kept: &Kept) -> io::Result<()> {
    let path = file(folder);
    let new = path.with_extension("new");
    let mut f = std::fs::File::create(&new)?;
    f.write_all(&protect(&serde_json::to_vec(kept)?)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(new, path)
}
fn file(folder: &Path) -> PathBuf {
    folder.join("phone.dat")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_we_are_is_protected_and_stays() {
        let dir = std::env::temp_dir().join(format!("mantel-phone-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut kept = open(&dir).unwrap();
        kept.phone = Some(Paired { print: "ab".repeat(32), name: "Made-up phone".into(), addresses: vec!["192.0.2.7:28417".into()] });
        write(&dir, &kept).unwrap();
        assert_eq!(open(&dir).unwrap(), kept);
        let raw = std::fs::read(file(&dir)).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"Made-up"));
        assert!(!format!("{kept:?}").contains(&format!("{}, {}", kept.identity.key[0], kept.identity.key[1])));

        std::fs::write(file(&dir), b"broken").unwrap();
        let new = open(&dir).unwrap();
        assert!(new.phone.is_none() && new.identity != kept.identity);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hex_goes_both_ways() {
        assert_eq!(unhex::<3>(&hex(&[0, 0xab, 0xff])), Some([0, 0xab, 0xff]));
        assert!(unhex::<2>("zz00").is_none() && unhex::<2>("00").is_none());
    }
}
