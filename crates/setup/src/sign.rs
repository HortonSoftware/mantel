//! Checksums, and the signature of a release. Windows does the work.
//!
//! A checksum that lies beside the file protects against damage, not against somebody who can change both. So what is published carries a
//! signature (ECDSA with P-256), made with a key that never leaves the computer of whoever publishes. Its public half is in `keys.txt`.
use crate::Result;
use windows::core::w;
use windows::Win32::Security::Cryptography::*;

pub type Key = [u8; 64];

fn bad(e: windows::core::Error) -> String {
    format!("Windows could not check it: {}", e.message())
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim().as_bytes();
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    (s.len() % 2 == 0).then(|| s.chunks(2).map(|c| Some(digit(c[0])? << 4 | digit(c[1])?)).collect())?
}
/// The keys that count for everybody.
pub fn ours() -> Vec<Key> {
    let lines = include_str!("../keys.txt").lines().filter(|l| !l.starts_with('#'));
    lines.filter_map(|l| unhex(l)?.try_into().ok()).collect()
}

pub fn sha256(b: &[u8]) -> Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: a handle that Windows has ready for everybody.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut out) }.ok().map_err(bad)?;
    Ok(out)
}

/// Whether one of the keys has signed exactly these bytes.
pub fn signed(keys: &[Key], b: &[u8], signature: &[u8]) -> Result<bool> {
    let hash = sha256(b)?;
    if signature.len() != 64 {
        return Ok(false);
    }
    for k in keys {
        let mut blob = BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes().to_vec();
        blob.extend(32u32.to_le_bytes());
        blob.extend(k);
        // SAFETY: what is opened is closed, and all buffers live through the calls.
        let good = unsafe {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, None, Default::default()).ok().map_err(bad)?;
            let mut key = BCRYPT_KEY_HANDLE::default();
            let read = BCryptImportKeyPair(alg, None, w!("ECCPUBLICBLOB"), &mut key, &blob, 0).is_ok();
            let good = read && BCryptVerifySignature(key, None, &hash, signature, Default::default()).is_ok();
            if read {
                let _ = BCryptDestroyKey(key);
            }
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            good
        };
        if good {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A key that exists only for this moment, made and used the way the scripts do it: the public half, and the signature.
    pub fn sign(b: &[u8]) -> (Key, Vec<u8>) {
        let script = r#"$ErrorActionPreference = 'Stop'
$k = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256)
$pub = $k.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
$e = New-Object Security.Cryptography.ECDsaCng $k
$e.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
$b = [byte[]] ($env:MANTEL_BYTES -split ' ' | Where-Object { $_ })
$s = $e.SignData($b)
"$(($pub[8..71] | ForEach-Object { $_.ToString('x2') }) -join '') $(($s | ForEach-Object { $_.ToString('x2') }) -join '')""#;
        let bytes = b.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" ");
        let out = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).env("MANTEL_BYTES", bytes).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let (k, s) = text.trim().split_once(' ').unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        (unhex(k).unwrap().try_into().unwrap(), unhex(s).unwrap())
    }

    #[test]
    fn only_what_was_signed_counts() {
        assert_eq!(hex(&sha256(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let (key, s) = sign(b"a release");
        let other = [7; 64];
        assert!(signed(&[key], b"a release", &s).unwrap());
        assert!(signed(&[other, key], b"a release", &s).unwrap(), "a second key while the first one goes");
        assert!(!signed(&[key], b"a relaese", &s).unwrap());
        assert!(!signed(&[other], b"a release", &s).unwrap());
        assert!(!signed(&[], b"a release", &s).unwrap());
        assert!(!signed(&[key], b"a release", &s[..63]).unwrap());
        assert!(!signed(&[key], b"a release", &[0; 64]).unwrap());
    }
}
