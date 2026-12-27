//! The conversation through the mailbox server. The server keeps a few closed messages until both have them; it sees neither the
//! words of the code nor what is said. All of it runs on the thread of the transfer: others only put notes into its box.

use crate::code;
use crate::keys::{hex, random, unhex, Key, Pake, APP};
use crate::socket::Socket;
use crate::stop::{Guard, Stop};
use crate::transit::Link;
use crate::why::{clean, Why};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the server may take to say hello, and to say goodbye.
const HELLO: Duration = Duration::from_secs(20);
const BYE: Duration = Duration::from_millis(1500);
/// So long the line to the server may be gone, for example while the computer changes to another network.
const GONE: Duration = Duration::from_secs(10 * 60);
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// More than any two programs say to each other.
const MOST: usize = 1000;

/// What lands in the box.
pub enum Note {
    /// From the web socket with this number. Those of earlier ones no longer count.
    Socket(u32, Word),
    Stop,
    /// How the search for a line ended.
    Line(Box<Result<Link, Why>>),
    /// The person said yes or no.
    Answer(bool),
}
pub enum Word {
    Open,
    Text(Vec<u8>),
    Gone,
}

pub enum Event {
    /// The server gave this number for a new code.
    Plate(String),
    /// Both have the same code.
    Met,
    Said(Value),
    Line(Result<Link, Why>),
    Answer(bool),
    /// The time is over.
    Time,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Until then the line has to stand.
    Opening(Instant),
    Up,
    /// Then it is tried again.
    Down(Instant),
}

struct Mine {
    phase: String,
    body: Vec<u8>,
    /// The server has it.
    there: bool,
}

pub struct Talk {
    url: String,
    side: String,
    notes: Receiver<Note>,
    post: Sender<Note>,
    socket: Arc<Socket>,
    number: u32,
    state: State,
    /// There was a line once, so the address is right.
    ever: bool,
    lost: Option<Instant>,
    pause: Duration,

    plate: Option<String>,
    mailbox: Option<String>,
    released: bool,
    mine: Vec<Mine>,
    seen: HashSet<String>,
    /// Who the other one is. A third would be a guesser.
    peer: Option<String>,

    code: Option<String>,
    pake: Option<Pake>,
    key: Option<Key>,
    met: bool,
    next_mine: u32,
    next_theirs: u32,
    waiting: BTreeMap<u32, Vec<u8>>,
    version: Option<Vec<u8>>,
    stopped: bool,
    _stop: Guard,
}

impl Talk {
    /// With a code to join one who has it, without to get a number for a new one.
    pub fn new(url: &str, code: Option<&str>, stop: &Stop) -> Talk {
        let (post, notes) = channel();
        let bell = post.clone();
        let guard = stop.when(move || drop(bell.send(Note::Stop)));
        let mut t = Talk {
            url: url.into(),
            side: hex(&random::<5>()),
            notes,
            post,
            socket: Arc::default(),
            number: 0,
            state: State::Up,
            ever: false,
            lost: None,
            pause: FIRST_PAUSE,
            plate: None,
            mailbox: None,
            released: false,
            mine: vec![],
            seen: HashSet::new(),
            peer: None,
            code: None,
            pake: None,
            key: None,
            met: false,
            next_mine: 0,
            next_theirs: 0,
            waiting: BTreeMap::new(),
            version: None,
            stopped: false,
            _stop: guard,
        };
        if let Some(code) = code {
            t.plate = Some(code::plate_of(code).into());
            t.code(code);
        }
        t.open();
        t
    }
    /// Where other threads put what they have.
    pub fn post(&self) -> Sender<Note> {
        self.post.clone()
    }
    /// The key for the line. None until both have met.
    pub fn transit(&self) -> Option<Key> {
        self.key.as_ref().filter(|_| self.met).map(Key::transit)
    }
    pub fn met(&self) -> bool {
        self.met
    }
    /// The server has not given a number yet.
    pub fn waits(&self) -> bool {
        self.plate.is_none()
    }
    /// The whole code, once it is made up. The exchange begins with it.
    pub fn code(&mut self, code: &str) {
        let (pake, message) = Pake::new(code);
        self.code = Some(code.into());
        self.pake = Some(pake);
        self.add("pake", json!({ "pake_v1": hex(&message) }).to_string().into_bytes());
    }
    /// To the other side. Only once both have met.
    pub fn say(&mut self, what: &Value) {
        let Some(key) = &self.key else { return };
        let phase = self.next_mine.to_string();
        self.next_mine += 1;
        let body = key.phase(&self.side, &phase).close(what.to_string().as_bytes());
        self.add(&phase, body);
    }

    fn open(&mut self) {
        self.number += 1;
        self.socket = Arc::default();
        self.state = State::Opening(Instant::now() + HELLO);
        let (socket, url, post, n) = (self.socket.clone(), self.url.clone(), self.post.clone(), self.number);
        std::thread::spawn(move || {
            if socket.open(&url).is_ok() {
                let _ = post.send(Note::Socket(n, Word::Open));
                while let Ok(text) = socket.read() {
                    if post.send(Note::Socket(n, Word::Text(text))).is_err() {
                        break;
                    }
                }
            }
            let _ = post.send(Note::Socket(n, Word::Gone));
        });
    }
    /// What cannot be sent now is sent again on the next line.
    fn tell(&mut self, mut message: Value) {
        message["id"] = json!(hex(&random::<4>()));
        if self.socket.send(message.to_string().as_bytes()).is_err() {
            // The thread that reads notices as well, and brings the word.
            self.socket.cut();
        }
    }
    fn add(&mut self, phase: &str, body: Vec<u8>) {
        if self.state == State::Up && self.mailbox.is_some() {
            self.tell(json!({ "type": "add", "phase": phase, "body": hex(&body) }));
        }
        self.mine.push(Mine { phase: phase.into(), body, there: false });
    }
    fn claim(&mut self) {
        if let Some(plate) = self.plate.clone().filter(|_| !self.released) {
            self.tell(json!({ "type": "claim", "nameplate": plate }));
        }
    }
    fn enter(&mut self) {
        let Some(mailbox) = self.mailbox.clone() else { return };
        self.tell(json!({ "type": "open", "mailbox": mailbox }));
        let left: Vec<Value> = self.mine.iter().filter(|m| !m.there).map(|m| json!({ "type": "add", "phase": m.phase, "body": hex(&m.body) })).collect();
        left.into_iter().for_each(|m| self.tell(m));
    }
    fn gone(&mut self) -> Result<(), Why> {
        self.socket.cut();
        let since = *self.lost.get_or_insert_with(Instant::now);
        if !self.ever {
            return Err(Why::NoServer);
        }
        if since.elapsed() > GONE {
            return Err(Why::Lost);
        }
        self.state = State::Down(Instant::now() + self.pause);
        self.pause = (self.pause * 3 / 2).min(LONGEST_PAUSE);
        Ok(())
    }

    /// Waits for what happens next, until then at most.
    pub fn next(&mut self, until: Option<Instant>) -> Result<Event, Why> {
        loop {
            if let Some(e) = self.ready()? {
                return Ok(e);
            }
            let own = match self.state {
                State::Opening(t) | State::Down(t) => Some(t),
                State::Up => None,
            };
            let note = match own.into_iter().chain(until).min() {
                Some(t) => match self.notes.recv_timeout(t.saturating_duration_since(Instant::now())) {
                    Ok(n) => Some(n),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Err(Why::Lost),
                },
                None => Some(self.notes.recv().map_err(|_| Why::Lost)?),
            };
            match note {
                None if until.is_some_and(|u| Instant::now() >= u) => return Ok(Event::Time),
                None => match self.state {
                    State::Opening(_) => self.gone()?,
                    State::Down(_) => self.open(),
                    State::Up => {}
                },
                Some(Note::Stop) => {
                    self.stopped = true;
                    return Err(Why::Stopped);
                }
                Some(Note::Line(l)) => return Ok(Event::Line(*l)),
                Some(Note::Answer(yes)) => return Ok(Event::Answer(yes)),
                Some(Note::Socket(n, word)) if n == self.number => match word {
                    Word::Open => {}
                    Word::Gone if matches!(self.state, State::Down(_)) => {}
                    Word::Gone => self.gone()?,
                    Word::Text(t) => {
                        if let Some(e) = self.heard(&t)? {
                            return Ok(e);
                        }
                    }
                },
                Some(Note::Socket(..)) => {}
            }
        }
    }

    /// From the server.
    fn heard(&mut self, text: &[u8]) -> Result<Option<Event>, Why> {
        // What cannot be read is as good as not said: a newer server may say more.
        let Ok(m) = serde_json::from_slice::<Value>(text) else { return Ok(None) };
        let str = |key: &str| m[key].as_str().unwrap_or_default();
        match str("type") {
            "welcome" => {
                let w = &m["welcome"];
                // Some servers always have the word, with nothing in it.
                if let Some(e) = w["error"].as_str().and_then(clean) {
                    return Err(Why::Server(e));
                }
                if let Some(how) = w["permission-required"].as_object() {
                    if !how.contains_key("none") {
                        return Err(Why::Server("this program is not allowed to use it".into()));
                    }
                    self.tell(json!({ "type": "submit-permissions", "method": "none" }));
                }
                (self.state, self.ever, self.lost, self.pause) = (State::Up, true, None, FIRST_PAUSE);
                self.tell(json!({ "type": "bind", "appid": APP, "side": self.side, "client_version": ["mantel", env!("CARGO_PKG_VERSION")] }));
                match &self.plate {
                    None => self.tell(json!({ "type": "allocate" })),
                    Some(_) if self.released => self.enter(),
                    Some(_) => self.claim(),
                }
            }
            "allocated" if self.plate.is_none() => {
                let plate = str("nameplate");
                if !code::plate(plate) {
                    return Err(Why::Strange);
                }
                self.plate = Some(plate.into());
                self.claim();
                return Ok(Some(Event::Plate(plate.into())));
            }
            "claimed" => {
                self.mailbox = Some(str("mailbox").into());
                self.enter();
            }
            "message" => {
                let (side, phase) = (str("side"), str("phase"));
                if side == self.side {
                    self.mine.iter_mut().filter(|m| m.phase == phase).for_each(|m| m.there = true);
                    return Ok(None);
                }
                if self.peer.get_or_insert_with(|| side.into()) != side || self.seen.len() >= MOST || !self.seen.insert(phase.into()) {
                    return Ok(None);
                }
                if !self.released {
                    self.released = true;
                    // The number is free for others now. The two have found each other.
                    if let Some(plate) = self.plate.clone() {
                        self.tell(json!({ "type": "release", "nameplate": plate }));
                    }
                }
                self.message(phase, &unhex(str("body")).unwrap_or_default())?;
            }
            "error" if str("error") == "crowded" => return Err(Why::Used),
            "error" => return Err(Why::Server(clean(str("error")).unwrap_or_else(|| "something went wrong".into()))),
            _ => {}
        }
        Ok(None)
    }
    /// From the other side.
    fn message(&mut self, phase: &str, body: &[u8]) -> Result<(), Why> {
        match phase {
            "pake" => {
                let theirs = serde_json::from_slice::<Value>(body).ok().and_then(|v| unhex(v["pake_v1"].as_str()?)).ok_or(Why::Strange)?;
                let Some(pake) = self.pake.take() else { return Ok(()) };
                let key = pake.finish(&theirs).ok_or(Why::Strange)?;
                let version = json!({ "abilities": [], "app_versions": {} }).to_string();
                let closed = key.phase(&self.side, "version").close(version.as_bytes());
                self.key = Some(key);
                self.add("version", closed);
            }
            "version" => self.version = Some(body.into()),
            _ => {
                if let Ok(n) = phase.parse::<u32>() {
                    self.waiting.insert(n, body.into());
                }
            }
        }
        Ok(())
    }
    fn read(&self, phase: &str, body: &[u8]) -> Result<Value, Why> {
        let (Some(key), Some(peer)) = (&self.key, &self.peer) else { return Err(Why::Strange) };
        let plain = key.phase(peer, phase).read(body).ok_or(Why::WrongCode)?;
        serde_json::from_slice(&plain).map_err(|_| Why::Strange)
    }
    /// What has come in full and is next. The server may turn the order round.
    fn ready(&mut self) -> Result<Option<Event>, Why> {
        if self.key.is_none() {
            return Ok(None);
        }
        if !self.met {
            let Some(body) = self.version.take() else { return Ok(None) };
            self.read("version", &body)?;
            self.met = true;
            return Ok(Some(Event::Met));
        }
        let Some(body) = self.waiting.remove(&self.next_theirs) else { return Ok(None) };
        let said = self.read(&self.next_theirs.to_string(), &body)?;
        self.next_theirs += 1;
        Ok(Some(Event::Said(said)))
    }

    /// Whether the other side says within this time why it has ended the line.
    pub fn last_word(&mut self, within: Duration) -> Option<Why> {
        let until = Instant::now() + within;
        loop {
            match self.next(Some(until)) {
                Ok(Event::Said(v)) if v["error"].is_string() => return Some(refusal(&v)),
                Ok(Event::Time) => return None,
                Ok(_) => {}
                Err(Why::Stopped) => return Some(Why::Stopped),
                Err(_) => return None,
            }
        }
    }
    /// Leaves nothing behind on the server. `why`: what the other side should hear.
    pub fn end(mut self, result: &Result<(), Why>) {
        let mood = match result {
            Ok(()) => "happy",
            Err(Why::WrongCode | Why::Guessed) => "scary",
            Err(_) if self.peer.is_none() => "lonely",
            Err(_) => "errory",
        };
        if let Some(told) = result.as_ref().err().and_then(Why::told).filter(|_| self.met) {
            self.say(&json!({ "error": told }));
        }
        if self.state == State::Up {
            if let Some(plate) = self.plate.clone().filter(|_| !self.released) {
                self.tell(json!({ "type": "release", "nameplate": plate }));
            }
            if let Some(mailbox) = self.mailbox.clone() {
                self.tell(json!({ "type": "close", "mailbox": mailbox, "mood": mood }));
                // Until the server has it, or the line would be cut before the words are through.
                let until = Instant::now() + BYE;
                while let Ok(note) = self.notes.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    match note {
                        Note::Socket(n, Word::Text(t)) if n == self.number && serde_json::from_slice::<Value>(&t).is_ok_and(|v| v["type"] == "closed") => break,
                        Note::Socket(n, Word::Gone) if n == self.number => break,
                        _ => {}
                    }
                }
            }
        }
    }
}

/// What it means when the other side says `{"error": …}`.
pub fn refusal(said: &Value) -> Why {
    match said["error"].as_str().unwrap_or_default() {
        // The two that we say ourselves; the second is what all programs say.
        "cancelled" => Why::Theirs(None),
        e if e.contains("rejected") => Why::Refused,
        e => Why::Theirs(clean(e)),
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.socket.cut();
    }
}
