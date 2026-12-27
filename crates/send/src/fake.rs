//! A made-up mailbox server and relay on 127.0.0.1, written from the documents. They can be told to fail.

use crate::keys::{hex, random};
use crate::lock;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA1_ALG_HANDLE};

struct Peer {
    n: u64,
    side: String,
    s: TcpStream,
}
#[derive(Default)]
struct Room {
    said: Vec<Value>,
    peers: Vec<(u64, TcpStream)>,
}
#[derive(Default)]
struct Rooms {
    /// Which sides ever had which number, the room of it, and which of them have let it go.
    plates: HashMap<String, (Vec<String>, String, Vec<String>)>,
    rooms: HashMap<String, Room>,
    open: Vec<(u64, TcpStream)>,
    moods: Vec<String>,
}
#[derive(Default)]
pub struct Mailbox {
    pub url: String,
    rooms: Mutex<Rooms>,
    pub welcome: Mutex<Value>,
    /// Nobody gets in.
    pub shut: AtomicBool,
    /// Says everything twice and the last first.
    pub muddled: AtomicBool,
    count: AtomicU64,
}

fn frame(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut h = [0; 2];
    s.read_exact(&mut h).ok()?;
    let len = match h[1] & 0x7f {
        126 => {
            let mut b = [0; 2];
            s.read_exact(&mut b).ok()?;
            u16::from_be_bytes(b) as usize
        }
        127 => panic!("nobody says so much"),
        n => n as usize,
    };
    assert!(h[1] & 0x80 != 0, "a client has to mask");
    let mut mask = [0; 4];
    s.read_exact(&mut mask).ok()?;
    let mut b = vec![0; len];
    s.read_exact(&mut b).ok()?;
    b.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
    Some((h[0] & 15, b))
}
fn put(s: &TcpStream, kind: u8, b: &[u8]) {
    let mut all = vec![0x80 | kind];
    if b.len() < 126 {
        all.push(b.len() as u8);
    } else {
        all.push(126);
        all.extend((b.len() as u16).to_be_bytes());
    }
    all.extend(b);
    let mut s = s;
    let _ = s.write_all(&all);
}
fn say(s: &TcpStream, v: &Value) {
    put(s, 1, v.to_string().as_bytes());
}
fn accept(key: &str) -> String {
    let mut out = [0u8; 20];
    let all = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, all.as_bytes(), &mut out) }.ok().unwrap();
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for c in out.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        (0..4).for_each(|i| text.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }));
    }
    text
}

impl Mailbox {
    pub fn new() -> Arc<Mailbox> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/v1", l.local_addr().unwrap());
        let m = Arc::new(Mailbox { url, welcome: Mutex::new(json!({ "motd": "hello", "error": "" })), ..Mailbox::default() });
        let all = m.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let m = all.clone();
                std::thread::spawn(move || m.serve(s));
            }
        });
        m
    }
    /// All lines at once.
    pub fn cut(&self) {
        for (_, s) in lock(&self.rooms).open.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    /// How the two took their leave. A side may be done before its last word is read here.
    pub fn moods(&self) -> Vec<String> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while lock(&self.rooms).moods.len() < 2 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        lock(&self.rooms).moods.clone()
    }
    /// Until somebody has come into a room. Whoever stops before that has nothing to take leave of.
    pub fn until_inside(&self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while lock(&self.rooms).rooms.values().all(|r| r.peers.is_empty()) {
            assert!(std::time::Instant::now() < until, "nobody comes");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    /// How many numbers are still taken.
    pub fn taken(&self) -> usize {
        lock(&self.rooms).plates.len()
    }
    /// All that ever went through here, for a look whether something is in it that should not be.
    pub fn said(&self) -> String {
        lock(&self.rooms).rooms.values().flat_map(|r| r.said.iter().map(Value::to_string)).collect()
    }
    fn serve(&self, mut s: TcpStream) {
        let (mut head, mut b) = (vec![], [0]);
        while !head.ends_with(b"\r\n\r\n") {
            if s.read_exact(&mut b).is_err() {
                return;
            }
            head.push(b[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let key = head.lines().find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case("Sec-WebSocket-Key"))).unwrap().1;
        if self.shut.load(SeqCst) {
            let _ = s.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let _ = s.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", accept(key)).as_bytes());
        let mut me = Peer { n: self.count.fetch_add(1, SeqCst), side: String::new(), s: s.try_clone().unwrap() };
        lock(&self.rooms).open.push((me.n, s.try_clone().unwrap()));
        say(&s, &json!({ "type": "welcome", "welcome": *lock(&self.welcome) }));
        while let Some((kind, b)) = frame(&mut s) {
            match kind {
                1 | 2 => self.heard(&mut me, &serde_json::from_slice(&b).unwrap()),
                9 => put(&s, 10, &b),
                8 => {
                    put(&s, 8, &b);
                    break;
                }
                _ => {}
            }
        }
        let mut r = lock(&self.rooms);
        r.open.retain(|p| p.0 != me.n);
        r.rooms.values_mut().for_each(|r| r.peers.retain(|p| p.0 != me.n));
        let _ = s.shutdown(Shutdown::Both);
    }
    fn heard(&self, me: &mut Peer, m: &Value) {
        let str = |k: &str| m[k].as_str().unwrap_or_default().to_string();
        assert!(m["id"].is_string());
        let mut r = lock(&self.rooms);
        say(&me.s, &json!({ "type": "ack", "id": m["id"] }));
        match m["type"].as_str().unwrap() {
            "bind" => {
                assert_eq!(m["appid"], crate::keys::APP);
                me.side = str("side");
            }
            "allocate" => {
                let plate = (1..).map(|n| n.to_string()).find(|n| !r.plates.contains_key(n)).unwrap();
                r.plates.insert(plate.clone(), (vec![me.side.clone()], hex(&random::<4>()), vec![]));
                say(&me.s, &json!({ "type": "allocated", "nameplate": plate }));
            }
            "claim" => {
                let (sides, room, _) = r.plates.entry(str("nameplate")).or_insert_with(|| (vec![], hex(&random::<4>()), vec![]));
                if !sides.contains(&me.side) {
                    sides.push(me.side.clone());
                }
                if sides.len() > 2 {
                    return say(&me.s, &json!({ "type": "error", "error": "crowded", "orig": m }));
                }
                say(&me.s, &json!({ "type": "claimed", "mailbox": room }));
            }
            "release" => {
                let gone = r.plates.get_mut(&str("nameplate")).is_some_and(|p| {
                    p.2.push(me.side.clone());
                    p.0.iter().all(|s| p.2.contains(s))
                });
                if gone {
                    r.plates.remove(&str("nameplate"));
                }
                say(&me.s, &json!({ "type": "released" }));
            }
            "open" => {
                let room = r.rooms.entry(str("mailbox")).or_default();
                room.peers.push((me.n, me.s.try_clone().unwrap()));
                let twice = self.muddled.load(SeqCst);
                let old: Vec<&Value> = if twice { room.said.iter().rev().chain(&room.said).collect() } else { room.said.iter().collect() };
                old.into_iter().for_each(|m| say(&me.s, m));
            }
            "add" => {
                let v = json!({ "type": "message", "side": me.side, "phase": m["phase"], "body": m["body"] });
                let room = r.rooms.values_mut().find(|r| r.peers.iter().any(|p| p.0 == me.n)).expect("add without open");
                room.said.push(v.clone());
                let times = if self.muddled.load(SeqCst) { 2 } else { 1 };
                room.peers.iter().for_each(|p| (0..times).for_each(|_| say(&p.1, &v)));
            }
            "close" => {
                r.moods.push(str("mood"));
                if let Some(room) = r.rooms.get_mut(&str("mailbox")) {
                    room.peers.retain(|p| p.0 != me.n);
                }
                say(&me.s, &json!({ "type": "closed" }));
            }
            other => panic!("unknown: {other}"),
        }
    }
}

#[derive(Default)]
pub struct Relay {
    pub port: u16,
    waiting: Mutex<HashMap<String, TcpStream>>,
    /// Waits this long before each piece.
    pub slow: AtomicU64,
    /// Cuts the line after so many bytes. 0: never.
    pub cut_after: AtomicU64,
    /// Changes one byte there. 0: never.
    pub spoil_at: AtomicU64,
    /// Lets everybody in and joins nobody.
    pub deaf: AtomicBool,
    pub joined: AtomicU64,
    pub seen: Mutex<Vec<u8>>,
}
impl Relay {
    pub fn new() -> Arc<Relay> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let r = Arc::new(Relay { port: l.local_addr().unwrap().port(), ..Relay::default() });
        let all = r.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let r = all.clone();
                std::thread::spawn(move || r.serve(s));
            }
        });
        r
    }
    fn serve(self: Arc<Self>, mut s: TcpStream) {
        let (mut line, mut b) = (vec![], [0]);
        while !line.ends_with(b"\n") {
            if s.read_exact(&mut b).is_err() {
                return;
            }
            line.push(b[0]);
        }
        if self.deaf.load(SeqCst) {
            return drop(s.read(&mut b));
        }
        let line = String::from_utf8(line).unwrap();
        let words: Vec<&str> = line.trim_end().split(' ').collect();
        assert!(words[..2] == ["please", "relay"] && words[2].len() == 64 && words[3..5] == ["for", "side"] && words[5].len() == 16, "{line}");
        let mut waiting = lock(&self.waiting);
        let Some(mut other) = waiting.remove(words[2]) else {
            waiting.insert(words[2].into(), s);
            return;
        };
        drop(waiting);
        self.joined.fetch_add(1, SeqCst);
        let _ = (s.write_all(b"ok\n"), other.write_all(b"ok\n"));
        let (a, b, me) = (s.try_clone().unwrap(), other.try_clone().unwrap(), self.clone());
        std::thread::spawn(move || me.carry(a, b));
        self.carry(other, s);
    }
    fn carry(&self, mut from: TcpStream, mut to: TcpStream) {
        let (mut b, mut n) = (vec![0; 8192], 0u64);
        while let Ok(got @ 1..) = from.read(&mut b) {
            std::thread::sleep(Duration::from_millis(self.slow.load(SeqCst)));
            let (cut, spoil) = (self.cut_after.load(SeqCst), self.spoil_at.load(SeqCst));
            if spoil > 0 && (n..n + got as u64).contains(&spoil) {
                b[(spoil - n) as usize] ^= 1;
            }
            n += got as u64;
            lock(&self.seen).extend(&b[..got]);
            if (cut > 0 && n > cut) || to.write_all(&b[..got]).is_err() {
                break;
            }
        }
        let _ = (from.shutdown(Shutdown::Both), to.shutdown(Shutdown::Both));
    }
}
