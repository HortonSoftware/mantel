//! Files and small pictures on lines of their own, so that no notification ever waits behind them. Each lane has its thread here. The
//! desk hears how far it is and how it ended, and is never held while the disk or the network is used. What is said is in
//! `docs/PHONE-LINK.md`.

use crate::engine::Engine;
use crate::land::{self, Unfinished};
use crate::parcels::{not, End, Parcel, Way};
use crate::small::{of_file, Apartment};
use crate::talk::{For, Lane, Say, Why, MAX_FILE, MAX_THUMB, PIECE, VERSION};
use crate::tls::Wire;
use crate::{lock, tls};
use ring::digest::{Context, SHA256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Without a byte for so long, a lane is dead.
const DEAD: Duration = Duration::from_secs(30);
/// So long the line has to say why a lane has broken.
const GRACE: Duration = Duration::from_millis(500);
/// How often the person sees how far it is.
const PACE: Duration = Duration::from_millis(250);
/// The sender has given up.
const GIVEN_UP: u32 = u32::MAX;
/// The one lane that has no file.
pub const PICTURES: &str = "pictures";

/// What closes a lane from outside.
#[derive(Default)]
pub struct Stop {
    stopped: AtomicBool,
    wire: Mutex<Option<Arc<Wire>>>,
}
impl Stop {
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(w) = &*lock(&self.wire) {
            w.close();
        }
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
    /// After a lane has broken without a reason: whether the phone has stopped it, or is away, is said on the line, perhaps a moment later.
    pub fn listen(&self) {
        let until = Instant::now() + GRACE;
        while !self.stopped() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The lanes that are open, by the id of their file.
#[derive(Default)]
pub struct Lanes(Mutex<HashMap<String, Arc<Stop>>>);
impl Lanes {
    /// Before it begins. Another one with the same id is closed.
    pub fn enter(&self, id: &str) -> Arc<Stop> {
        let stop = Arc::new(Stop::default());
        if let Some(old) = lock(&self.0).insert(id.into(), stop.clone()) {
            old.stop();
        }
        stop
    }
    pub fn close(&self, id: &str) {
        let one = lock(&self.0).get(id).cloned();
        if let Some(s) = one {
            s.stop();
        }
    }
    pub fn leave(&self, id: &str, stop: &Arc<Stop>) {
        let mut all = lock(&self.0);
        if all.get(id).is_some_and(|s| Arc::ptr_eq(s, stop)) {
            all.remove(id);
        }
    }
    /// How many there are, for tests.
    pub fn count(&self) -> usize {
        lock(&self.0).len()
    }
}

/// Calls the phone once more, to where the line is, and says what for.
fn open(e: &Engine, stop: &Stop, lane: Lane) -> Result<Arc<Wire>, End> {
    let away = || not(Why::Away);
    let (us, print, at, life) = e.phone().ok_or_else(away)?;
    let lane = Say::Lane(Lane { life, ..lane });
    let mut tries = 0;
    loop {
        let wire = Arc::new(Wire::open(at, Duration::from_secs(10), &us, Some(&print)).map_err(|f| not(if f == tls::Fail::Away { Why::Away } else { Why::Failed }))?);
        *lock(&stop.wire) = Some(wire.clone());
        if stop.stopped() {
            wire.close();
            return Err(not(Why::Stopped));
        }
        wire.patience_both(DEAD);
        wire.say(&lane).map_err(|_| not(Why::Failed))?;
        match wire.hear() {
            Ok(Say::Go) => return Ok(wire),
            // The one before may not have hung up yet.
            Ok(Say::No { why: Why::Busy, .. }) if tries < 3 => {
                tries += 1;
                wire.close();
                std::thread::sleep(Duration::from_secs(1));
            }
            Ok(Say::No { why, .. }) => {
                wire.close();
                // Also on the line: the phone may have meant this call only, and still wait for its file.
                return Err(not(why));
            }
            _ => {
                wire.close();
                return Err(not(Why::Failed));
            }
        }
    }
}

fn lane(what: For) -> Lane {
    Lane { version: VERSION, life: String::new(), what, id: None, n: None, name: None, mime: None, size: None }
}

/// Tells how far it is, but not after every piece.
struct Pace<'a>(&'a Engine, Way, &'a str, Option<Instant>);
impl Pace<'_> {
    fn at(&mut self, bytes: u64) {
        if self.3.is_none_or(|t| t.elapsed() >= PACE) {
            self.3 = Some(Instant::now());
            self.0.moved(self.1, self.2, bytes);
        }
    }
}

/// Fetches a file that the phone has offered.
pub fn take(e: &Engine, p: &Parcel, stop: &Stop, unfinished: &Unfinished) -> End {
    let Some(folder) = e.downloads() else { return not(Why::Failed) };
    // Both before the phone has sent anything.
    if let Err(why) = land::room(&folder, p.size.unwrap_or(0)) {
        return not(why);
    }
    let (part, file) = match unfinished.file(&folder) {
        Ok(f) => f,
        Err(e) => return not(land::why(&e)),
    };
    part.mark();
    let wire = match open(e, stop, Lane { id: Some(p.id.clone()), ..lane(For::Take) }) {
        Ok(w) => w,
        Err(end) => return end,
    };
    // `file` is closed before it gets its name or goes away.
    let how = receive(&wire, file, p.size, &mut Pace(e, Way::In, &p.id, None)).and_then(|()| {
        if stop.stopped() {
            return Err(Some(Why::Stopped));
        }
        part.finish(&land::name(&p.name)).map_err(|e| Some(land::why(&e)))
    });
    match how {
        Ok(path) => {
            // Whatever becomes of this word, the file is there.
            let _ = wire.say(&Say::Done);
            wire.bye();
            End::Done(path)
        }
        Err(Some(why)) => {
            let known = wire.say(&Say::No { id: None, why }).is_ok();
            wire.bye();
            End::Not { why, known }
        }
        // The phone has given up, or is not there.
        Err(None) => {
            wire.close();
            End::Not { why: Why::Failed, known: true }
        }
    }
}
/// With a reason if it is for the phone to hear.
fn receive(wire: &Wire, mut to: File, size: Option<u64>, pace: &mut Pace) -> Result<(), Option<Why>> {
    let most = size.unwrap_or(MAX_FILE).min(MAX_FILE);
    let (mut sum, mut got) = (Context::new(&SHA256), 0u64);
    loop {
        let head = wire.take(4).map_err(|_| None)?;
        let n = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        match n {
            0 => break,
            GIVEN_UP => return Err(None),
            n if n as usize > PIECE => return Err(Some(Why::Failed)),
            _ => {}
        }
        got += u64::from(n);
        if got > most {
            return Err(Some(if size.is_some() { Why::Failed } else { Why::Large }));
        }
        let piece = wire.take(n as usize).map_err(|_| None)?;
        sum.update(&piece);
        to.write_all(&piece).map_err(|e| Some(land::why(&e)))?;
        pace.at(got);
    }
    let theirs = wire.take(32).map_err(|_| None)?;
    if theirs != sum.finish().as_ref() {
        return Err(Some(Why::Failed));
    }
    to.sync_all().map_err(|e| Some(land::why(&e)))
}

/// Brings a file to the phone.
pub fn give(e: &Engine, p: &Parcel, stop: &Stop) -> End {
    let gone = |e: std::io::Error| not(if e.kind() == ErrorKind::NotFound { Why::Gone } else { Why::Failed });
    let mut file = match File::open(&p.path) {
        Ok(f) => f,
        Err(e) => return gone(e),
    };
    // It may have changed while it waited.
    let size = match file.metadata() {
        Ok(m) if m.is_file() => m.len(),
        Ok(_) => return not(Why::Failed),
        Err(e) => return gone(e),
    };
    if size > MAX_FILE {
        return not(Why::Large);
    }
    let what = Lane { id: Some(p.id.clone()), n: p.n, name: Some(p.name.clone()), mime: Some(p.mime.clone()), size: Some(size), ..lane(For::Give) };
    let wire = match open(e, stop, what) {
        Ok(w) => w,
        Err(end) => return end,
    };
    let end = match send(&wire, &mut file, size, &mut Pace(e, Way::Out, &p.id, None)) {
        Ok(()) => match wire.hear() {
            Ok(Say::Done) => End::Done(p.path.clone()),
            Ok(Say::No { why, .. }) => End::Not { why, known: true },
            _ => not(Why::Failed),
        },
        Err(end) => end,
    };
    wire.bye();
    end
}
fn send(wire: &Wire, from: &mut File, size: u64, pace: &mut Pace) -> Result<(), End> {
    let failed = |_| not(Why::Failed);
    let (mut sum, mut left) = (Context::new(&SHA256), size);
    let mut piece = vec![0; 4 + PIECE];
    while left > 0 {
        let n = left.min(PIECE as u64) as usize;
        if from.read_exact(&mut piece[4..4 + n]).is_err() {
            // Shorter than it was, or its disk is gone.
            wire.send(&GIVEN_UP.to_be_bytes()).map_err(failed)?;
            return Err(not(Why::Failed));
        }
        piece[..4].copy_from_slice(&(n as u32).to_be_bytes());
        sum.update(&piece[4..4 + n]);
        wire.send(&piece[..4 + n]).map_err(failed)?;
        left -= n as u64;
        pace.at(size - left);
        // Before the end the phone only speaks to say no.
        if wire.said() {
            return Err(match wire.hear() {
                Ok(Say::No { why, .. }) => End::Not { why, known: true },
                _ => not(Why::Failed),
            });
        }
    }
    let mut last = 0u32.to_be_bytes().to_vec();
    last.extend(sum.finish().as_ref());
    wire.send(&last).map_err(failed)
}

/// Small pictures, for as long as the phone wants to see any.
pub fn pictures(e: &Engine, stop: &Stop) {
    let Ok(wire) = open(e, stop, lane(For::Pictures)) else { return };
    let _here = Apartment::enter();
    // The person looks at what is there already, and nothing has to come.
    wire.patience(None);
    while let Ok(say) = wire.hear() {
        let Say::Thumb { key, bytes: None } = say else { continue };
        let jpeg = e.saved(&key).and_then(|f| of_file(&f, MAX_THUMB)).unwrap_or_default();
        if wire.say(&Say::Thumb { key, bytes: Some(jpeg.len()) }).and_then(|()| wire.send(&jpeg)).is_err() {
            break;
        }
    }
    wire.close();
}
