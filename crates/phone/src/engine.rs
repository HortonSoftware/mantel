//! Finds the phone and stays with it. One thread connects and listens, one looks after what is due; both sleep otherwise. Whatever may
//! take longer has a thread for as long as it takes, and what the phone sees of the PC is only listened to while it looks.

use crate::alarm::Alarm;
use crate::clip::{Board, Clip, Memory};
use crate::desk::{Answer, At, Desk, Fate, Out, Tell};
use crate::keep::{self, Identity, Kept, Paired};
use crate::land::{self, Unfinished};
use crate::lanes::{self, Lanes, PICTURES};
use crate::pair::{resolve, Found};
use crate::parcels::{not, End, Parcel, Way};
use crate::pc::{order, Order, TOPICS};
use crate::play::{self, Player, Press};
use crate::power::{self, Power};
use crate::record::{Record, Side};
use crate::saved::{went, Saved};
use crate::talk::{Line, Say, What, Why, FILES, LINE_UP, MAX_FILE, VERSION};
use crate::tls::{Fail, Wire};
use crate::when::{now, SECOND};
use crate::{lock, show};
use mantel_protocol::files::File;
use mantel_protocol::{json, names, Call, Hub, Outcome, Value};
use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// How long until the next try, one after the other. The last one stays. The phone cannot call us, because Windows would ask the
/// person about its firewall; so this is also how late it is noticed at worst when the phone comes home.
const WAITS: [u64; 9] = [1, 2, 5, 10, 20, 40, 80, 160, 300];
const ADDRESSES: usize = 8;
/// So long after its answer the PC goes to sleep, so that the phone still hears it.
const SOON: Duration = Duration::from_secs(1);

/// The other modules, through Core.
pub trait Core: Send + Sync {
    fn call(&self, call: Call, done: Box<dyn FnOnce(Outcome) + Send>);
    /// What they say goes to [`Engine::topic`].
    fn listen(&self, topics: &[&str], on: bool);
}

/// What reaches into the PC. Tests have made-up ones, so that nothing of the person is ever touched.
pub struct Tools {
    pub board: Box<dyn Board>,
    /// The folder for what comes from the phone.
    pub downloads: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    pub player: Box<dyn Player>,
    pub power: Box<dyn Power>,
}
impl Tools {
    pub fn windows() -> Tools {
        Tools { board: Box::new(crate::clip::Windows), downloads: Box::new(land::downloads), player: Box::new(play::Windows::default()), power: Box::new(power::Windows) }
    }
    /// Everything stays in this folder.
    pub fn made_up(folder: &Path) -> Tools {
        let to = folder.join("downloads");
        let downloads = move || std::fs::create_dir_all(&to).ok().map(|()| to.clone());
        Tools { board: Box::new(Memory::default()), downloads: Box::new(downloads), player: Box::new(play::Nothing), power: Box::new(power::Nothing) }
    }
}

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

/// The topic for other modules: `{"files":true}` while the phone is there and can take files.
pub const READY: &str = "ready";

/// A file for the phone.
fn parcel(path: &Path) -> Result<Parcel, Why> {
    let size = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m.len(),
        Ok(_) => return Err(Why::Failed),
        Err(_) => return Err(Why::Gone),
    };
    if size > MAX_FILE {
        return Err(Why::Large);
    }
    let name = land::name(&path.file_name().unwrap_or_default().to_string_lossy());
    let id = keep::hex(&keep::random::<12>().map_err(|_| Why::Failed)?);
    Ok(Parcel { id, mime: land::mime(&name).into(), name, size: Some(size), path: path.into(), n: None })
}
/// What somebody wants to send. All of it, or nothing and the reason.
fn look_at(paths: &[PathBuf]) -> Result<Vec<Parcel>, &'static str> {
    if paths.is_empty() || paths.len() > LINE_UP {
        return Err("From 1 to 200 files can be sent at once.");
    }
    let one = |p: &PathBuf| {
        // A device is absolute, too.
        if !p.is_absolute() || p.as_os_str().to_string_lossy().starts_with(r"\\.\") {
            return Err("Only a file with its full path can be sent.");
        }
        if p.is_dir() {
            return Err("Folders cannot be sent.");
        }
        parcel(p).map_err(|why| match why {
            Why::Gone => "The file is not there any more.",
            Why::Large => "Files over 20 GB cannot be sent.",
            _ => "The file cannot be sent.",
        })
    };
    paths.iter().map(one).collect()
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
    tools: Tools,
    /// This PC can be put to sleep.
    sleeps: bool,
    core: OnceLock<Arc<dyn Core>>,
    /// For threads of its own.
    me: OnceLock<Weak<Engine>>,
    /// What is listened to now: see [`crate::remote::Remote::wanted`].
    heeds: Mutex<(Option<u64>, Option<u64>)>,
    saved: Saved,
    pub lanes: Lanes,
    unfinished: Unfinished,
}

impl Engine {
    /// With nothing of the person, for tests.
    pub fn open(folder: PathBuf, name: String) -> io::Result<Engine> {
        let tools = Tools::made_up(&folder);
        Self::with_tools(folder, name, tools)
    }
    pub fn with_tools(folder: PathBuf, name: String, tools: Tools) -> io::Result<Engine> {
        let kept = keep::open(&folder)?;
        let record = Record::open(&folder);
        let desk = Desk::new(record.seen());
        let inner = Inner { kept, desk, wire: None, tries: 0, hurry: false, last: None, trouble: None, no_gmail: false };
        let unfinished = Unfinished::new(folder.join("unfinished.txt"));
        unfinished.clear();
        let e = Engine {
            folder,
            inner: Mutex::new(inner),
            record: Mutex::new(record),
            hub: Hub::new(),
            link: Alarm::new()?,
            clock: Alarm::new()?,
            start: Instant::now(),
            name,
            sleeps: tools.power.sleeps(),
            tools,
            core: OnceLock::new(),
            me: OnceLock::new(),
            heeds: Mutex::default(),
            saved: Saved::default(),
            lanes: Lanes::default(),
            unfinished,
        };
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
        // For others, who only offer to send something while it can be sent.
        let _ = self.hub.set(&names::topic(crate::ID, READY), json!({ "files": s.desk.can(FILES) }));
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
        self.handle(f, true);
    }
    /// Like `act`, for what changes nothing in the bar and at no time.
    fn quietly(&self, f: impl FnOnce(&mut Desk, At) -> Vec<Out>) {
        self.handle(f, false);
    }
    fn handle(&self, f: impl FnOnce(&mut Desk, At) -> Vec<Out>, show: bool) {
        // What may take time or comes back here is done when the desk is free again.
        let mut later = Vec::new();
        let mut s = lock(&self.inner);
        let mut todo = VecDeque::from(f(&mut s.desk, self.at()));
        while let Some(out) = todo.pop_front() {
            match out {
                Out::Copy { n, text, secret } => {
                    let clip = Clip { text, secret };
                    let ok = self.tools.board.write(&clip);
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
                Out::Forgotten => later.extend(self.drop_phone(&mut s)),
                out => later.push((s.desk.round, out)),
            }
        }
        if show {
            self.show(&s);
        }
        drop(s);
        if show {
            self.clock.ring();
        }
        self.follow(later);
    }
    /// Without a lock. The number is that of the conversation in which it was said.
    fn follow(&self, all: Vec<(u64, Out)>) {
        for (round, out) in all {
            match out {
                Out::Look => self.heed(),
                Out::Press { what, value } => Press::read(&what, value).into_iter().for_each(|p| self.tools.player.press(p)),
                Out::Do { n, what, id } => self.order(round, n, &what, id.as_deref()),
                Out::Remove { n, key } => self.aside(move |e| {
                    let how = e.core.get().map_or(Err(Why::Off), |c| e.saved.remove(c, &key));
                    e.quietly(|d, _| d.did(round, n, how));
                }),
                Out::Shots { n, before, limit } => self.aside(move |e| {
                    let (files, more) = e.core.get().map(|c| e.saved.page(c, before.as_deref(), limit)).unwrap_or_default();
                    e.quietly(|d, _| d.shots(round, n, files, more));
                }),
                Out::Fetch { n, key } => self.aside(move |e| {
                    let file = e.saved(&key).ok_or(Why::Gone).and_then(|f| parcel(Path::new(&f.path)));
                    e.act(|d, at| d.fetched(round, n, file, at));
                }),
                Out::Browse(false) => {
                    self.lanes.close(PICTURES);
                    self.aside(|e| e.saved.rest());
                }
                Out::Browse(true) => {
                    let stop = self.lanes.enter(PICTURES);
                    self.aside(move |e| {
                        if e.with(|s| s.desk.browsing && s.desk.here(round)) {
                            lanes::pictures(e, &stop);
                        }
                        e.lanes.leave(PICTURES, &stop);
                    });
                }
                Out::CloseLane(id) => self.lanes.close(&id),
                Out::Begin(way, p) => {
                    let stop = self.lanes.enter(&p.id);
                    self.aside(move |e| {
                        // Nobody touches the PC while a long file is on its way.
                        e.tools.power.awake(true);
                        // It may have been stopped before anybody could close its lane.
                        let end = match way {
                            _ if !e.with(|s| s.desk.parcels.wanted(way, &p.id)) => not(Why::Stopped),
                            Way::In => lanes::take(e, &p, &stop, &e.unfinished),
                            Way::Out => lanes::give(e, &p, &stop),
                        };
                        e.tools.power.awake(false);
                        if matches!(end, End::Not { why: Why::Failed, .. }) {
                            stop.listen();
                        }
                        e.lanes.leave(&p.id, &stop);
                        e.act(|d, at| d.ended(way, &p.id, end, at));
                    });
                }
                // The others are done at the desk.
                _ => {}
            }
        }
    }
    /// On a thread of its own.
    fn aside(&self, f: impl FnOnce(&Engine) + Send + 'static) {
        if let Some(me) = self.me.get().and_then(Weak::upgrade) {
            std::thread::spawn(move || f(&me));
        }
    }
    fn order(&self, round: u64, n: u64, what: &str, id: Option<&str>) {
        let did = |how| self.quietly(|d, _| d.did(round, n, how));
        match order(what, id) {
            Err(why) => did(Err(why)),
            Ok(Order::Lock) => did(if self.tools.power.lock() { Ok(()) } else { Err(Why::Failed) }),
            Ok(Order::Sleep) if !self.sleeps => did(Err(Why::Failed)),
            Ok(Order::Sleep) => {
                did(Ok(()));
                self.aside(|e| {
                    std::thread::sleep(SOON);
                    e.tools.power.sleep();
                });
            }
            Ok(Order::Call(to, command, input)) => match (self.core.get(), self.me.get().cloned()) {
                (Some(core), Some(me)) => {
                    let done = move |o: Outcome| {
                        if let Some(e) = me.upgrade() {
                            e.quietly(|d, _| d.did(round, n, went(&o)));
                        }
                    };
                    core.call(Call::new(to, command, input), Box::new(done));
                }
                _ => did(Err(Why::Off)),
            },
        }
    }
    /// Listens to what the phone wants to see now, and to nothing else.
    fn heed(&self) {
        let mut now = lock(&self.heeds);
        let want = self.with(|s| s.desk.remote.wanted());
        if let Some(me) = self.me.get().filter(|_| want.0 != now.0) {
            let me = me.clone();
            let told = move |h| {
                if let Some(e) = me.upgrade() {
                    e.quietly(|d, at| d.plays(h, at));
                }
            };
            self.tools.player.watch(want.0.map(|_| Box::new(told) as play::Told));
            now.0 = want.0;
        }
        if let Some(core) = self.core.get().filter(|_| want.1 != now.1) {
            // Also in between, because only who listens anew is told everything.
            if now.1.is_some() {
                core.listen(&TOPICS, false);
            }
            if want.1.is_some() {
                core.listen(&TOPICS, true);
            }
            now.1 = want.1;
        }
    }
    /// Before the first conversation.
    pub fn starts(self: &Arc<Self>) {
        let _ = self.me.set(Arc::downgrade(self));
    }
    /// Core is there.
    pub fn meets(&self, core: Arc<dyn Core>) {
        let _ = self.core.set(core);
        self.heed();
    }
    /// What another module says, one of [`TOPICS`].
    pub fn topic(&self, topic: &str, data: &Value) {
        self.quietly(|d, _| d.topic(topic, data, self.sleeps));
    }

    /// Where the phone is now, and what it needs to know us.
    pub(crate) fn phone(&self) -> Option<(Identity, String, SocketAddr, String)> {
        self.with(|s| s.wire.as_ref().map(|w| (s.kept.identity.clone(), w.print.clone(), w.at, s.desk.life().to_string())))
    }
    pub(crate) fn downloads(&self) -> Option<PathBuf> {
        (self.tools.downloads)()
    }
    pub(crate) fn saved(&self, key: &str) -> Option<File> {
        self.saved.find(self.core.get()?, key)
    }
    pub(crate) fn moved(&self, way: Way, id: &str, bytes: u64) {
        let mut s = lock(&self.inner);
        s.desk.parcels.moved(way, id, bytes);
        if s.desk.parcels.batches().any(|(busy, b)| busy && b.shown) {
            self.show(&s);
        }
    }
    /// Files for the phone. `answer` hears whether they stand in line, not when they are there.
    pub fn send_files(&self, paths: Vec<PathBuf>, answer: Answer) {
        self.aside(move |e| match look_at(&paths) {
            Ok(files) => e.act(|d, at| match d.send(files, at) {
                Ok(out) => {
                    answer(Ok(()));
                    out
                }
                Err(why) => {
                    answer(Err(why));
                    Vec::new()
                }
            }),
            Err(why) => answer(Err(why)),
        });
    }
    pub fn stop_files(&self, way: Way) {
        self.act(|d, at| d.stop_files(way, at));
    }
    /// The last file of a card, or its folder.
    pub fn open_files(&self, id: &str, folder: bool) -> Result<(), &'static str> {
        let path = self.with(|s| s.desk.parcels.batch(id).and_then(|b| b.path.clone()));
        land::open(&path.ok_or("The file is not there any more.")?, folder)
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

    /// Returns what is still to be done without the lock.
    #[must_use]
    fn drop_phone(&self, s: &mut Inner) -> Vec<(u64, Out)> {
        s.kept.phone = None;
        s.trouble = None;
        s.wire.iter().for_each(|w| w.close());
        let at = self.at();
        // The link has ended for the record, but nothing is said about it to a phone that is not ours any more.
        let mut later = Vec::new();
        for out in s.desk.down(at) {
            match out {
                Out::Note(l) => lock(&self.record).add(Side::Pc, [l]),
                Out::Say(_) => {}
                out => later.push((s.desk.round, out)),
            }
        }
        s.desk.give_up(at);
        let _ = keep::write(&self.folder, &s.kept);
        later
    }

    pub fn paired(&self, found: Found) -> io::Result<()> {
        let mut s = lock(&self.inner);
        let later = self.drop_phone(&mut s);
        s.kept.phone = Some(Paired { print: found.print, name: found.name, addresses: vec![found.address] });
        let done = keep::write(&self.folder, &s.kept);
        self.show(&s);
        drop(s);
        self.follow(later);
        self.now();
        done
    }
    pub fn forget(&self) {
        let mut s = lock(&self.inner);
        if let Some(w) = &s.wire {
            let _ = w.say(&Say::Forget);
        }
        let later = self.drop_phone(&mut s);
        self.show(&s);
        drop(s);
        self.follow(later);
    }
    pub fn hide(&self, id: &str, answer: Answer) {
        self.act(|d, at| d.hide(id, at, answer));
    }
    pub fn answer(&self, id: &str, act: &str, text: Option<String>, tell: Tell) {
        // One of our own has a single button.
        if let Some(text) = self.with(|s| s.desk.unsent(id)) {
            let done = self.tools.board.write(&Clip { text, secret: false });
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
        let Some(clip) = self.tools.board.read() else { return answer(Err("No text is copied.")) };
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
        // Not here: a module may be slow to answer, and the phone may be back at once.
        self.aside(|e| e.saved.clear());
        Ok(())
    }
}
