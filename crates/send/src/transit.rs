//! The line on which the files go. Both sides try every way to each other at once and take one. From here every way leads out: to
//! the other computer if it listens, and to the relay, where the two are joined. What goes over it is closed either way.

use crate::keys::{hex, random, Key, NONCE, TAG};
use crate::stop::{Guard, Stop};
use crate::why::Why;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long both sides look for a way.
const LOOK: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(10);
/// So long the relay has to wait for a straight way.
const PATIENCE: Duration = Duration::from_millis(1500);
/// How many ways the other side may name.
const WAYS: usize = 16;
/// What the other programs send at a time.
pub const PIECE: usize = 16 * 1024;
const LARGEST: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Sender,
    Receiver,
}
impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Sender => "sender",
            Role::Receiver => "receiver",
        }
    }
    fn other(self) -> Role {
        match self {
            Role::Sender => Role::Receiver,
            Role::Receiver => Role::Sender,
        }
    }
}

/// "relay.example.com:4001", also as the other programs write it: "tcp:relay.example.com:4001".
pub fn address(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (host, port) = text.strip_prefix("tcp:").unwrap_or(text).rsplit_once(':')?;
    let port = port.parse().ok().filter(|p| *p != 0)?;
    let good = !host.is_empty() && host.len() < 254 && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:%[]".contains(c));
    good.then(|| (host.trim_matches(['[', ']']).to_string(), port))
}

/// What the other side is told: only the relay, because nobody can reach us from outside.
pub fn hints(relay: &(String, u16)) -> Value {
    let at = json!({ "type": "direct-tcp-v1", "priority": 0.0, "hostname": relay.0, "port": relay.1 });
    json!({ "transit": {
        "abilities-v1": [{ "type": "direct-tcp-v1" }, { "type": "relay-v1" }],
        "hints-v1": [{ "type": "relay-v1", "hints": [at] }],
    } })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Way {
    host: String,
    port: u16,
    relay: bool,
}

fn ways(relay: &(String, u16), theirs: &Value) -> Vec<Way> {
    let at = |v: &Value, relay: bool| {
        let (host, port) = (v["hostname"].as_str()?, u16::try_from(v["port"].as_u64()?).ok()?);
        (v["type"] == "direct-tcp-v1").then_some(())?;
        let (host, port) = address(&format!("{host}:{port}"))?;
        Some(Way { host, port, relay })
    };
    let mut all = vec![Way { host: relay.0.clone(), port: relay.1, relay: true }];
    // Nobody but a test has a relay on the own computer, and only there the other side is on it as well.
    let here = local(&relay.0);
    for h in theirs["hints-v1"].as_array().into_iter().flatten() {
        let found: Vec<Way> = match h["type"].as_str() {
            Some("relay-v1") => h["hints"].as_array().into_iter().flatten().filter_map(|v| at(v, true)).collect(),
            _ => at(h, false).into_iter().collect(),
        };
        for w in found {
            if all.len() < WAYS && !all.contains(&w) && (here || !local(&w.host)) {
                all.push(w);
            }
        }
    }
    all
}
/// An address that means this computer, or none.
fn local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| void(&ip))
}
fn void(ip: &IpAddr) -> bool {
    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || matches!(ip, IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some_and(|v4| void(&v4.into())))
}

fn token(key: &Key, purpose: &str) -> String {
    hex(&key.derive(purpose.as_bytes()).0)
}
fn hello(key: &Key, role: Role) -> String {
    format!("transit {} {} ready\n\n", role.name(), token(key, &format!("transit_{}", role.name())))
}
fn expect(s: &mut TcpStream, want: &str) -> io::Result<()> {
    let mut got = vec![0; want.len()];
    s.read_exact(&mut got)?;
    if got == want.as_bytes() {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

/// One way, up to where both know that the other has the key.
fn attempt(way: &Way, key: &Key, role: Role, race: &Stop, until: Instant, here: bool) -> io::Result<TcpStream> {
    let left = || until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    let mut last: io::Error = io::ErrorKind::NotFound.into();
    let addresses: Vec<SocketAddr> = (way.host.as_str(), way.port).to_socket_addrs()?.filter(|a| here || !void(&a.ip())).take(4).collect();
    for a in addresses {
        if race.is() {
            break;
        }
        let mut s = match TcpStream::connect_timeout(&a, CONNECT.min(left())) {
            Ok(s) => s,
            Err(e) => {
                last = e;
                continue;
            }
        };
        let closer = s.try_clone()?;
        let _guard = race.when(move || drop(closer.shutdown(Shutdown::Both)));
        s.set_nodelay(true)?;
        s.set_write_timeout(Some(CONNECT))?;
        s.set_read_timeout(Some(left()))?;
        if way.relay {
            s.write_all(format!("please relay {} for side {}\n", token(key, "transit_relay_token"), hex(&random::<8>())).as_bytes())?;
            // It comes once the other side is there as well.
            expect(&mut s, "ok\n")?;
        }
        s.write_all(hello(key, role).as_bytes())?;
        s.set_read_timeout(Some(if way.relay { left() } else { CONNECT.min(left()) }))?;
        expect(&mut s, &hello(key, role.other()))?;
        if role == Role::Receiver {
            // The sender picks.
            s.set_read_timeout(Some(left()))?;
            expect(&mut s, "go\n")?;
        }
        return Ok(s);
    }
    Err(last)
}

/// Tries all ways. Ends when there is a line, when none is left, or when it is stopped.
pub fn join(relay: &(String, u16), theirs: &Value, key: &Key, role: Role, stop: &Stop) -> Result<Link, Why> {
    let until = Instant::now() + LOOK;
    let race = Stop::default();
    let end = race.clone();
    let _guard = stop.when(move || end.stop());
    let (found, results) = channel();
    let here = local(&relay.0);
    let all = ways(relay, theirs);
    let mut straight = all.iter().filter(|w| !w.relay).count();
    for way in all {
        let (key, race, found) = (key.clone(), race.clone(), found.clone());
        std::thread::spawn(move || {
            let r = attempt(&way, &key, role, &race, until, here);
            let _ = found.send((way.relay, r));
        });
    }
    drop(found);
    let mut kept: Option<(TcpStream, Instant)> = None;
    let line = loop {
        if let Some((s, _)) = kept.take_if(|(_, t)| straight == 0 || Instant::now() >= *t) {
            break Some(s);
        }
        let wake = kept.as_ref().map_or(until, |(_, t)| *t);
        match results.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok((relay, r)) => {
                straight -= usize::from(!relay);
                match r {
                    // The receiver has no say, so what it gets is it.
                    Ok(s) if !relay || role == Role::Receiver => break Some(s),
                    Ok(s) if kept.is_none() => kept = Some((s, Instant::now() + PATIENCE)),
                    _ => {}
                }
            }
            Err(RecvTimeoutError::Timeout) if kept.is_some() => {}
            Err(_) => match kept.take() {
                Some((s, _)) => break Some(s),
                None => break None,
            },
        }
    };
    if stop.is() {
        return Err(Why::Stopped);
    }
    let mut s = line.ok_or(Why::NoLine)?;
    race.stop();
    if role == Role::Sender {
        s.write_all(b"go\n").map_err(|_| Why::NoLine)?;
    }
    Link::new(s, key, role, stop).map_err(|_| Why::NoLine)
}

/// The line, with each piece closed and counted. A piece that is changed, left out or sent twice does not open.
pub struct Link {
    s: TcpStream,
    out: Key,
    inn: Key,
    sent: u64,
    got: u64,
    _stop: Guard,
}

impl Link {
    fn new(s: TcpStream, key: &Key, role: Role, stop: &Stop) -> io::Result<Link> {
        let of = |r: Role| key.derive(format!("transit_record_{}_key", r.name()).as_bytes());
        let closer = s.try_clone()?;
        Ok(Link { out: of(role), inn: of(role.other()), sent: 0, got: 0, _stop: stop.when(move || drop(closer.shutdown(Shutdown::Both))), s })
    }
    /// Ends with this from now on.
    pub fn belongs(mut self, stop: &Stop) -> Result<Link, Why> {
        let closer = self.s.try_clone().map_err(|_| Why::NoLine)?;
        self._stop = stop.when(move || drop(closer.shutdown(Shutdown::Both)));
        Ok(self)
    }
    pub fn patience(&self, t: Duration) {
        let _ = self.s.set_read_timeout(Some(t));
        let _ = self.s.set_write_timeout(Some(t));
    }
    pub fn send(&mut self, piece: &[u8]) -> io::Result<()> {
        let n = nonce(self.sent);
        self.sent += 1;
        let closed = self.out.seal(&n, piece);
        let mut all = Vec::with_capacity(4 + NONCE + closed.len());
        all.extend(((NONCE + closed.len()) as u32).to_be_bytes());
        all.extend(n);
        all.extend(closed);
        self.s.write_all(&all)
    }
    pub fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut len = [0; 4];
        self.s.read_exact(&mut len)?;
        let len = u32::from_be_bytes(len) as usize;
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        if !(NONCE + TAG..=LARGEST).contains(&len) {
            return Err(bad());
        }
        let mut all = vec![0; len];
        self.s.read_exact(&mut all)?;
        let (n, closed) = all.split_first_chunk::<NONCE>().ok_or_else(bad)?;
        if *n != nonce(self.got) {
            return Err(bad());
        }
        self.got += 1;
        self.inn.open(n, closed).ok_or_else(bad)
    }
}

/// The largest end first, as all programs do it, though the document says otherwise.
fn nonce(n: u64) -> [u8; NONCE] {
    let mut out = [0; NONCE];
    out[NONCE - 8..].copy_from_slice(&n.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn an_address_of_a_relay_is_read() {
        assert_eq!(address("relay.example.com:4001"), Some(("relay.example.com".into(), 4001)));
        assert_eq!(address(" tcp:relay.example.com:4001 "), Some(("relay.example.com".into(), 4001)));
        assert_eq!(address("[2001:db8::1]:4001"), Some(("2001:db8::1".into(), 4001)));
        for bad in ["", "relay.example.com", "relay.example.com:0", ":4001", "a b:1", "x:70000"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn hints_to_this_computer_are_passed_over() {
        let direct = |host: &str, port: u64| json!({ "type": "direct-tcp-v1", "hostname": host, "port": port });
        let list = |all: Vec<Value>| json!({ "hints-v1": all });
        let relay = ("relay.example.com".to_string(), 4001);
        let bad = ["127.0.0.1", "127.9.9.9", "localhost", "::1", "0.0.0.0", "::ffff:127.0.0.1", "224.0.0.1"].map(|h| direct(h, 80)).to_vec();
        assert_eq!(ways(&relay, &list(bad)).len(), 1);
        let good = vec![
            direct("192.0.2.7", 5000),
            direct("192.0.2.7", 5000),
            direct("192.0.2.7", 70000),
            json!({ "type": "tor-tcp-v1", "hostname": "x.example.com", "port": 1 }),
            json!({ "type": "relay-v1", "hints": [direct("other.example.com", 4001)] }),
            json!("junk"),
        ];
        let w = ways(&relay, &list(good));
        assert_eq!(w.iter().map(|w| (w.host.as_str(), w.relay)).collect::<Vec<_>>(), [("relay.example.com", true), ("192.0.2.7", false), ("other.example.com", true)]);
        assert_eq!(ways(&relay, &list((0..100).map(|i| direct("192.0.2.7", 1000 + i)).collect())).len(), WAYS);
        assert_eq!(ways(&relay, &json!({ "hints-v1": null })).len(), 1);
        assert_eq!(ways(&("127.0.0.1".into(), 1), &list(vec![direct("127.0.0.1", 2)])).len(), 2);
    }

    #[test]
    fn a_piece_opens_once_and_in_its_turn() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let key = Key([7; 32]);
        let stop = Stop::default();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (b, _) = l.accept().unwrap();
        let mut raw = a.try_clone().unwrap();
        let (mut a, mut b) = (Link::new(a, &key, Role::Sender, &stop).unwrap(), Link::new(b, &key, Role::Receiver, &stop).unwrap());
        a.send(b"one").unwrap();
        a.send(b"").unwrap();
        b.send(b"back").unwrap();
        assert_eq!((b.read().unwrap(), b.read().unwrap(), a.read().unwrap()), (b"one".to_vec(), vec![], b"back".to_vec()));
        // The first once more.
        a.sent = 0;
        a.send(b"one").unwrap();
        assert_eq!(b.read().unwrap_err().kind(), io::ErrorKind::InvalidData);
        // One that wants all the memory.
        raw.write_all(&[0xff; 8]).unwrap();
        assert_eq!(b.read().unwrap_err().kind(), io::ErrorKind::InvalidData);
        // Whoever waits is woken.
        let t = std::thread::spawn(move || a.read().is_err());
        std::thread::sleep(Duration::from_millis(30));
        stop.stop();
        assert!(t.join().unwrap());
    }
}
