//! Finds the phone and stays with it. One thread connects and listens, one looks after what is due; both sleep otherwise.

use crate::alarm::Alarm;
use crate::clip::{Board, Clip, Memory};
use crate::desk::{Answer, At, Desk, Fate, Out, Tell};
use crate::keep::{self, Identity, Kept, Paired};
use crate::pair::{resolve, Found};
use crate::record::{Record, Side};
use crate::talk::{Line, Say, What, VERSION};
use crate::tls::{Fail, Wire};
use crate::when::{now, SECOND};
use crate::{lock, show};
use mantel_protocol::{names, Hub};
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long until the next try, one after the other. The last one stays. The phone cannot call us, because Windows would ask the
/// person about its firewall; so this is also how late it is noticed at worst when the phone comes home.
const WAITS: [u64; 9] = [1, 2, 5, 10, 20, 40, 80, 160, 300];
const ADDRESSES: usize = 8;

pub struct Inner {
    pub kept: Kept,
    pub desk: Desk,
    wire: Option<Arc<Wire>>,
    tries: usize,
    /// Try now, whatever the waits say.
    hurry: bool,
    /// When the phone was last there.
    pub last: Option<u64>,
    /// Why it is not, if that is more than being away.
    pub trouble: Option<Fail>,
    /// Gmail comes from the Google module.
    pub no_gmail: bool,
}

pub struct Engine {
    folder: PathBuf,
    inner: Mutex<Inner>,
    record: Mutex<Record>,
    pub hub: Hub,
    link: Alarm,
    clock: Alarm,
    start: Instant,
    /// What the phone calls us.
    name: String,
    board: Box<dyn Board>,
}

impl Engine {
    /// With a clipboard of its own, so that no test ever reaches that of the person.
    pub fn open(folder: PathBuf, name: String) -> io::Result<Engine> {
        Self::with_board(folder, name, Box::new(Memory::default()))
    }
    pub fn with_board(folder: PathBuf, name: String, board: Box<dyn Board>) -> io::Result<Engine> {
        let kept = keep::open(&folder)?;
        let record = Record::open(&folder);
        let desk = Desk::new(record.seen());
        let inner = Inner { kept, desk, wire: None, tries: 0, hurry: false, last: None, trouble: None, no_gmail: false };
        let e = Engine { folder, inner: Mutex::new(inner), record: Mutex::new(record), hub: Hub::new(), link: Alarm::new()?, clock: Alarm::new()?, start: Instant::now(), name, board };
        lock(&e.record).add(Side::Pc, [Line { n: 0, at: now(), what: What::Start, ms: None, state: None, trial: false }]);
        e.show(&lock(&e.inner));
        Ok(e)
    }
    fn at(&self) -> At {
        At { clock: now(), run: self.start.elapsed().as_millis() as u64 }
    }
    fn show(&self, s: &Inner) {
        if let Ok(v) = serde_json::to_value(show::items(s, now())) {
            // What is too large is not taken, and what was there before stays. The limits in `show` are far below.
            let _ = self.hub.set(&names::topic(crate::ID, names::ITEMS), v);
        }
    }
    pub fn with<T>(&self, f: impl FnOnce(&Inner) -> T) -> T {
        f(&lock(&self.inner))
    }
    /// Changes something and shows it. For tests.
    #[doc(hidden)]
    pub fn change(&self, f: impl FnOnce(&mut Inner)) {
        let mut s = lock(&self.inner);
        f(&mut s);
        self.show(&s);
    }
    pub fn identity(&self) -> (Identity, String) {
        (lock(&self.inner).kept.identity.clone(), self.name.clone())
    }

    /// Something happens at the desk, and what follows from it is done.
    fn act(&self, f: impl FnOnce(&mut Desk, At) -> Vec<Out>) {
        let mut s = lock(&self.inner);
        let mut todo = VecDeque::from(f(&mut s.desk, self.at()));
        while let Some(out) = todo.pop_front() {
            match out {
                Out::Copy { n, text, secret } => {
                    let clip = Clip { text, secret };
                    let ok = self.board.write(&clip);
                    todo.extend(s.desk.copied(n, ok, clip.about(), self.at()));
                }
                Out::Say(what) => {
                    if let Some(w) = &s.wire {
                        // If it fails the line is closed, and whoever listens to it hears that.
                        let _ = w.say(&what);
                    }
                }
                Out::Note(line) => lock(&self.record).add(Side::Pc, [line]),
                Out::Heard(lines) => lock(&self.record).add(Side::Phone, lines),
                Out::Known { name, addresses } => self.known(&mut s, name, addresses),
                Out::Close => s.wire.iter().for_each(|w| w.close()),
                Out::Forgotten => self.drop_phone(&mut s),
            }
        }
        self.show(&s);
        drop(s);
        self.clock.ring();
    }

    /// The phone knows best where it can be found next time.
    fn known(&self, s: &mut Inner, name: String, addresses: Vec<String>) {
        let Some(p) = &mut s.kept.phone else { return };
        let before = p.clone();
        p.name = name.chars().filter(|c| !c.is_control()).take(60).collect();
        let mut all: Vec<String> = p.addresses.iter().take(1).cloned().collect();
        let told = addresses.into_iter().filter(|a| a.parse::<std::net::SocketAddr>().is_ok());
        for a in told.chain(p.addresses.iter().skip(1).cloned()) {
            if !all.contains(&a) {
                all.push(a);
            }
        }
        all.truncate(ADDRESSES);
        p.addresses = all;
        if before != *p {
            // If it cannot be written, it is found out again the next time.
            let _ = keep::write(&self.folder, &s.kept);
        }
    }

    fn drop_phone(&self, s: &mut Inner) {
        s.kept.phone = None;
        s.trouble = None;
        s.wire.iter().for_each(|w| w.close());
        let at = self.at();
        // The link has ended for the record, but nothing is said about it to a phone that is not ours any more.
        for out in s.desk.down(at) {
            if let Out::Note(l) = out {
                lock(&self.record).add(Side::Pc, [l]);
            }
        }
        s.desk.give_up(at);
        let _ = keep::write(&self.folder, &s.kept);
    }

    pub fn paired(&self, found: Found) -> io::Result<()> {
        let mut s = lock(&self.inner);
        self.drop_phone(&mut s);
        s.kept.phone = Some(Paired { print: found.print, name: found.name, addresses: vec![found.address] });
        let done = keep::write(&self.folder, &s.kept);
        self.show(&s);
        drop(s);
        self.now();
        done
    }
    pub fn forget(&self) {
        let mut s = lock(&self.inner);
        if let Some(w) = &s.wire {
            let _ = w.say(&Say::Forget);
        }
        self.drop_phone(&mut s);
        self.show(&s);
    }
    pub fn hide(&self, id: &str, answer: Answer) {
        self.act(|d, at| d.hide(id, at, answer));
    }
    pub fn answer(&self, id: &str, act: &str, text: Option<String>, tell: Tell) {
        // One of our own has a single button.
        if let Some(text) = self.with(|s| s.desk.unsent(id)) {
            let done = self.board.write(&Clip { text, secret: false });
            return tell(if done { Fate::Done } else { Fate::Not("Another program is using the clipboard.") });
        }
        let Ok(once) = keep::random::<12>() else { return tell(Fate::Not("Windows gives no random numbers.")) };
        self.act(|d, at| d.answer(id, act, text, keep::hex(&once), at, tell));
    }
    pub fn ring(&self, on: bool, answer: Answer) {
        self.act(|d, at| d.ring(on, at, answer));
    }
    /// Gives the phone what is copied here. Only when the person asks for it.
    pub fn send_clip(&self, answer: Answer) {
        let Some(clip) = self.board.read() else { return answer(Err("No text is copied.")) };
        self.act(|d, at| d.give(clip.text, clip.secret, at, answer));
    }
    /// Like `send_clip`, with a text of the test.
    #[doc(hidden)]
    pub fn give_text(&self, text: &str, answer: Answer) {
        self.act(|d, at| d.give(text.into(), false, at, answer));
    }
    /// Told once what the phone has noted is here, or could not be had.
    pub fn fresh(&self, answer: Answer) {
        self.act(|d, at| d.ask_record(at, answer));
    }
    pub fn report(&self, hours: Option<u64>) -> String {
        crate::record::report(lock(&self.record).entries(), now(), hours)
    }
    pub fn test(&self, on: bool) {
        self.act(|d, at| {
            if on {
                return d.start_test(at);
            }
            d.test = None;
            Vec::new()
        });
    }
    pub fn no_gmail(&self, on: bool) {
        let mut s = lock(&self.inner);
        s.no_gmail = on;
        self.show(&s);
    }
    /// Another network, or somebody looks: try at once, or ask whether the phone is still there.
    pub fn now(&self) {
        self.act(|d, at| d.check(at));
        lock(&self.inner).hurry = true;
        self.link.ring();
    }

    /// The thread for what is due.
    pub fn look_after(&self) -> ! {
        loop {
            let due = lock(&self.inner).desk.due();
            self.clock.sleep(due);
            if due.is_some_and(|d| d <= now()) {
                self.act(|d, at| d.tick(at));
            }
        }
    }

    /// The thread for the line.
    pub fn stay(&self) -> ! {
        loop {
            let (us, phone) = self.with(|s| (s.kept.identity.clone(), s.kept.phone.clone()));
            let Some(phone) = phone else {
                self.link.sleep(None);
                continue;
            };
            lock(&self.inner).hurry = false;
            let start = now();
            let was = self.talk(&us, &phone);
            let mut s = lock(&self.inner);
            s.trouble = was.err().filter(|f| matches!(f, Fail::Stranger | Fail::Refused));
            if was.is_ok() {
                s.last = Some(now());
                // One that breaks right away each time is not tried every second.
                if now().saturating_sub(start) > 30 * SECOND {
                    s.tries = 0;
                }
            }
            if s.trouble.is_some() {
                // It will not think otherwise in a second.
                s.tries = WAITS.len() - 1;
            }
            self.show(&s);
            let until = now() + WAITS[s.tries.min(WAITS.len() - 1)] * SECOND;
            s.tries += 1;
            drop(s);
            while now() < until && !lock(&self.inner).hurry {
                self.link.sleep(Some(until));
            }
            let mut s = lock(&self.inner);
            if s.hurry {
                s.tries = 0;
            }
        }
    }

    /// One conversation, from the first word to the last. Fails if there was none.
    fn talk(&self, us: &Identity, phone: &Paired) -> Result<(), Fail> {
        let mut fail = Fail::Away;
        let (wire, address) = 'found: {
            for address in &phone.addresses {
                for at in resolve(address) {
                    match Wire::open(at, Duration::from_secs(4), us, Some(&phone.print)) {
                        Ok(w) => break 'found (Arc::new(w), address.clone()),
                        // Somebody else may have got an old address of the phone. What the right one says counts more.
                        Err(Fail::Refused) => fail = Fail::Refused,
                        Err(Fail::Stranger) if fail != Fail::Refused => fail = Fail::Stranger,
                        Err(_) => {}
                    }
                }
            }
            return Err(fail);
        };
        wire.patience(Some(Duration::from_secs(20)));
        wire.say(&self.with(|s| s.desk.hello(&self.name)))?;
        let first = match wire.hear()? {
            first @ Say::Hello { version: VERSION, .. } => first,
            _ => return Err(Fail::Refused),
        };
        wire.patience(None);
        {
            let mut s = lock(&self.inner);
            // Forgotten or paired anew meanwhile.
            let Some(p) = s.kept.phone.as_mut().filter(|p| p.print == phone.print) else { return Err(Fail::Away) };
            if let Some(i) = p.addresses.iter().position(|a| *a == address) {
                p.addresses[..=i].rotate_right(1);
            }
            s.trouble = None;
            s.wire = Some(wire.clone());
        }
        let mut next = Ok(first);
        while let Ok(say) = next {
            self.act(|d, at| d.hear(say, at));
            next = wire.hear();
        }
        lock(&self.inner).wire.take_if(|w| Arc::ptr_eq(w, &wire));
        self.act(|d, at| d.down(at));
        Ok(())
    }
}
