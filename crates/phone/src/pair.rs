//! Getting to know each other, once. Both sides show six digits and the person says on both whether they are the same.
//!
//! It is the order of Bluetooth's Numeric Comparison. Neither certificate is known yet, so somebody in between could have put in
//! their own on both sides. The code is made of both certificates and of a random number from each side, and the phone is bound to
//! its number (`commit`) before the PC says its own. So whoever is in between has to choose before they can know what the codes will
//! be, and gets one try in a million each time the person pairs, not as many as a computer can make. With only the certificates in
//! it, they could try out certificates until the six digits fit.
//!
//! ```text
//! PC     pair { name }
//! phone  commit { SHA-256("mantel-phone commit 1", certificate of the PC, of the phone, number of the phone) }
//! PC     nonce { number of the PC }
//! phone  nonce { number of the phone }      the PC checks the commit
//! both   the code from SHA-256("mantel-phone code 1", both certificates, both numbers)
//! both   same, or different                 paired when it was said and heard
//! ```

use crate::keep::{hex, random, unhex, Identity};
use crate::talk::{Say, PORT, VERSION};
use crate::tls::{print, Fail, Wire};
use ring::digest::{Context, SHA256};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

type Nonce = [u8; 32];

fn hash(what: &str, parts: [&[u8]; 4]) -> [u8; 32] {
    let mut c = Context::new(&SHA256);
    c.update(what.as_bytes());
    // All of the same length, so nothing can be moved from one to the next.
    parts.iter().for_each(|p| c.update(p));
    c.finish().as_ref().try_into().unwrap_or_default()
}
/// The prints are of the certificates that this side really has before it.
pub fn commit(pc: &[u8; 32], phone: &[u8; 32], number: &Nonce) -> [u8; 32] {
    hash("mantel-phone commit 1", [pc, phone, number, &[]])
}
/// Six digits.
pub fn code(pc: &[u8; 32], phone: &[u8; 32], of_pc: &Nonce, of_phone: &Nonce) -> String {
    let h = hash("mantel-phone code 1", [pc, phone, of_pc, of_phone]);
    let n = h[..8].iter().fold(0u64, |n, b| n << 8 | *b as u64);
    format!("{:06}", n % 1_000_000)
}

/// Why it came to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Address,
    Away,
    /// The phone is not waiting for a PC.
    Closed,
    Version,
    /// It said something that does not fit, or the line broke.
    Broken,
    /// Somebody said that the codes differ.
    Different,
    /// The person did not want to go on.
    Cancelled,
}
impl No {
    pub fn text(self) -> &'static str {
        match self {
            No::Address => "That is not an address.",
            No::Away => "Nobody answers there. Both have to be in the same network.",
            No::Closed => "Tap Pair on the phone first.",
            No::Version => "The app on the phone is of another version.",
            No::Broken => "The connection broke. Try again.",
            No::Different => "The codes were not the same. Nothing was paired.",
            No::Cancelled => "Nothing was paired.",
        }
    }
}
impl From<Fail> for No {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Away => No::Away,
            Fail::Refused => No::Closed,
            _ => No::Broken,
        }
    }
}

/// "192.0.2.7", "phone.example" or either with ":28417".
pub fn resolve(address: &str) -> Vec<SocketAddr> {
    let a = address.trim();
    let one = |a: Result<std::vec::IntoIter<SocketAddr>, std::io::Error>| a.map(|l| l.collect::<Vec<_>>()).unwrap_or_default();
    if a.is_empty() || a.contains(char::is_whitespace) {
        return Vec::new();
    }
    match a.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, PORT)],
        _ if a.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) => one(a.to_socket_addrs()),
        _ => one((a, PORT).to_socket_addrs()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub print: String,
    pub name: String,
    pub address: String,
}

/// How long the phone and the people have.
pub const PATIENCE: Duration = Duration::from_secs(180);

/// Runs until both have agreed or one has not. `open` gets the line, so that it can be closed from elsewhere; `compare` shows the code
/// and says whether it is the same.
pub fn pair(us: &Identity, name: &str, address: &str, open: impl FnOnce(Arc<Wire>), compare: impl FnOnce(&str, &str) -> bool) -> Result<Found, No> {
    let places = resolve(address);
    if places.is_empty() {
        return Err(No::Address);
    }
    let mut no = No::Away;
    let mut found = None;
    for at in places {
        match Wire::open(at, Duration::from_secs(5), us, None) {
            Ok(w) => {
                found = Some(Arc::new(w));
                break;
            }
            Err(Fail::Away) => {}
            Err(f) => no = f.into(),
        }
    }
    let wire = found.ok_or(no)?;
    open(wire.clone());
    wire.patience(Some(PATIENCE));
    let result = agree(us, name, &wire, compare);
    if matches!(result, Err(No::Different | No::Broken | No::Cancelled)) {
        let _ = wire.say(&Say::Different);
    }
    wire.close();
    result.map(|name| Found { print: wire.print.clone(), name, address: address.trim().into() })
}

fn agree(us: &Identity, name: &str, wire: &Wire, compare: impl FnOnce(&str, &str) -> bool) -> Result<String, No> {
    let ours: [u8; 32] = unhex(&print(&us.certificate)).ok_or(No::Broken)?;
    let theirs: [u8; 32] = unhex(&wire.print).ok_or(No::Broken)?;
    let mine: Nonce = random().map_err(|_| No::Broken)?;
    wire.say(&Say::Pair { version: VERSION, name: name.into() })?;
    let (name, bound) = match wire.hear()? {
        Say::Commit { name, hash } => (name, unhex::<32>(&hash).ok_or(No::Broken)?),
        Say::Refused { why } if why == "version" => return Err(No::Version),
        Say::Refused { .. } => return Err(No::Closed),
        _ => return Err(No::Broken),
    };
    wire.say(&Say::Nonce { value: hex(&mine) })?;
    let Say::Nonce { value } = wire.hear()? else { return Err(No::Broken) };
    let number: Nonce = unhex(&value).ok_or(No::Broken)?;
    if commit(&ours, &theirs, &number) != bound {
        return Err(No::Broken);
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    if !compare(&code(&ours, &theirs, &mine, &number), &name) {
        return Err(No::Different);
    }
    wire.say(&Say::Same)?;
    match wire.hear()? {
        Say::Same => Ok(name),
        Say::Different => Err(No::Different),
        _ => Err(No::Broken),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same numbers stand in the tests of the app.
    #[test]
    fn both_languages_make_the_same_code() {
        let (pc, phone) = ([1u8; 32], [2u8; 32]);
        assert_eq!(hex(&commit(&pc, &phone, &[4; 32])), include_str!("../samples/code.txt").lines().next().unwrap());
        assert_eq!(code(&pc, &phone, &[3; 32], &[4; 32]), include_str!("../samples/code.txt").lines().nth(1).unwrap());
        assert_ne!(code(&pc, &phone, &[3; 32], &[4; 32]), code(&phone, &pc, &[3; 32], &[4; 32]));
    }

    #[test]
    fn an_address_may_have_a_port() {
        assert_eq!(resolve(" 192.0.2.7 "), ["192.0.2.7:28417".parse().unwrap()]);
        assert_eq!(resolve("192.0.2.7:99"), ["192.0.2.7:99".parse().unwrap()]);
        assert_eq!(resolve("fd00::7"), ["[fd00::7]:28417".parse().unwrap()]);
        assert!(resolve("").is_empty() && resolve("my phone").is_empty());
    }
}
