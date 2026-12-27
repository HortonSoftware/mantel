//! The keys: from a short code to one that nobody could guess (SPAKE2), from that to one for each purpose (HKDF), and messages that
//! are both closed and signed (secretbox). `docs/SEND.md` says which documents this follows.

use crypto_secretbox::aead::{Aead, KeyInit};
use crypto_secretbox::{Nonce, XSalsa20Poly1305};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};

/// The name under which all wormhole programs send files. With another one they would never meet.
pub const APP: &str = "lothar.com/wormhole/text-or-file-xfer";
pub const NONCE: usize = 24;
/// What the signature adds.
pub const TAG: usize = 16;

/// No `Debug`, so that none ends up in a log or a failed test.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(pub [u8; 32]);

impl Key {
    /// One key for one purpose, from which this one cannot be found again.
    pub fn derive(&self, purpose: &[u8]) -> Key {
        let mut out = [0; 32];
        // Fails only for more than 8160 bytes.
        let _ = Hkdf::<Sha256>::new(None, &self.0).expand(purpose, &mut out);
        Key(out)
    }
    /// For a message in the mailbox. Each side and each message has its own.
    pub fn phase(&self, side: &str, phase: &str) -> Key {
        let mut purpose = b"wormhole:phase:".to_vec();
        purpose.extend(Sha256::digest(side));
        purpose.extend(Sha256::digest(phase));
        self.derive(&purpose)
    }
    /// For everything that does not go through the mailbox.
    pub fn transit(&self) -> Key {
        self.derive(format!("{APP}/transit-key").as_bytes())
    }
    pub fn seal(&self, nonce: &[u8; NONCE], plain: &[u8]) -> Vec<u8> {
        // Fails only for a message that does not fit in memory.
        XSalsa20Poly1305::new((&self.0).into()).encrypt(Nonce::from_slice(nonce), plain).unwrap_or_default()
    }
    /// None: another key, or somebody has changed it.
    pub fn open(&self, nonce: &[u8; NONCE], closed: &[u8]) -> Option<Vec<u8>> {
        XSalsa20Poly1305::new((&self.0).into()).decrypt(Nonce::from_slice(nonce), closed).ok()
    }
    /// With the nonce in front, as in the mailbox.
    pub fn close(&self, plain: &[u8]) -> Vec<u8> {
        let nonce = random();
        [&nonce[..], &self.seal(&nonce, plain)].concat()
    }
    pub fn read(&self, all: &[u8]) -> Option<Vec<u8>> {
        let (nonce, closed) = all.split_first_chunk::<NONCE>()?;
        self.open(nonce, closed)
    }
}

/// Our half of the exchange. Each half can be used once, so a wrong code is one guess and no more.
pub struct Pake(Spake2<Ed25519Group>);

impl Pake {
    /// Also gives what the other side has to get.
    pub fn new(code: &str) -> (Pake, Vec<u8>) {
        let (state, message) = Spake2::<Ed25519Group>::start_symmetric(&Password::new(code), &Identity::new(APP.as_bytes()));
        (Pake(state), message)
    }
    /// None: what came is no half of an exchange. A wrong code shows only with the first closed message.
    pub fn finish(self, theirs: &[u8]) -> Option<Key> {
        Some(Key(self.0.finish(theirs).ok()?.try_into().ok()?))
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    // SAFETY: the buffer is ours and outlives the call.
    let ok = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok();
    // Windows says that this does not happen. If it did, nothing here would be secret.
    assert!(ok, "Windows gave no random numbers");
    bytes
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16);
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes().chunks(2).map(|p| Some((digit(p[0])? * 16 + digit(p[1])?) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::{CryptoRng, Error, RngCore};

    fn bytes<const N: usize>(text: &str) -> [u8; N] {
        unhex(text).unwrap().try_into().unwrap()
    }

    /// Hands out one number and then zeros. SPAKE2 asks for 64 bytes, the smallest first.
    struct Told([u8; 32]);
    impl RngCore for Told {
        fn next_u32(&mut self) -> u32 {
            unreachable!()
        }
        fn next_u64(&mut self) -> u64 {
            unreachable!()
        }
        fn fill_bytes(&mut self, to: &mut [u8]) {
            to.fill(0);
            to[..32].copy_from_slice(&self.0);
        }
        fn try_fill_bytes(&mut self, to: &mut [u8]) -> Result<(), Error> {
            self.fill_bytes(to);
            Ok(())
        }
    }
    impl CryptoRng for Told {}

    /// From `test_compat.py` of python-spake2 (MIT), which magic-wormhole uses.
    #[test]
    fn the_exchange_gives_the_known_messages_and_key() {
        let start = |scalar: &str| {
            let none = Identity::new(b"");
            Spake2::<Ed25519Group>::start_symmetric_with_rng(&Password::new("password"), &none, Told(bytes(scalar)))
        };
        let (one, first) = start("b503249504a6737206a57cdc563c0ccea23f7c3c08dcfa391a32d3dc741e980e");
        let (two, second) = start("6a4b5ca61d9fe9d9c7148596788b519c041694a1dfc9a7877d4368cb56af8801");
        assert_eq!(hex(&first), "5308f692d38c4034ad6e2e1054c469ca1dbe990bcaec4bbd3ad78c7d968eadd0b3");
        assert_eq!(hex(&second), "5329e2d5f9b7a53e609204115c6458921b0bb27419ce82a27679fc5961002897df");
        let key = "9c4fccaa3f0740615cee6fd10ed5d3a311b91b5bdc65f53e4ea7cb2fe8aa96eb";
        assert_eq!(hex(&Pake(one).finish(&second).unwrap().0), key);
        assert_eq!(hex(&Pake(two).finish(&first).unwrap().0), key);
    }

    /// These and the next from `test_keys.py` of magic-wormhole (MIT).
    #[test]
    fn keys_for_a_purpose_are_the_known_ones() {
        let main = Key(bytes("588ba9eef353778b074413a0140205d90d7479e36e0dd4ee35bb729d26131ef1"));
        assert_eq!(hex(&main.derive(b"purpose1").0), "835b5df80ce9ca46908e8524fb308649122cfbcefbeaa7e65061c6ef08ee1b2a");
        for (side, phase, want) in [
            ("side1", "phase1", "3af6a61d1a111225cc8968c6ca6265efe892065c3ab46de79dda21306b062990"),
            ("side1", "phase2", "88a1dd12182d989ff498022a9656d1e2806f17328d8bf5d8d0c9753e4381a752"),
            ("side2", "phase1", "a306627b436ec23bdae3af8fa90c9ac927780d86be1831003e7f617c518ea689"),
            ("side2", "phase2", "bf99e3e16420f2dad33f9b1ccb0be1462b253d639dacdb50ed9496fa528d8758"),
        ] {
            assert_eq!(hex(&main.phase(side, phase).0), want);
        }
    }

    #[test]
    fn a_closed_message_is_the_known_one_and_opens_only_whole() {
        let key = Key(bytes("ddc543ef8e4629a603d39dd0307a51bb1e7adb9cb259f6b085c91d0842a18679"));
        let plain = unhex("edc089a518219ec1cee184e89d2d37af").unwrap();
        let nonce = bytes("2d5e43eb465aa42e750f991e425bee485f06abad7e04af80");
        let closed = key.seal(&nonce, &plain);
        assert_eq!(hex(&closed), "fe318e39d0e4ce932d2b54b300c56d2cda55ee5f0488d63eb1d5f76f7919a49a");
        let mut all = [&nonce[..], &closed].concat();
        assert!(key.read(&all).as_deref() == Some(&plain[..]));
        all[30] ^= 1;
        assert!(key.read(&all).is_none() && key.read(&all[..20]).is_none());
        assert!(key.read(&key.close(b"x")).as_deref() == Some(b"x"));
    }

    #[test]
    fn a_wrong_code_gives_another_key() {
        let meet = |a: &str, b: &str| {
            let ((one, first), (two, second)) = (Pake::new(a), Pake::new(b));
            one.finish(&second).unwrap() == two.finish(&first).unwrap()
        };
        assert!(meet("7-guitarist-revenge", "7-guitarist-revenge"));
        assert!(!meet("7-guitarist-revenge", "7-guitarist-reward"));
        for junk in [&b""[..], b"S", &[0x53; 33], &[0x41; 33], &[0x53; 200]] {
            // Some of these are points of the curve; then the key is simply another one.
            let _ = Pake::new("7-guitarist-revenge").0.finish(junk);
        }
    }
}
