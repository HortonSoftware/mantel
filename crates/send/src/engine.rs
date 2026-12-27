//! A whole transfer, from the code to the last byte. Each runs on a thread of its own and tells what goes on.

use crate::code;
use crate::keys::hex;
use crate::parcel::Parcel;
use crate::place::{self, Unfinished};
use crate::socket;
use crate::stop::Stop;
use crate::talk::{refusal, Event, Note, Talk};
use crate::transit::{address, hints, join, Link, Role, PIECE};
use crate::why::Why;
use crate::zip::{self, Limit};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub const MAILBOX: &str = "ws://relay.magic-wormhole.io:4000/v1";
pub const RELAY: &str = "transit.magic-wormhole.io:4001";

/// Whoever sends is there already when somebody has the code.
const ANYBODY: Duration = Duration::from_secs(60);
/// For what a program answers by itself.
const PROGRAM: Duration = Duration::from_secs(120);
/// Without a single byte.
const SILENCE: Duration = Duration::from_secs(60);
/// The other side may have to unpack first.
const RECEIPT: Duration = Duration::from_secs(15 * 60);
/// After the line has broken, for the reason to come through the mailbox.
const REASON: Duration = Duration::from_secs(2);

/// The servers in between. Neither sees what is sent, nor what it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Servers {
    pub mailbox: String,
    pub relay: (String, u16),
}
impl Servers {
    pub fn new(mailbox: &str, relay: &str) -> Option<Servers> {
        let mailbox = mailbox.trim();
        socket::good(mailbox).then_some(())?;
        Some(Servers { mailbox: mailbox.into(), relay: address(relay)? })
    }
}

/// What the other side wants to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// As it would be called here.
    pub name: String,
    pub bytes: u64,
    /// How many there are in a folder. None: it is one file.
    pub files: Option<u64>,
    line: u64,
}
impl Offer {
    fn read(v: &Value) -> Result<Offer, Why> {
        let (f, d) = (&v["file"], &v["directory"]);
        if f.is_object() {
            let line = f["filesize"].as_u64().ok_or(Why::Strange)?;
            return Ok(Offer { name: place::name(f["filename"].as_str().ok_or(Why::Strange)?), bytes: line, files: None, line });
        }
        if d.is_object() {
            let n = |key: &str| d[key].as_u64().ok_or(Why::Strange);
            if d["mode"].as_str().is_none_or(|m| !m.starts_with("zipfile")) {
                return Err(Why::Strange);
            }
            let (bytes, files, line) = (n("numbytes")?, n("numfiles")?, n("zipsize")?);
            // The person says yes to what they see. The zip file may not take far more of the disk than that.
            if line > zip::longest(bytes, files) {
                return Err(Why::Strange);
            }
            return Ok(Offer { name: place::name(d["dirname"].as_str().ok_or(Why::Strange)?), bytes, files: Some(files), line });
        }
        Err(Why::NoFile)
    }
}

/// How the person says yes or no.
#[derive(Clone)]
pub struct Yes(Sender<Note>);
impl Yes {
    pub fn say(&self, yes: bool) {
        let _ = self.0.send(Note::Answer(yes));
    }
}

pub enum Step {
    /// To be passed on.
    Code(String),
    /// The other side is there.
    Met,
    Offer(Offer, Yes),
    /// So much of so much has gone over the line.
    Moved(u64, u64),
    /// All is over the line. The one who receives still puts it in its place.
    Last,
}
pub type Tell<'a> = &'a dyn Fn(Step);

/// Looks for the line on another thread, so that word of the other side is still heard.
fn look(talk: &mut Talk, servers: &Servers, theirs: Value, role: Role, stop: &Stop) -> Result<Link, Why> {
    let own = Stop::default();
    let end = own.clone();
    let _guard = stop.when(move || end.stop());
    let (post, relay, key) = (talk.post(), servers.relay.clone(), talk.transit().ok_or(Why::Strange)?);
    // The line belongs to the whole transfer, the search only to this.
    let (all, search) = (stop.clone(), own.clone());
    std::thread::spawn(move || {
        let r = join(&relay, &theirs, &key, role, &search).and_then(|l| l.belongs(&all));
        let _ = post.send(Note::Line(Box::new(r)));
    });
    let r = loop {
        match talk.next(None) {
            Ok(Event::Line(l)) => break l,
            Ok(Event::Said(v)) if v["error"].is_string() => break Err(refusal(&v)),
            Ok(_) => {}
            Err(why) => break Err(why),
        }
    };
    own.stop();
    r
}
/// The line has broken. Perhaps the other side says why.
fn broken(talk: &mut Talk, stop: &Stop) -> Why {
    if stop.is() {
        return Why::Stopped;
    }
    talk.last_word(REASON).unwrap_or(Why::Lost)
}

pub fn send(parcel: &Parcel, servers: &Servers, stop: &Stop, tell: Tell) -> Result<(), Why> {
    let mut talk = Talk::new(&servers.mailbox, None, stop);
    let r = send_by(&mut talk, parcel, servers, stop, tell);
    let r = r.map_err(|why| if why == Why::WrongCode { Why::Guessed } else { why });
    talk.end(&r);
    r
}
fn send_by(talk: &mut Talk, parcel: &Parcel, servers: &Servers, stop: &Stop, tell: Tell) -> Result<(), Why> {
    let until = Instant::now() + PROGRAM;
    loop {
        match talk.next((!talk.met() && talk.waits()).then_some(until))? {
            Event::Plate(plate) => {
                let code = code::new(&plate);
                talk.code(&code);
                tell(Step::Code(code));
            }
            Event::Met => break,
            Event::Time => return Err(Why::NoServer),
            _ => {}
        }
    }
    tell(Step::Met);
    talk.say(&hints(&servers.relay));
    talk.say(&parcel.offer());
    let (mut ways, mut yes) = (None, false);
    while ways.is_none() || !yes {
        // As long as it takes: a person decides over there.
        if let Event::Said(v) = talk.next(None)? {
            if v["error"].is_string() {
                return Err(refusal(&v));
            }
            if v["transit"].is_object() {
                ways = Some(v["transit"].clone());
            }
            match v["answer"]["file_ack"].as_str() {
                Some("ok") => yes = true,
                Some(_) => return Err(Why::Refused),
                None => {}
            }
        }
    }
    let mut link = look(talk, servers, ways.unwrap_or_default(), Role::Sender, stop)?;
    link.patience(SILENCE);
    let (mut moved, mut sum, mut full) = (0, Sha256::new(), Vec::with_capacity(PIECE));
    let mut out = |piece: &[u8]| {
        sum.update(piece);
        // A line that has broken because we cut it says so afterwards.
        link.send(piece).map_err(|_| Why::Lost)?;
        moved += piece.len() as u64;
        tell(Step::Moved(moved, parcel.line));
        Ok(())
    };
    let poured = parcel.pour(&mut |mut b: &[u8]| {
        while !b.is_empty() {
            let (now, later) = b.split_at(b.len().min(PIECE - full.len()));
            full.extend_from_slice(now);
            b = later;
            if full.len() == PIECE {
                out(&full)?;
                full.clear();
            }
        }
        Ok(())
    });
    let poured = poured.and_then(|()| if full.is_empty() { Ok(()) } else { out(&full) });
    match poured {
        Ok(()) => {}
        Err(Why::Lost) => return Err(broken(talk, stop)),
        Err(_) if stop.is() => return Err(Why::Stopped),
        Err(why) => return Err(why),
    }
    tell(Step::Last);
    link.patience(RECEIPT);
    let Ok(receipt) = link.read() else { return Err(broken(talk, stop)) };
    let receipt: Value = serde_json::from_slice(&receipt).map_err(|_| Why::Strange)?;
    let same = receipt["sha256"].as_str().is_none_or(|s| s.eq_ignore_ascii_case(&hex(&sum.finalize())));
    if receipt["ack"] == "ok" && same {
        Ok(())
    } else {
        Err(Why::Damaged)
    }
}

/// Where it is now. None: the person did not want it.
pub fn receive(code: &str, folder: &Path, unfinished: &Unfinished, servers: &Servers, stop: &Stop, tell: Tell) -> Result<Option<PathBuf>, Why> {
    let code = code::read(code).ok_or(Why::NoCode)?;
    let mut talk = Talk::new(&servers.mailbox, Some(&code), stop);
    let r = receive_by(&mut talk, folder, unfinished, servers, stop, tell);
    talk.end(&r.as_ref().map(drop).map_err(Clone::clone));
    r
}
fn receive_by(talk: &mut Talk, folder: &Path, unfinished: &Unfinished, servers: &Servers, stop: &Stop, tell: Tell) -> Result<Option<PathBuf>, Why> {
    let until = Instant::now() + ANYBODY;
    loop {
        match talk.next(Some(until))? {
            Event::Met => break,
            Event::Time => return Err(Why::Nobody),
            _ => {}
        }
    }
    tell(Step::Met);
    talk.say(&hints(&servers.relay));
    let (mut ways, mut offer) = (None, None);
    let until = Instant::now() + PROGRAM;
    // The ways come first with all programs that I know, but nobody says they have to.
    let mut asked: Option<bool> = None;
    loop {
        match talk.next(asked.is_none().then_some(until))? {
            Event::Said(v) if v["error"].is_string() => return Err(refusal(&v)),
            Event::Said(v) => {
                if v["transit"].is_object() {
                    ways = Some(v["transit"].clone());
                }
                if v["offer"].is_object() && asked.is_none() {
                    let o = Offer::read(&v["offer"])?;
                    offer = Some(o.clone());
                    asked = Some(false);
                    tell(Step::Offer(o, Yes(talk.post())));
                }
            }
            Event::Answer(false) => {
                talk.say(&json!({ "error": "transfer rejected" }));
                return Ok(None);
            }
            Event::Answer(true) => asked = Some(true),
            Event::Time => return Err(Why::Lost),
            _ => {}
        }
        if asked == Some(true) && ways.is_some() {
            break;
        }
    }
    let offer = offer.ok_or(Why::Strange)?;
    let save = |e| Why::save(&e);
    if !folder.is_dir() {
        return Err(Why::NoFolder);
    }
    // A folder lies there twice for a moment, as the zip file and unpacked.
    place::room(folder, if offer.files.is_some() { offer.line.saturating_add(offer.bytes) } else { offer.line })?;
    let (part, mut file) = unfinished.file(folder).map_err(save)?;
    // Takes the space now, so that nobody else does in the meantime.
    file.set_len(offer.line).map_err(save)?;

    talk.say(&json!({ "answer": { "file_ack": "ok" } }));
    let mut link = look(talk, servers, ways.unwrap_or_default(), Role::Receiver, stop)?;
    link.patience(SILENCE);
    let (mut got, mut sum) = (0u64, Sha256::new());
    while got < offer.line {
        let piece = match link.read() {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(Why::Damaged),
            Err(_) => return Err(broken(talk, stop)),
        };
        got += piece.len() as u64;
        if got > offer.line {
            return Err(Why::Damaged);
        }
        sum.update(&piece);
        file.write_all(&piece).map_err(save)?;
        tell(Step::Moved(got, offer.line));
    }
    tell(Step::Last);
    let at = match offer.files {
        None => {
            file.sync_all().map_err(save)?;
            drop(file);
            place::mark(part.path());
            if stop.is() {
                return Err(Why::Stopped);
            }
            part.finish(&offer.name).map_err(save)?
        }
        Some(files) => {
            let into = unfinished.folder(folder).map_err(save)?;
            zip::unpack(&mut file, into.path(), Limit::announced(offer.bytes, files), stop)?;
            drop((file, part));
            into.finish(&offer.name).map_err(save)?
        }
    };
    // Only now, because the other side may delete its own after this. If it does not get there, ours is still good.
    let _ = link.send(json!({ "ack": "ok", "sha256": hex(&sum.finalize()) }).to_string().as_bytes());
    Ok(Some(at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Mailbox, Relay};
    use crate::lock;
    use crate::place::tests::{names, Scratch};
    use std::fs;
    use std::net::TcpListener;
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Arc, Mutex};
    use std::thread::{spawn, JoinHandle};

    struct World {
        mailbox: Arc<Mailbox>,
        relay: Arc<Relay>,
        servers: Servers,
        s: Scratch,
        to: PathBuf,
        list: Unfinished,
    }
    impl World {
        fn new() -> World {
            let (mailbox, relay, s) = (Mailbox::new(), Relay::new(), Scratch::new());
            let to = s.0.join("to");
            fs::create_dir(&to).unwrap();
            let servers = Servers::new(&mailbox.url, &format!("127.0.0.1:{}", relay.port)).unwrap();
            World { list: Unfinished::new(s.0.join("list")), mailbox, relay, servers, to, s }
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.s.0.join(name);
            fs::write(&p, bytes).unwrap();
            p
        }
        fn send(&self, paths: &[PathBuf]) -> Side<()> {
            let (parcel, servers) = (Parcel::of(paths, &Stop::default()).unwrap(), self.servers.clone());
            Side::start(move |stop, tell| send(&parcel, &servers, stop, tell))
        }
        fn receive(&self, code: &str) -> Side<Option<PathBuf>> {
            let (code, to, list, servers) = (code.to_string(), self.to.clone(), self.list.clone(), self.servers.clone());
            Side::start(move |stop, tell| receive(&code, &to, &list, &servers, stop, tell))
        }
        /// Nothing half may be left, neither here nor on the servers.
        fn clean(&self) {
            assert_eq!(names(&self.to), Vec::<String>::new());
            assert_eq!(self.mailbox.taken(), 0);
        }
    }
    struct Side<T> {
        stop: Stop,
        steps: Receiver<Step>,
        end: JoinHandle<Result<T, Why>>,
        moved: Arc<Mutex<Vec<(u64, u64)>>>,
    }
    impl<T: Send + 'static> Side<T> {
        fn start(run: impl FnOnce(&Stop, Tell) -> Result<T, Why> + Send + 'static) -> Side<T> {
            let (stop, (tell, steps), moved) = (Stop::default(), channel(), Arc::new(Mutex::new(vec![])));
            let (own, seen) = (stop.clone(), moved.clone());
            let end = spawn(move || {
                run(&own, &|s| {
                    if let Step::Moved(n, all) = s {
                        lock(&seen).push((n, all));
                    }
                    let _ = tell.send(s);
                })
            });
            Side { stop, steps, end, moved }
        }
        fn until<R>(&self, want: impl Fn(Step) -> Option<R>) -> R {
            loop {
                if let Some(r) = want(self.steps.recv_timeout(Duration::from_secs(20)).expect("it did not get that far")) {
                    return r;
                }
            }
        }
        fn code(&self) -> String {
            self.until(|s| if let Step::Code(c) = s { Some(c) } else { None })
        }
        fn offer(&self) -> (Offer, Yes) {
            self.until(|s| if let Step::Offer(o, y) = s { Some((o, y)) } else { None })
        }
        fn moving(&self) {
            self.until(|s| matches!(s, Step::Moved(..)).then_some(()))
        }
        fn ends(self) -> Result<T, Why> {
            let t = Instant::now();
            while !self.end.is_finished() {
                assert!(t.elapsed() < Duration::from_secs(30), "it does not end");
                std::thread::sleep(Duration::from_millis(5));
            }
            self.end.join().unwrap()
        }
    }

    fn whole(paths: impl Fn(&World) -> Vec<PathBuf>, before: impl Fn(&World)) -> (World, Offer, PathBuf) {
        let w = World::new();
        before(&w);
        let a = w.send(&paths(&w));
        let b = w.receive(&a.code());
        let (offer, yes) = b.offer();
        assert_eq!(names(&w.to), Vec::<String>::new(), "nothing before a yes");
        yes.say(true);
        let moved = b.moved.clone();
        let at = b.ends().unwrap().unwrap();
        a.ends().unwrap();
        assert!(lock(&moved).last().is_none_or(|(n, all)| n == all && *all == offer.line));
        assert_eq!((w.mailbox.moods(), w.mailbox.taken()), (vec!["happy".to_string(); 2], 0));
        (w, offer, at)
    }
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 1u32;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn a_file_goes_over_whole() {
        let bytes = noise(1_000_001);
        let (w, offer, at) = whole(|w| vec![w.file("a picture.png", &bytes)], |_| ());
        assert_eq!((offer.name.as_str(), offer.bytes, offer.files), ("a picture.png", 1_000_001, None));
        assert_eq!(at, w.to.join("a picture.png"));
        assert!(fs::read(&at).unwrap() == bytes);
        assert_eq!(names(&w.to), ["a picture.png"]);
        assert!(fs::read_to_string(format!("{}:Zone.Identifier", at.display())).unwrap().contains("ZoneId=3"));
        // Neither server sees anything of it.
        let seen = lock(&w.relay.seen).clone();
        assert!(seen.len() > 1_000_000 && !seen.windows(16).any(|x| x == &bytes[500..516]));
        let said = w.mailbox.said();
        assert!(!said.contains("picture") && !said.contains(&hex(b"picture")));
    }
    #[test]
    fn an_empty_file_goes_over() {
        let (_w, offer, at) = whole(|w| vec![w.file("empty.txt", b"")], |_| ());
        assert_eq!((offer.bytes, fs::read(at).unwrap().len()), (0, 0));
    }
    #[test]
    fn a_folder_and_several_files_go_over() {
        let bytes = noise(300_000);
        let folder = |w: &World| {
            let d = w.s.0.join("trip");
            fs::create_dir_all(d.join("day 1")).unwrap();
            fs::write(d.join("notes.txt"), "notes").unwrap();
            fs::write(d.join("day 1").join("a.bin"), &bytes).unwrap();
            d
        };
        // One of this name is there already.
        let (w, offer, at) = whole(|w| vec![folder(w)], |w| fs::create_dir(w.to.join("trip")).map(|()| fs::remove_dir(w.to.join("trip")).unwrap()).unwrap());
        assert_eq!((offer.name.as_str(), offer.bytes, offer.files), ("trip", 300_005, Some(2)));
        assert!(fs::read(at.join("day 1").join("a.bin")).unwrap() == bytes);
        assert_eq!(names(&w.to), ["trip"]);
        let (w, offer, at) = whole(|w| vec![w.file("a.txt", b"one"), folder(w)], |_| ());
        assert_eq!((offer.name.as_str(), names(&at)), ("2 items", vec!["a.txt".to_string(), "trip".into()]));
        assert_eq!(names(&w.to), ["2 items"]);
    }
    #[test]
    fn a_muddled_mailbox_does_not_matter() {
        whole(|w| vec![w.file("a.txt", b"one")], |w| w.mailbox.muddled.store(true, SeqCst));
    }
    #[test]
    fn a_wrong_code_ends_it_for_both() {
        let w = World::new();
        let a = w.send(&[w.file("a.txt", b"one")]);
        let code = a.code();
        let b = w.receive(&format!("{}-not-this", code::plate_of(&code)));
        assert_eq!(b.ends(), Err(Why::WrongCode));
        assert_eq!(a.ends(), Err(Why::Guessed));
        assert_eq!(w.mailbox.moods(), ["scary", "scary"]);
        w.clean();
        // And the right one is worth nothing any more.
        let c = w.receive(&code);
        c.stop.stop();
        assert!(c.ends().is_err());
    }
    #[test]
    fn a_code_serves_only_two() {
        let w = World::new();
        let stop = Stop::default();
        let soon = || Some(Instant::now() + Duration::from_millis(500));
        let mut one = Talk::new(&w.mailbox.url, Some("77-x-y"), &stop);
        assert!(matches!(one.next(soon()), Ok(Event::Time)));
        let mut two = Talk::new(&w.mailbox.url, Some("77-x-y"), &stop);
        assert!(matches!(two.next(soon()), Ok(Event::Time)));
        assert_eq!(w.receive("77-x-y").ends(), Err(Why::Used));
    }
    #[test]
    fn a_no_is_told_and_leaves_nothing() {
        let w = World::new();
        let a = w.send(&[w.file("a.txt", b"one")]);
        let b = w.receive(&a.code());
        b.offer().1.say(false);
        assert_eq!((b.ends(), a.ends()), (Ok(None), Err(Why::Refused)));
        w.clean();
    }
    #[test]
    fn either_side_can_stop_at_every_step() {
        // Before anybody else is there.
        let w = World::new();
        let a = w.send(&[w.file("a.txt", b"one")]);
        a.code();
        a.stop.stop();
        assert_eq!(a.ends(), Err(Why::Stopped));
        let b = w.receive("55-made-up");
        while w.mailbox.taken() == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        b.stop.stop();
        assert_eq!(b.ends(), Err(Why::Stopped));
        assert_eq!(w.mailbox.moods(), ["lonely", "lonely"]);
        w.clean();

        // While one is asked, and in the middle of it.
        for moving in [false, true] {
            for sender in [true, false] {
                let w = World::new();
                w.relay.slow.store(5, SeqCst);
                let a = w.send(&[w.file("a.bin", &noise(20_000_000))]);
                let b = w.receive(&a.code());
                let (_, yes) = b.offer();
                if moving {
                    yes.say(true);
                    b.moving();
                }
                let (mine, theirs) = if sender {
                    a.stop.stop();
                    (a.ends(), b.ends().map(drop))
                } else {
                    b.stop.stop();
                    (b.ends().map(drop), a.ends())
                };
                assert_eq!((mine, theirs), (Err(Why::Stopped), Err(Why::Theirs(None))), "moving {moving}, sender {sender}");
                w.clean();
            }
        }
    }
    #[test]
    fn either_side_can_stop_while_they_look_for_each_other() {
        for sender in [true, false] {
            let w = World::new();
            w.relay.deaf.store(true, SeqCst);
            let a = w.send(&[w.file("a.txt", b"one")]);
            let b = w.receive(&a.code());
            b.offer().1.say(true);
            std::thread::sleep(Duration::from_millis(300));
            assert!(!a.end.is_finished() && !b.end.is_finished());
            let (mine, theirs) = if sender {
                a.stop.stop();
                (a.ends(), b.ends().map(drop))
            } else {
                b.stop.stop();
                (b.ends().map(drop), a.ends())
            };
            assert_eq!((mine, theirs), (Err(Why::Stopped), Err(Why::Theirs(None))), "sender {sender}");
            w.clean();
        }
    }
    /// All is over there, but the receipt does not come.
    #[test]
    fn a_sender_that_waits_for_the_receipt_can_stop_or_is_left() {
        for stops in [true, false] {
            let w = World::new();
            let a = w.send(&[w.file("a.txt", b"one")]);
            let stop = Stop::default();
            let mut t = Talk::new(&w.mailbox.url, Some(&a.code()), &stop);
            let ways = loop {
                match t.next(None).unwrap() {
                    Event::Met => t.say(&hints(&w.servers.relay)),
                    Event::Said(v) if v["transit"].is_object() => break v["transit"].clone(),
                    _ => {}
                }
            };
            t.say(&json!({ "answer": { "file_ack": "ok" } }));
            let mut l = join(&w.servers.relay, &ways, &t.transit().unwrap(), Role::Receiver, &stop).unwrap();
            assert_eq!(l.read().unwrap(), b"one");
            a.until(|s| matches!(s, Step::Last).then_some(()));
            if stops {
                a.stop.stop();
                assert_eq!(a.ends(), Err(Why::Stopped));
            } else {
                drop(l);
                assert_eq!(a.ends(), Err(Why::Lost));
            }
        }
    }
    #[test]
    fn a_line_that_breaks_is_told_and_leaves_nothing() {
        let w = World::new();
        w.relay.cut_after.store(500_000, SeqCst);
        let a = w.send(&[w.file("a.bin", &noise(5_000_000))]);
        let b = w.receive(&a.code());
        b.offer().1.say(true);
        assert_eq!((b.ends(), a.ends()), (Err(Why::Lost), Err(Why::Lost)));
        w.clean();
    }
    #[test]
    fn a_changed_byte_is_noticed_and_leaves_nothing() {
        let w = World::new();
        w.relay.spoil_at.store(500_000, SeqCst);
        let a = w.send(&[w.file("a.bin", &noise(5_000_000))]);
        let b = w.receive(&a.code());
        b.offer().1.say(true);
        assert_eq!(b.ends(), Err(Why::Damaged));
        assert_eq!(a.ends(), Err(Why::Theirs(Some("what arrived is damaged".into()))));
        w.clean();
    }
    #[test]
    fn a_lost_mailbox_is_found_again() {
        let w = World::new();
        let a = w.send(&[w.file("a.txt", b"one")]);
        let code = a.code();
        w.mailbox.shut.store(true, SeqCst);
        w.mailbox.cut();
        std::thread::sleep(Duration::from_millis(1300));
        w.mailbox.shut.store(false, SeqCst);
        let b = w.receive(&code);
        let (_, yes) = b.offer();
        // And once more, while the person thinks.
        w.mailbox.cut();
        yes.say(true);
        assert_eq!(b.ends().unwrap().unwrap(), w.to.join("a.txt"));
        a.ends().unwrap();
        assert_eq!(names(&w.to), ["a.txt"]);
    }
    #[test]
    fn servers_that_do_not_help_say_so() {
        let w = World::new();
        let file = w.file("a.txt", b"one");
        w.mailbox.shut.store(true, SeqCst);
        assert_eq!(w.send(std::slice::from_ref(&file)).ends(), Err(Why::NoServer));
        w.mailbox.shut.store(false, SeqCst);
        *lock(&w.mailbox.welcome) = json!({ "error": "closed for\nrepairs" });
        assert_eq!(w.send(std::slice::from_ref(&file)).ends(), Err(Why::Server("closed for repairs".into())));
        *lock(&w.mailbox.welcome) = json!({ "permission-required": { "hashcash": { "bits": 20 } } });
        assert!(matches!(w.send(std::slice::from_ref(&file)).ends(), Err(Why::Server(_))));
        *lock(&w.mailbox.welcome) = json!({});
        // The relay is gone, and there is no other way.
        let mut w = w;
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        w.servers.relay.1 = port;
        let a = w.send(&[file]);
        let b = w.receive(&a.code());
        b.offer().1.say(true);
        let (a, b) = (a.ends(), b.ends());
        for r in [a, b.map(drop)] {
            assert!(matches!(&r, Err(Why::NoLine) | Err(Why::Theirs(Some(_)))), "{r:?}");
        }
        w.clean();
    }

    /// The other side as somebody would write it who means harm. It knows the code.
    fn wicked(offer: Value) -> (World, Side<Option<PathBuf>>, Talk) {
        let w = World::new();
        let stop = Stop::default();
        let mut t = Talk::new(&w.mailbox.url, Some("9-made-up"), &stop);
        let b = w.receive("9-made-up");
        while !matches!(t.next(None).unwrap(), Event::Met) {}
        t.say(&hints(&w.servers.relay));
        t.say(&json!({ "offer": offer }));
        (w, b, t)
    }
    #[test]
    fn wicked_offers_do_no_harm() {
        let (w, b, _t) = wicked(json!({ "file": { "filename": "..\\..\\Start\u{202e}\\evil.bat:x", "filesize": 3 } }));
        assert_eq!(b.offer().0.name, "evil.bat_x");
        b.stop.stop();
        assert_eq!(b.ends(), Err(Why::Stopped));
        w.clean();
        // Larger than any disk: refused before anything is written.
        let (w, b, _t) = wicked(json!({ "file": { "filename": "a", "filesize": u64::MAX } }));
        b.offer().1.say(true);
        assert_eq!(b.ends(), Err(Why::Full));
        w.clean();
        for (bad, why) in [
            (json!({ "message": "hello" }), Why::NoFile),
            (json!({ "file": { "filename": "a", "filesize": -1 } }), Why::Strange),
            (json!({ "file": { "filesize": 1 } }), Why::Strange),
            (json!({ "directory": { "mode": "tarball", "dirname": "a", "zipsize": 1, "numbytes": 1, "numfiles": 1 } }), Why::Strange),
            // It would take 3 GB of the disk, and the person would have seen 3 bytes.
            (json!({ "directory": { "mode": "zipfile/deflated", "dirname": "a", "zipsize": 3_000_000_000u64, "numbytes": 3, "numfiles": 1 } }), Why::Strange),
        ] {
            let (w, b, _t) = wicked(bad);
            assert_eq!(b.ends(), Err(why));
            w.clean();
        }
    }
    #[test]
    fn a_wicked_zip_file_leaves_nothing() {
        use crate::zip::tests::{made, odd};
        let zip = made(&[odd("good.txt", b"x"), odd("../evil.txt", b"x")]);
        let (w, b, mut t) = wicked(json!({ "directory": { "mode": "zipfile/deflated", "dirname": "a", "zipsize": zip.len(), "numbytes": 2, "numfiles": 2 } }));
        b.offer().1.say(true);
        let ways = loop {
            if let Event::Said(v) = t.next(None).unwrap() {
                if v["transit"].is_object() {
                    break v["transit"].clone();
                }
            }
        };
        let mut l = join(&w.servers.relay, &ways, &t.transit().unwrap(), Role::Sender, &Stop::default()).unwrap();
        l.send(&zip).unwrap();
        assert_eq!(b.ends(), Err(Why::Damaged));
        w.clean();
        assert!(!w.s.0.join("evil.txt").exists());
    }
    #[test]
    fn a_folder_that_is_gone_or_closed_is_told_to_both() {
        let mut w = World::new();
        let a = w.send(&[w.file("a.txt", b"one")]);
        w.to = w.s.0.join("not there");
        let b = w.receive(&a.code());
        b.offer().1.say(true);
        assert_eq!((b.ends(), a.ends()), (Err(Why::NoFolder), Err(Why::Theirs(Some("it could not be saved".into())))));
    }
    /// The other computer listens, so both need no relay.
    #[test]
    fn a_straight_way_comes_before_the_relay() {
        let w = World::new();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let key = crate::keys::Key([3; 32]);
        let ways = json!({ "hints-v1": [{ "type": "direct-tcp-v1", "hostname": "127.0.0.1", "port": l.local_addr().unwrap().port() }] });
        let (relay, k) = (w.servers.relay.clone(), key.clone());
        let other = spawn(move || join(&relay, &json!({}), &k, Role::Receiver, &Stop::default()).map(drop));
        // It is served by somebody who knows the key, only later than the relay.
        let k = key.clone();
        let late = spawn(move || {
            use std::io::Read;
            let (mut s, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_millis(300));
            let t = |p: &str| hex(&k.derive(p.as_bytes()).0);
            s.write_all(format!("transit receiver {} ready\n\n", t("transit_receiver")).as_bytes()).unwrap();
            let want = format!("transit sender {} ready\n\ngo\n", t("transit_sender"));
            let mut got = vec![0; want.len()];
            s.read_exact(&mut got).unwrap();
            assert_eq!(got, want.as_bytes());
        });
        let _link = join(&w.servers.relay, &ways, &key, Role::Sender, &Stop::default()).unwrap();
        late.join().unwrap();
        // The one at the relay was left.
        assert_eq!(other.join().unwrap(), Err(Why::NoLine));
    }
}
