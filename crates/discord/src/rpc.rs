//! Discord's local interface: frames over a named pipe, questions with a number, and events.
//! After <https://docs.discord.com/developers/topics/rpc>.

use crate::lock;
use mantel_protocol::pipe::{connect, PipeName};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long Discord may take for what it can say at once.
pub const SOON: Duration = Duration::from_secs(10);
/// A channel can bring its last messages along, which nobody here wants. More than this is not from Discord.
const MOST: usize = 16 * 1024 * 1024;

pub const HANDSHAKE: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
pub const PONG: u32 = 4;

/// Numbers that Discord gives for its errors.
pub mod code {
    pub const INVALID_CLIENT: u32 = 4000;
    pub const NO_PERMISSION: u32 = 4006;
    pub const UNKNOWN_CLIENT: u32 = 4007;
    pub const BAD_TOKEN: u32 = 4009;
    /// With which a conversation ends.
    pub const TOKEN_GONE: u32 = 4003;
}

/// Where Discord listens. It takes the first of ten that is free.
pub fn places() -> Vec<PipeName> {
    (0..10).filter_map(|n| PipeName::named(&format!(r"\\.\pipe\discord-ipc-{n}")).ok()).collect()
}

pub fn read_frame(from: &mut dyn Read) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    from.read_exact(&mut head)?;
    let [a, b, c, d, e, f, g, h] = head;
    let size = u32::from_le_bytes([e, f, g, h]) as usize;
    if size > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; size];
    from.read_exact(&mut body)?;
    Ok((u32::from_le_bytes([a, b, c, d]), body))
}

pub fn write_frame(to: &mut dyn Write, what: u32, body: &[u8]) -> io::Result<()> {
    // In one piece, because a reader may take a write for a message.
    let mut all = Vec::with_capacity(8 + body.len());
    all.extend(what.to_le_bytes());
    all.extend((body.len() as u32).to_le_bytes());
    all.extend(body);
    to.write_all(&all)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Discord does not run.
    Absent,
    /// The conversation has ended, with a number if Discord gave one.
    Ended(Option<u32>),
    TimedOut,
    /// Discord said no. `about` is what it said, in small letters: to be looked at, never shown or written down.
    No {
        code: u32,
        about: String,
    },
}

type Answer = Result<Value, Fault>;
type Waits = Result<HashMap<String, Sender<Answer>>, Option<u32>>;

struct Inner {
    write: Mutex<Box<dyn Write + Send>>,
    close: Arc<dyn Fn() + Send + Sync>,
    /// Questions without an answer. Once it has ended: with which number.
    waits: Mutex<Waits>,
    next: Mutex<u64>,
}

/// What Discord says by itself. `None`: it has ended.
pub type Sink = Box<dyn FnMut(Option<(&str, Value)>) + Send>;

/// Ends when it is dropped.
pub struct Link(Arc<Inner>);

/// Ends a conversation from elsewhere.
#[derive(Clone)]
pub struct Cutter(Arc<Inner>);
impl Cutter {
    pub fn cut(&self) {
        (self.0.close)()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        (self.0.close)();
    }
}

impl Link {
    pub fn open(at: &PipeName, client: &str, mut sink: Sink) -> Result<Link, Fault> {
        // One that belongs to another user counts as none.
        let ends = connect(at, Duration::from_secs(1)).and_then(|s| s.ends()).map_err(|_| Fault::Absent)?;
        let inner = Arc::new(Inner { write: Mutex::new(ends.write), close: ends.close, waits: Mutex::new(Ok(HashMap::new())), next: Mutex::new(0) });
        let link = Link(inner.clone());
        let (ready, is_ready) = channel();
        link.put(HANDSHAKE, &json!({ "v": 1, "client_id": client }))?;
        let mut read = ends.read;
        std::thread::spawn(move || {
            let mut why = None;
            while let Ok((what, body)) = read_frame(&mut *read) {
                match what {
                    FRAME => {
                        let Ok(mut v) = serde_json::from_slice::<Value>(&body) else { break };
                        let data = v["data"].take();
                        if v["cmd"] == "DISPATCH" {
                            match v["evt"].as_str() {
                                Some("READY") => drop(ready.send(())),
                                Some(evt) => sink(Some((evt, data))),
                                None => {}
                            }
                        } else if let Some(nonce) = v["nonce"].as_str() {
                            let asked = lock(&inner.waits).as_mut().ok().and_then(|w| w.remove(nonce));
                            let answer = if v["evt"] == "ERROR" { Err(no(&data)) } else { Ok(data) };
                            // Nobody may be waiting any more.
                            asked.map(|a| a.send(answer));
                        }
                    }
                    PING if write_frame(&mut **lock(&inner.write), PONG, &body).is_err() => break,
                    CLOSE => {
                        why = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["code"].as_u64()).map(|c| c as u32);
                        break;
                    }
                    _ => {}
                }
            }
            (inner.close)();
            *lock(&inner.waits) = Err(why);
            drop(ready);
            sink(None);
        });
        match is_ready.recv_timeout(SOON) {
            Ok(()) => Ok(link),
            Err(RecvTimeoutError::Timeout) => Err(Fault::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(link.ended()),
        }
    }

    pub fn cutter(&self) -> Cutter {
        Cutter(self.0.clone())
    }
    /// How it ended, once it has.
    pub fn ended(&self) -> Fault {
        Fault::Ended(lock(&self.0.waits).as_ref().err().copied().flatten())
    }
    fn put(&self, what: u32, v: &Value) -> Result<(), Fault> {
        write_frame(&mut **lock(&self.0.write), what, v.to_string().as_bytes()).map_err(|_| self.ended())
    }

    pub fn ask(&self, cmd: &str, args: Value, within: Duration) -> Answer {
        self.send(json!({ "cmd": cmd, "args": args }), within)
    }
    /// Begins or ends listening to an event.
    pub fn listen(&self, on: bool, evt: &str, args: Value) -> Answer {
        self.send(json!({ "cmd": if on { "SUBSCRIBE" } else { "UNSUBSCRIBE" }, "evt": evt, "args": args }), SOON)
    }
    fn send(&self, mut v: Value, within: Duration) -> Answer {
        let nonce = {
            let mut n = lock(&self.0.next);
            *n += 1;
            n.to_string()
        };
        v["nonce"] = json!(nonce);
        let (tell, answer) = channel();
        match &mut *lock(&self.0.waits) {
            Ok(w) => drop(w.insert(nonce.clone(), tell)),
            Err(why) => return Err(Fault::Ended(*why)),
        }
        self.put(FRAME, &v)?;
        answer.recv_timeout(within).unwrap_or_else(|e| match e {
            RecvTimeoutError::Timeout => {
                lock(&self.0.waits).as_mut().map(|w| w.remove(&nonce)).ok();
                Err(Fault::TimedOut)
            }
            RecvTimeoutError::Disconnected => Err(self.ended()),
        })
    }
}

fn no(data: &Value) -> Fault {
    Fault::No { code: data["code"].as_u64().unwrap_or(0) as u32, about: data.to_string().to_lowercase() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_as_discord_documents_it() {
        // The example on the page.
        let body = br#"{"v":1,"client_id":"123456789012345678"}"#;
        let mut out = Vec::new();
        write_frame(&mut out, HANDSHAKE, body).unwrap();
        assert_eq!(out[..8], [0, 0, 0, 0, body.len() as u8, 0, 0, 0]);
        assert_eq!(read_frame(&mut &out[..]).unwrap(), (HANDSHAKE, body.to_vec()));
        assert!(read_frame(&mut &[1, 0, 0, 0, 255, 255, 255, 255][..]).is_err(), "nobody makes room for four gigabytes");
        assert!(read_frame(&mut &out[..20]).is_err());
    }
}
