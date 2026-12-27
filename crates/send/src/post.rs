//! What goes on at the moment, for the bar and for the window: at most one parcel out and one in. Whoever asks for something gets an
//! answer as soon as it is clear; the rest shows here.

use crate::engine::{self, Offer, Servers, Step, Yes, MAILBOX, RELAY};
use crate::parcel::Parcel;
use crate::place::{self, Unfinished};
use crate::stop::Stop;
use crate::why::Why;
use crate::{code, lock};
use mantel_protocol::message::code::BAD_INPUT;
use mantel_protocol::Value;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many of those that are over are kept.
const KEPT: usize = 20;
/// More often nobody would see a bar move.
const BLINK: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub mailbox: String,
    pub relay: String,
    /// Empty: the Downloads folder.
    pub folder: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self { mailbox: MAILBOX.into(), relay: RELAY.into(), folder: String::new() }
    }
}
impl Settings {
    pub fn read(v: &Value) -> Settings {
        let d = Settings::default();
        // An empty address means the usual one, so that one can always get back to it.
        let text = |key: &str, or: String| v[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map_or(or, String::from);
        Settings { mailbox: text("mailbox", d.mailbox), relay: text("relay", d.relay), folder: text("folder", d.folder) }
    }
    fn folder(&self) -> Option<PathBuf> {
        if self.folder.is_empty() {
            place::downloads()
        } else {
            // A path that is not whole would depend on where this program was started.
            Some(PathBuf::from(&self.folder)).filter(|p| p.is_absolute())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Files are being looked at, or the code of the other side.
    Starting,
    /// The other side may use the code now.
    Waiting(String),
    /// Somebody has to say yes: the other side, or the person here.
    Asking,
    /// Said yes, and the two computers look for each other.
    Joining,
    Moving(u64, u64),
    /// All is over there, and is being put in its place.
    Last,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Going {
    pub name: String,
    pub bytes: u64,
    pub files: Option<u64>,
    pub phase: Phase,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub id: u64,
    pub sent: bool,
    pub name: String,
    pub bytes: u64,
    /// Where it lies, if it was received.
    pub result: Result<Option<PathBuf>, String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub out: Option<Going>,
    pub inn: Option<Going>,
    /// Newest first. The id is the time.
    pub done: Vec<Done>,
}
impl Face {
    pub fn last(&self, sent: bool) -> Option<&Done> {
        self.done.iter().find(|d| d.sent == sent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Send,
    Receive,
}

/// A code for programs, and words for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct No(pub &'static str, pub String);
type Told = Box<dyn FnOnce(Result<Value, No>) + Send>;
/// Answers the first time it is asked to.
#[derive(Clone)]
struct Once(Arc<Mutex<Option<Told>>>);
impl Once {
    fn new(told: Told) -> Once {
        Once(Arc::new(Mutex::new(Some(told))))
    }
    fn say(&self, r: Result<Value, No>) {
        let told = lock(&self.0).take();
        if let Some(t) = told {
            t(r);
        }
    }
}

#[derive(Default)]
struct Inner {
    face: Face,
    settings: Settings,
    out: Option<Stop>,
    inn: Option<Stop>,
    yes: Option<Yes>,
}
pub struct Post {
    all: Mutex<Inner>,
    unfinished: Unfinished,
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Post {
    /// `data` is the folder that Core gives the module.
    pub fn new(data: PathBuf) -> Arc<Post> {
        let unfinished = Unfinished::new(data.join("unfinished.txt"));
        // Core waits only so long for a module, and an old one may lie on a share that is not there.
        let old = unfinished.clone();
        std::thread::spawn(move || old.clear());
        Arc::new(Post { all: Mutex::default(), unfinished, changed: OnceLock::new() })
    }
    /// Called from any thread each time the face is different.
    pub fn on_change(&self, told: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(told));
    }
    pub fn face(&self) -> Face {
        lock(&self.all).face.clone()
    }
    pub fn set(&self, s: Settings) {
        lock(&self.all).settings = s;
    }
    fn change<T>(&self, how: impl FnOnce(&mut Inner) -> T) -> T {
        let r = how(&mut lock(&self.all));
        if let Some(told) = self.changed.get() {
            told();
        }
        r
    }
    fn begin(&self, which: Which) -> Result<(Stop, Settings, Servers), No> {
        self.change(|a| {
            let busy = |text: &str| Err(No("busy", text.into()));
            match which {
                Which::Send if a.out.is_some() => return busy("Something is being sent already."),
                Which::Receive if a.inn.is_some() => return busy("Something is being received already."),
                _ => {}
            }
            let servers = Servers::new(&a.settings.mailbox, &a.settings.relay).ok_or(No("settings", "The address of a server in the settings is not right.".into()))?;
            let (stop, going) = (Stop::default(), Going { name: String::new(), bytes: 0, files: None, phase: Phase::Starting });
            match which {
                Which::Send => (a.out, a.face.out) = (Some(stop.clone()), Some(going)),
                Which::Receive => (a.inn, a.face.inn) = (Some(stop.clone()), Some(going)),
            }
            Ok((stop, a.settings.clone(), servers))
        })
    }
    fn going(&self, which: Which, how: impl FnOnce(&mut Going)) {
        self.change(|a| {
            let g = if which == Which::Send { &mut a.face.out } else { &mut a.face.inn };
            if let Some(g) = g {
                how(g);
            }
        });
    }
    fn end(&self, which: Which, result: Result<Option<PathBuf>, Why>) {
        self.change(|a| {
            let going = match which {
                Which::Send => {
                    a.out = None;
                    a.face.out.take()
                }
                Which::Receive => {
                    (a.inn, a.yes) = (None, None);
                    a.face.inn.take()
                }
            };
            // The person knows what they have stopped themselves.
            let (Some(g), false) = (going, matches!(result, Err(Why::Stopped))) else { return };
            // Two at the same moment are still two.
            let id = now().max(a.face.done.iter().map(|d| d.id + 1).max().unwrap_or(0));
            a.face.done.insert(0, Done { id, sent: which == Which::Send, name: g.name, bytes: g.bytes, result: result.map_err(|w| w.text()) });
            a.face.done.truncate(KEPT);
        });
    }
    /// What the engine tells, turned into a phase, with a rest between two of the many small ones.
    fn moved(self: &Arc<Self>, which: Which) -> impl Fn(u64, u64) + 'static {
        let (post, last) = (self.clone(), Mutex::new(None::<Instant>));
        move |n, all| {
            let mut last = lock(&last);
            if last.is_none_or(|t| t.elapsed() >= BLINK) {
                *last = Some(Instant::now());
                post.going(which, |g| g.phase = Phase::Moving(n, all));
            }
        }
    }

    /// `told` gets the code, or why there is none.
    pub fn send(self: &Arc<Self>, paths: Vec<PathBuf>, told: Told) {
        let told = Once::new(told);
        if paths.is_empty() || paths.iter().any(|p| !p.is_absolute()) {
            return told.say(Err(No(BAD_INPUT, "It needs whole paths.".into())));
        }
        let (stop, _, servers) = match self.begin(Which::Send) {
            Ok(b) => b,
            Err(no) => return told.say(Err(no)),
        };
        let me = self.clone();
        std::thread::spawn(move || {
            let first = paths[0].file_name().unwrap_or_default().to_string_lossy().into_owned();
            me.going(Which::Send, |g| g.name = first);
            let sent = Parcel::of(&paths, &stop).and_then(|p| {
                me.going(Which::Send, |g| (g.name, g.bytes, g.files) = (p.name.clone(), p.bytes, p.files()));
                let moved = me.moved(Which::Send);
                let phase = |p| me.going(Which::Send, |g| g.phase = p);
                engine::send(&p, &servers, &stop, &|s| match s {
                    Step::Code(c) => {
                        phase(Phase::Waiting(c.clone()));
                        told.say(Ok(json!({ "code": c })));
                    }
                    Step::Met => phase(Phase::Asking),
                    Step::Moved(n, all) => moved(n, all),
                    Step::Last => phase(Phase::Last),
                    Step::Offer(..) => {}
                })
            });
            let failed = sent.as_ref().err().map(Why::text);
            me.end(Which::Send, sent.map(|()| None));
            told.say(Err(No("failed", failed.unwrap_or_default())));
        });
    }
    /// `told` gets what is offered, or why there is nothing.
    pub fn receive(self: &Arc<Self>, text: &str, told: Told) {
        let told = Once::new(told);
        let Some(code) = code::read(text) else { return told.say(Err(No(BAD_INPUT, Why::NoCode.text()))) };
        let (stop, settings, servers) = match self.begin(Which::Receive) {
            Ok(b) => b,
            Err(no) => return told.say(Err(no)),
        };
        let me = self.clone();
        std::thread::spawn(move || {
            let moved = me.moved(Which::Receive);
            let phase = |p| me.going(Which::Receive, |g| g.phase = p);
            let got = settings.folder().ok_or(Why::NoFolder).and_then(|folder| {
                engine::receive(&code, &folder, &me.unfinished, &servers, &stop, &|s| match s {
                    Step::Offer(o, yes) => {
                        me.change(|a| {
                            a.yes = Some(yes);
                            let phase = Phase::Asking;
                            a.face.inn = Some(Going { name: o.name.clone(), bytes: o.bytes, files: o.files, phase });
                        });
                        told.say(Ok(offer(&o)));
                    }
                    Step::Moved(n, all) => moved(n, all),
                    Step::Last => phase(Phase::Last),
                    Step::Code(_) | Step::Met => {}
                })
            });
            let failed = got.as_ref().err().map(Why::text);
            // To say no is an end the person knows of as well.
            me.end(Which::Receive, got.and_then(|at| at.map(Some).ok_or(Why::Stopped)));
            told.say(Err(No("failed", failed.unwrap_or_default())));
        });
    }
    /// The answer to what is offered.
    pub fn answer(&self, yes: bool) -> Result<(), No> {
        self.change(|a| {
            let y = a.yes.take().ok_or(No("nothing", "Nothing is offered.".into()))?;
            if yes {
                a.face.inn.iter_mut().for_each(|g| g.phase = Phase::Joining);
            }
            y.say(yes);
            Ok(())
        })
    }
    /// The other side is told, which takes a moment. Then it is over.
    pub fn cancel(&self, which: Which) {
        let stop = {
            let a = lock(&self.all);
            if which == Which::Send {
                a.out.clone()
            } else {
                a.inn.clone()
            }
        };
        if let Some(s) = stop {
            s.stop();
        }
    }
    /// Both, and waits a moment so that the other sides hear of it.
    pub fn quit(&self) {
        self.cancel(Which::Send);
        self.cancel(Which::Receive);
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && {
            let a = lock(&self.all);
            a.out.is_some() || a.inn.is_some()
        } {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn forget(&self, id: Option<u64>) {
        self.change(|a| a.face.done.retain(|d| id.is_some_and(|id| d.id != id)));
    }
    /// The code that is waiting to be passed on.
    pub fn code(&self) -> Option<String> {
        match lock(&self.all).face.out.as_ref().map(|g| g.phase.clone()) {
            Some(Phase::Waiting(c)) => Some(c),
            _ => None,
        }
    }
    pub fn place(&self, id: u64) -> Option<PathBuf> {
        lock(&self.all).face.done.iter().find(|d| d.id == id)?.result.clone().ok()?
    }
}
fn offer(o: &Offer) -> Value {
    json!({ "name": o.name, "bytes": o.bytes, "files": o.files })
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Mailbox, Relay};
    use crate::place::tests::{names, Scratch};
    use std::fs;
    use std::sync::mpsc::channel;

    fn wait<T>(what: impl Fn() -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(t) = what() {
                return t;
            }
            assert!(Instant::now() < until, "it does not come");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Two of them, as on two computers, through the servers of the settings.
    #[test]
    fn two_posts_send_to_each_other() {
        let (mailbox, relay, s) = (Mailbox::new(), Relay::new(), Scratch::new());
        let to = s.0.join("to");
        fs::create_dir(&to).unwrap();
        let settings = Settings::read(&json!({ "mailbox": mailbox.url, "relay": format!("127.0.0.1:{}", relay.port), "folder": to }));
        let (a, b) = (Post::new(s.0.clone()), Post::new(s.0.clone()));
        a.set(settings.clone());
        b.set(settings);
        let file = s.0.join("harbour.jpg");
        fs::write(&file, vec![1; 100_000]).unwrap();
        let ask = |f: &dyn Fn(Told)| {
            let (tx, rx) = channel();
            f(Box::new(move |r| drop(tx.send(r))));
            rx.recv_timeout(Duration::from_secs(20)).unwrap()
        };

        assert_eq!(ask(&|t| a.send(vec!["harbour.jpg".into()], t)).unwrap_err().0, BAD_INPUT);
        assert_eq!(ask(&|t| b.receive("hello", t)).unwrap_err().0, BAD_INPUT);
        for yes in [true, false] {
            let code = ask(&|t| a.send(vec![file.clone()], t)).unwrap()["code"].as_str().unwrap().to_string();
            assert_eq!((a.code(), a.face().out.unwrap().name.as_str()), (Some(code.clone()), "harbour.jpg"));
            assert_eq!(ask(&|t| a.send(vec![file.clone()], t)).unwrap_err().0, "busy");
            assert!(b.answer(true).is_err());
            assert_eq!(ask(&|t| b.receive(&format!(" {code}\n"), t)).unwrap(), json!({ "name": "harbour.jpg", "bytes": 100_000, "files": null }));
            assert_eq!(b.face().inn.unwrap().phase, Phase::Asking);
            b.answer(yes).unwrap();
            wait(|| (a.face().out.is_none() && b.face().inn.is_none()).then_some(()));
        }
        let (fa, fb) = (a.face().done, b.face().done);
        assert_eq!(fa.iter().map(|d| d.result.clone()).collect::<Vec<_>>(), [Err(Why::Refused.text()), Ok(None)]);
        // Whoever said no needs no notice about it.
        assert_eq!((fb.len(), b.place(fb[0].id)), (1, Some(to.join("harbour.jpg"))));
        assert_eq!(names(&to), ["harbour.jpg"]);
        b.forget(Some(fb[0].id));
        assert!(b.face().done.is_empty());

        ask(&|t| a.send(vec![file.clone()], t)).unwrap();
        a.quit();
        assert_eq!((a.face().out, a.face().done.len()), (None, 2));
        assert_eq!(mailbox.taken(), 0);
    }
    #[test]
    fn settings_that_are_empty_mean_the_usual() {
        assert_eq!(Settings::read(&json!({ "mailbox": " ", "relay": "", "folder": "" })), Settings::default());
        assert!(Servers::new(MAILBOX, RELAY).is_some());
        assert!(Settings { folder: "somewhere".into(), ..Settings::default() }.folder().is_none());
        let s = Scratch::new();
        let p = Post::new(s.0.clone());
        p.set(Settings { relay: "nonsense".into(), ..Settings::default() });
        let (tx, rx) = channel();
        p.receive("7-made-up", Box::new(move |r| drop(tx.send(r))));
        assert_eq!(rx.recv().unwrap().unwrap_err().0, "settings");
    }
}
