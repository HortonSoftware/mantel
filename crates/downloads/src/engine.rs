//! The one thread that has the book: it hears the extensions, Steam and the bar, and says what is new. While nothing happens it sleeps.
use crate::book::{plain, Book, News, Source, State};
use crate::out::Out;
use crate::steam::{self, Said, Watch};
use crate::{lock, now};
use mantel_browser::native::Host;
use mantel_browser::{listen, Heard, Voice};
use mantel_protocol::pipe::Stopper;
use mantel_protocol::{json, Outcome, Value};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Answer = Box<dyn FnOnce(Outcome) + Send>;
/// What opens files. Tests have one that only writes down what it was asked for.
pub type Opens = Box<dyn Fn(&Out) -> Result<(), String> + Send>;

/// What is known about the browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub joined: bool,
    /// The person lets it tell about downloads.
    pub allowed: bool,
    /// One is there and has said that it may not.
    pub refused: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wishes {
    pub notice: bool,
    pub steam: bool,
}
impl Default for Wishes {
    fn default() -> Self {
        Self { notice: true, steam: true }
    }
}

enum Say {
    Heard(Heard),
    Steam(Said),
    /// The ring can be seen, and the panel.
    Seen(bool, bool),
    Wishes(Wishes),
    /// The person has loaded the extension just now, or wants to allow it.
    Ask,
    Do(String, u64, Answer),
}

struct Joined {
    id: u64,
    voice: Voice,
    /// None: it has not said yet.
    allowed: Option<bool>,
}

#[derive(Clone)]
pub struct Engine {
    to: Sender<Say>,
    face: Arc<Mutex<Face>>,
    stop: Stopper,
}
impl Engine {
    /// `changed` is told whenever something is different. Fails if another module of this user listens already.
    pub fn start(host: &Host, wishes: Wishes, opens: Opens, changed: impl Fn(&Book, Face) + Send + 'static) -> io::Result<Engine> {
        let (to, from) = channel();
        let face = Arc::<Mutex<Face>>::default();
        let inbox = to.clone();
        let stop = listen(host, move |h| inbox.send(Say::Heard(h)).is_ok())?;
        let stage = Stage { from, to: to.clone(), face: face.clone(), changed: Box::new(changed), opens, all: vec![], book: Book::new(now()), seen: false, steam: None };
        std::thread::spawn(move || stage.run(wishes));
        Ok(Engine { to, face, stop })
    }
    pub fn face(&self) -> Face {
        *lock(&self.face)
    }
    pub fn seen(&self, ring: bool, panel: bool) {
        let _ = self.to.send(Say::Seen(ring, panel));
    }
    pub fn wishes(&self, w: Wishes) {
        let _ = self.to.send(Say::Wishes(w));
    }
    /// The browser asks the person whether it may tell.
    pub fn ask(&self) {
        let _ = self.to.send(Say::Ask);
    }
    pub fn call(&self, command: &str, id: u64, answer: Answer) {
        let _ = self.to.send(Say::Do(command.into(), id, answer));
    }
    /// Nobody can connect any more.
    pub fn end(&self) {
        self.stop.stop();
    }
}

struct Stage {
    from: Receiver<Say>,
    to: Sender<Say>,
    face: Arc<Mutex<Face>>,
    changed: Box<dyn Fn(&Book, Face) + Send>,
    opens: Opens,
    all: Vec<Joined>,
    book: Book,
    /// Whether somebody looks at the ring or the panel.
    seen: bool,
    steam: Option<Watch>,
}
impl Stage {
    fn run(mut self, wishes: Wishes) {
        self.wish(wishes);
        loop {
            let next = self.book.age(now());
            self.tell();
            let say = match next {
                None => self.from.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(ms) => self.from.recv_timeout(Duration::from_millis(ms + 5)),
            };
            match say {
                Ok(s) => self.hear(s),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => return,
            }
            // Of several things at once the bar gets the end.
            while let Ok(s) = self.from.try_recv() {
                self.hear(s);
            }
        }
    }
    fn tell(&self) {
        let face = Face { joined: !self.all.is_empty(), allowed: self.all.iter().any(|j| j.allowed == Some(true)), refused: self.all.iter().any(|j| j.allowed == Some(false)) };
        *lock(&self.face) = face;
        (self.changed)(&self.book, face);
    }
    fn wish(&mut self, w: Wishes) {
        self.book.notices = w.notice;
        if !w.steam {
            self.steam = None;
            self.book.no_steam();
        } else if self.steam.is_none() {
            let to = self.to.clone();
            self.steam = steam::folder().and_then(|f| Watch::start(f, move |s| drop(to.send(Say::Steam(s)))).ok());
        }
    }
    fn hear(&mut self, s: Say) {
        match s {
            Say::Heard(Heard::Come(id, mut voice)) => {
                voice.say(json!({ "do": "hello" }));
                voice.say(json!({ "do": "look", "on": self.seen }));
                self.all.push(Joined { id, voice, allowed: None });
            }
            Say::Heard(Heard::Gone(id)) => {
                self.all.retain(|j| j.id != id);
                self.book.gone(id);
            }
            Say::Heard(Heard::Said(id, v)) => self.said(id, &v),
            // What was still on its way when Steam was switched off.
            Say::Steam(_) if self.steam.is_none() => {}
            Say::Steam(Said::News(n)) => self.book.one(n, now()),
            Say::Steam(Said::Left(game)) => self.book.left(game),
            Say::Seen(ring, panel) => {
                self.book.look(panel);
                let seen = ring || panel;
                if std::mem::replace(&mut self.seen, seen) != seen {
                    self.all.iter_mut().for_each(|j| j.voice.say(json!({ "do": "look", "on": seen })));
                }
            }
            Say::Wishes(w) => self.wish(w),
            Say::Ask => {
                // The one that came last: most likely the person has just loaded it.
                if let Some(j) = self.all.iter_mut().rev().find(|j| j.allowed != Some(true)) {
                    j.voice.say(json!({ "do": "ask" }));
                }
            }
            Say::Do(command, id, answer) => answer(match self.act(&command, id) {
                Ok(()) => Outcome::ok(Value::Null),
                Err(why) => Outcome::failed("failed", why),
            }),
        }
    }
    fn said(&mut self, id: u64, v: &Value) {
        if let (Some(on), Some(j)) = (v["allowed"].as_bool(), self.all.iter_mut().find(|j| j.id == id)) {
            j.allowed = Some(on);
            if !on {
                self.book.gone(id);
            }
        }
        if let Some(list) = v["list"].as_array() {
            self.book.list(id, list.iter().filter_map(|d| news(id, d)).collect(), now());
        }
        if let Some(n) = news(id, &v["end"]) {
            self.book.one(n, now());
        }
    }
    fn act(&mut self, command: &str, id: u64) -> Result<(), String> {
        if command == "hide" {
            self.book.hide(id);
            return Ok(());
        }
        let l = self.book.get(id).ok_or("This download is not known any more.")?;
        let (n, path) = (&l.news, l.news.path.clone());
        match (command, n.source) {
            ("show", Source::Steam(_)) if n.state != State::Done => (self.opens)(&Out::Steam)?,
            ("show" | "open", Source::Steam(game)) => (self.opens)(&Out::Game(game))?,
            // A file that is not whole, or that the browser warns of, is not opened from here.
            ("open", _) if n.state == State::Done => (self.opens)(&Out::Open(path.ok_or("The browser did not say where the file is.")?))?,
            ("show", _) if n.state == State::Done => (self.opens)(&Out::Folder(path.ok_or("The browser did not say where the file is.")?))?,
            ("open" | "show", _) => return Err("It is not finished yet.".into()),
            (_, Source::Steam(_)) => return Err("Only Steam can do that.".into()),
            (_, Source::Browser(of, number)) => {
                let j = self.all.iter_mut().find(|j| j.id == of).ok_or("The browser is not connected any more.")?;
                j.voice.say(json!({ "do": command, "id": number }));
                return Ok(());
            }
        }
        // It has been seen.
        self.book.hide(id);
        Ok(())
    }
}

/// One download as the extension tells it.
fn news(of: u64, d: &Value) -> Option<News> {
    let source = Source::Browser(of, d["id"].as_i64()?);
    let whole = d["path"].as_str()?;
    let name = whole.rsplit(['\\', '/']).next().map(plain).filter(|n| !n.is_empty())?;
    let path = Some(PathBuf::from(whole)).filter(|p| p.is_absolute());
    let state = match d["ok"].as_bool() {
        Some(true) => State::Done,
        Some(false) => State::Failed,
        None if d["asks"] == true => State::Asks,
        None if d["paused"] == true => State::Paused,
        None => State::Running,
    };
    let all = d["all"].as_i64().and_then(|a| u64::try_from(a).ok()).filter(|a| *a > 0);
    Some(News { source, name, path, got: d["got"].as_u64().unwrap_or(0), all, state, more: d["more"] == true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_browser_says_is_taken_with_care() {
        let n = news(3, &json!({ "id": 5, "path": "C:\\Saved\\Harbour.zip", "got": 10, "all": -1, "paused": false, "asks": false, "more": false })).unwrap();
        assert_eq!((n.source, n.name.as_str(), n.all, n.state), (Source::Browser(3, 5), "Harbour.zip", None, State::Running));
        assert_eq!(n.path, Some(r"C:\Saved\Harbour.zip".into()));
        // The end of a path that was too long is a name, and nothing to open.
        assert_eq!(news(3, &json!({ "id": 5, "path": "ved\\Harbour.zip", "ok": true })).unwrap().path, None);
        // Nothing makes a program look like a picture, and what is opened is still the file.
        let n = news(3, &json!({ "id": 5, "path": "C:\\Saved\\Sea \u{202e}gpj.exe", "ok": true })).unwrap();
        assert_eq!((n.name.as_str(), n.path), ("Sea gpj.exe", Some("C:\\Saved\\Sea \u{202e}gpj.exe".into())));
        for bad in [json!(null), json!({ "id": "5", "path": "C:\\a" }), json!({ "id": 5 }), json!({ "id": 5, "path": "C:\\" })] {
            assert_eq!(news(3, &bad), None);
        }
    }
}
