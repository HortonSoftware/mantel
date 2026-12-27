//! One thread that has everything about the small window: what the extensions say, where the window is, and how it moves while the
//! person has hold of it. With no video out it sleeps.
//!
//! The extension moves the tab, we only dress the window it then has. So whatever ends, somebody is left to clear up: if we are gone,
//! the extension takes the tab home; if the extension is gone, its page undoes itself and we give the window its frame back.
use crate::dress::{screen_at, windows_of, Edges, Small};
use crate::place::{inside, keep, pull, put, settle, Rect, Screen};
use crate::store::Store;
use crate::{lock, native};
use mantel_protocol::ends::Ends;
use mantel_protocol::look::Look;
use mantel_protocol::pipe::{Listener, PipeName, Stopper};
use serde_json::{json, Value};
use std::io::{self, Write};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON};

/// The extension answers in a fraction of this. After it, nobody waits any more.
const TAKES: Duration = Duration::from_secs(5);
const GOES: Duration = Duration::from_secs(3);
/// An extension that has gone may still get the tab home.
const LOST: Duration = Duration::from_millis(1500);
const GLIDE: Duration = Duration::from_millis(190);
const CARE: Duration = Duration::from_millis(250);

pub type Answer = Box<dyn FnOnce(Result<(), String>) + Send>;

/// The pointer of the person. Tests have a made-up one.
pub trait Hand: Send {
    fn at(&self) -> (i32, i32);
    /// The first button is held.
    fn holds(&self) -> bool;
}
pub struct Mouse;
impl Hand for Mouse {
    fn at(&self) -> (i32, i32) {
        let mut p = POINT::default();
        // SAFETY: the point lives through the call. Without a pointer it stays at 0, 0.
        let _ = unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    }
    fn holds(&self) -> bool {
        // SAFETY: no pointers. This asks for the button itself, before the person's choice of which one is the first.
        unsafe { GetAsyncKeyState(if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON }.0.into()) < 0 }
    }
}

/// What the bar has to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    /// An extension is connected.
    pub joined: bool,
    /// A video plays that could be taken.
    pub can: bool,
    pub out: bool,
}

enum Say {
    Come(u64, Ends, u32),
    Said(u64, Value),
    Gone(u64),
    Toggle(Answer),
    Look(Option<Look>),
    /// Everything home, and answer when it is.
    End(Sender<()>),
}

#[derive(Clone)]
pub struct Player {
    to: Sender<Say>,
    face: Arc<Mutex<Face>>,
    stop: Stopper,
}
impl Player {
    /// Fails if another module of this user listens already.
    pub fn start(pipe: &PipeName, store: Arc<Mutex<Store>>, hand: Box<dyn Hand>, changed: impl Fn(Face) + Send + 'static) -> io::Result<Player> {
        let mut listener = Listener::bind(pipe)?;
        let stop = listener.stopper();
        let (to, from) = channel();
        let face = Arc::<Mutex<Face>>::default();
        let inbox = to.clone();
        std::thread::spawn(move || {
            let mut id = 0;
            while let Ok(stream) = listener.accept() {
                id += 1;
                let browser = stream.client_process().ok().and_then(native::browser_of).unwrap_or(0);
                if let Ok(ends) = stream.ends() {
                    hear(id, ends, browser, inbox.clone());
                }
            }
        });
        let stage = Stage { from, face: face.clone(), changed: Box::new(changed), store, hand, look: None, all: vec![], mini: None, ending: None };
        std::thread::spawn(move || stage.run());
        Ok(Player { to, face, stop })
    }
    pub fn face(&self) -> Face {
        *lock(&self.face)
    }
    /// Takes the video, or puts it back.
    pub fn toggle(&self, answer: Answer) {
        let _ = self.to.send(Say::Toggle(answer));
    }
    pub fn look(&self, look: Option<Look>) {
        let _ = self.to.send(Say::Look(look));
    }
    /// Returns once the tab is home, or it is clear that it will not go there any more.
    pub fn end(&self) {
        let (done, wait) = channel();
        self.stop.stop();
        if self.to.send(Say::End(done)).is_ok() {
            let _ = wait.recv_timeout(GOES + Duration::from_millis(500));
        }
    }
}

/// What one extension says, on a thread that ends with it.
fn hear(id: u64, ends: Ends, browser: u32, to: Sender<Say>) {
    let Ends { mut read, write, close } = ends;
    let ends = Ends { read: Box::new(io::empty()), write, close };
    std::thread::spawn(move || {
        if to.send(Say::Come(id, ends, browser)).is_err() {
            return;
        }
        while let Ok(v) = native::read(&mut read) {
            if to.send(Say::Said(id, v)).is_err() {
                return;
            }
        }
        let _ = to.send(Say::Gone(id));
    });
}

struct Joined {
    id: u64,
    write: Box<dyn Write + Send>,
    close: Arc<dyn Fn() + Send + Sync>,
    browser: u32,
    can: bool,
}
impl Joined {
    fn say(&mut self, v: Value) {
        // If it is gone, the thread that reads says so.
        let _ = native::write(&mut self.write, &v);
    }
}

/// The person holds it, or it goes somewhere by itself.
enum Motion {
    Held { way: String, hand: (i32, i32), page: Rect },
    Glide { from: Rect, to: Rect, since: Instant },
}
/// A video that is out, or on its way in either direction.
struct Mini {
    of: u64,
    browser: u32,
    /// Windows that were there before. The new one is ours.
    before: Vec<Small>,
    window: Option<Small>,
    since: Instant,
    /// Who waits for it to be out.
    asked: Option<Answer>,
    screen: Screen,
    ratio: f32,
    page: Rect,
    edges: Edges,
    motion: Option<Motion>,
    cared: Instant,
    /// How often in a row the browser has wanted another place than we.
    refused: u32,
    /// Going home, until then at most.
    leaves: Option<(Instant, Option<Answer>)>,
}

struct Stage {
    from: Receiver<Say>,
    face: Arc<Mutex<Face>>,
    changed: Box<dyn Fn(Face) + Send>,
    store: Arc<Mutex<Store>>,
    hand: Box<dyn Hand>,
    look: Option<Look>,
    all: Vec<Joined>,
    mini: Option<Mini>,
    ending: Option<Sender<()>>,
}

impl Stage {
    fn run(mut self) {
        loop {
            match self.next() {
                Ok(Some(s)) => self.handle(s),
                Ok(None) => {}
                Err(()) => return,
            }
            self.tick();
            self.tell();
            if self.mini.is_none() {
                if let Some(done) = self.ending.take() {
                    self.all.iter().for_each(|j| (j.close)());
                    let _ = done.send(());
                    return;
                }
            }
        }
    }
    fn next(&mut self) -> Result<Option<Say>, ()> {
        let Some(m) = &self.mini else { return self.from.recv().map(Some).map_err(drop) };
        let now = |r: &Receiver<Say>| match r.try_recv() {
            Ok(s) => Ok(Some(s)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        };
        if m.motion.is_some() {
            if let Some(s) = now(&self.from)? {
                return Ok(Some(s));
            }
            let began = Instant::now();
            // SAFETY: no pointers. Waits until the screen has been drawn once.
            let _ = unsafe { DwmFlush() };
            if began.elapsed() < Duration::from_millis(1) {
                std::thread::sleep(Duration::from_millis(8));
            }
            return Ok(None);
        }
        // A new window should have its shape before anybody sees its frame. This is over in a fraction of a second.
        if m.window.is_none() {
            let s = now(&self.from)?;
            if s.is_none() {
                std::thread::sleep(Duration::from_millis(1));
            }
            return Ok(s);
        }
        let quick = m.leaves.is_some() || m.since.elapsed() < Duration::from_secs(1);
        match self.from.recv_timeout(if quick { Duration::from_millis(15) } else { CARE }) {
            Ok(s) => Ok(Some(s)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    }
    fn tell(&mut self) {
        let new = Face { joined: !self.all.is_empty(), can: self.all.iter().any(|j| j.can), out: self.mini.as_ref().is_some_and(|m| m.leaves.is_none()) };
        if std::mem::replace(&mut *lock(&self.face), new) != new {
            (self.changed)(new);
        }
    }

    fn handle(&mut self, s: Say) {
        match s {
            Say::Come(id, ends, browser) => {
                let mut j = Joined { id, write: ends.write, close: ends.close, browser, can: false };
                j.say(json!({ "do": "hello" }));
                self.all.push(j);
            }
            Say::Gone(id) => {
                self.all.retain(|j| j.id != id);
                if let Some(m) = self.mini.as_mut().filter(|m| m.of == id) {
                    leave(m, LOST, None);
                }
            }
            Say::Said(id, v) => self.said(id, &v),
            Say::Look(l) => self.look = l,
            Say::Toggle(answer) => match &mut self.mini {
                Some(m) if m.leaves.is_some() => answer(Ok(())),
                Some(_) => self.back(Some(answer)),
                None => self.take(answer),
            },
            Say::End(done) => {
                self.ending = Some(done);
                self.back(None);
            }
        }
    }
    fn said(&mut self, id: u64, v: &Value) {
        if let (Some(can), Some(j)) = (v["can"].as_bool(), self.all.iter_mut().find(|j| j.id == id)) {
            j.can = can;
            return;
        }
        let still = self.look.is_some_and(|l| l.reduced_motion);
        let Some(m) = self.mini.as_mut().filter(|m| m.of == id) else { return };
        let ratio = v["ratio"].as_f64().map(|r| (r as f32).clamp(0.3, 4.0));
        if v["out"] == true {
            if let Some(a) = m.asked.take() {
                a(Ok(()));
            }
        }
        if let Some(why) = v["no"].as_str() {
            if let Some(a) = m.asked.take() {
                a(Err(why.into()));
            }
            leave(m, LOST, None);
        }
        if v["home"] == true {
            leave(m, LOST, None);
        }
        if let Some(r) = ratio.filter(|r| (r - m.ratio).abs() > 0.004) {
            m.ratio = r;
            let to = put(&keep(&m.page, &m.screen), r, &m.screen);
            m.go(to, still || m.since.elapsed() < Duration::from_secs(1));
        }
        if let (Some(way), None) = (v["drag"].as_str(), &m.leaves) {
            m.motion = Some(Motion::Held { way: way.into(), hand: self.hand.at(), page: m.page });
        }
    }

    fn take(&mut self, answer: Answer) {
        let screen = screen_at(self.hand.at());
        let look = self.look.map(|l| json!({ "accent": String::from(l.accent) }));
        // Of several browsers or profiles, the last that came with a video.
        let Some(j) = self.all.iter_mut().rev().find(|j| j.can) else {
            return answer(Err(if self.all.is_empty() { "The browser is not connected." } else { "No video is playing that could be taken." }.into()));
        };
        let kept = lock(&self.store).now.screens.get(&screen.name).copied().unwrap_or_default();
        let ratio = 16.0 / 9.0;
        let (page, edges, before) = (put(&kept, ratio, &screen), Edges::guess(screen.scale), windows_of(j.browser));
        let w = edges.around(&page);
        let f = |v: i32| (v as f32 / screen.scale).round() as i32;
        j.say(json!({ "do": "take", "x": f(w.x), "y": f(w.y), "w": f(w.w), "h": f(w.h), "look": look }));
        let now = Instant::now();
        self.mini = Some(Mini { of: j.id, browser: j.browser, before, window: None, since: now, asked: Some(answer), screen, ratio, page, edges, motion: None, cared: now, refused: 0, leaves: None });
    }
    fn back(&mut self, answer: Option<Answer>) {
        let Some(m) = &mut self.mini else { return };
        if let Some(j) = self.all.iter_mut().find(|j| j.id == m.of) {
            j.say(json!({ "do": "back" }));
        }
        leave(m, GOES, answer);
    }

    fn tick(&mut self) {
        let Some(m) = &mut self.mini else { return };
        let gone = m.window.is_some_and(|w| !w.there());
        let over = m.leaves.as_ref().is_some_and(|(until, _)| Instant::now() > *until || m.window.is_none() && m.asked.is_none() && m.since.elapsed() > LOST);
        if gone && m.window_seen() || over {
            let Some(m) = self.mini.take() else { return };
            // Nobody has taken it home. Then it is at least an ordinary window.
            let stays = m.window.filter(|w| !gone && w.there());
            if let Some(w) = stays {
                w.undress();
            }
            if let Some(a) = m.asked {
                a(Err("The video could not be taken.".into()));
            }
            if let Some((_, Some(a))) = m.leaves {
                a(if stays.is_some() { Err("The tab did not go back. It is in its own window now.".into()) } else { Ok(()) });
            }
            return;
        }
        if m.window.is_none() && m.leaves.is_none() {
            m.find();
            if m.since.elapsed() > TAKES {
                return self.back(None);
            }
        }
        let Some(w) = m.window else { return };
        match m.motion.take() {
            Some(Motion::Held { way, hand, page }) => {
                let at = self.hand.at();
                let by = (at.0 - hand.0, at.1 - hand.1);
                let holds = self.hand.holds();
                let to = if way == "move" { Rect { x: page.x + by.0, y: page.y + by.1, ..page } } else { pull(page, &way, by, m.ratio, &m.screen) };
                m.show(w, to);
                if holds {
                    m.motion = Some(Motion::Held { way, hand, page });
                } else {
                    let middle = (to.x + to.w / 2, to.y + to.h / 2);
                    m.screen = screen_at(middle);
                    let rest = if way == "move" { settle(to, &m.screen) } else { inside(to, &m.screen) };
                    m.go(rest, self.look.is_some_and(|l| l.reduced_motion));
                    let kept = keep(&rest, &m.screen);
                    let name = m.screen.name.clone();
                    lock(&self.store).change(|s| s.screens.extend([(name, kept)]));
                }
            }
            Some(Motion::Glide { from, to, since }) => {
                let t = (since.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.0);
                m.show(w, from.towards(&to, 1.0 - (1.0 - t).powi(3)));
                if t < 1.0 {
                    m.motion = Some(Motion::Glide { from, to, since });
                }
            }
            None => m.care(w),
        }
    }
}

fn leave(m: &mut Mini, within: Duration, answer: Option<Answer>) {
    let until = Instant::now() + within;
    m.motion = None;
    let before = m.leaves.take();
    let answer = match before {
        Some((_, Some(a))) => Some(a),
        _ => answer,
    };
    m.leaves = Some((until, answer));
}

impl Mini {
    /// The browser may show the window a moment after it has made it. Until it was seen, it is not gone.
    fn window_seen(&self) -> bool {
        self.since.elapsed() > Duration::from_secs(1) || self.asked.is_none()
    }
    /// The new window, dressed at once. One of the asked size may be dressed before it is shown.
    fn find(&mut self) {
        let want = self.edges.around(&self.page);
        let like = |w: &Small| {
            let a = w.area();
            (a.w - want.w).abs() < 24 && (a.h - want.h).abs() < 24
        };
        let late = self.since.elapsed() > Duration::from_millis(1500);
        let new = windows_of(self.browser).into_iter().find(|w| !self.before.contains(w) && (like(w) || late && w.there()));
        if let Some(w) = new {
            w.raise();
            w.place(&self.page, &self.edges, self.screen.scale, true);
            self.window = Some(w);
        }
    }
    fn show(&mut self, w: Small, to: Rect) {
        let new_size = (to.w, to.h) != (self.page.w, self.page.h);
        self.page = to;
        w.place(&to, &self.edges, self.screen.scale, new_size);
    }
    fn go(&mut self, to: Rect, at_once: bool) {
        match self.window {
            Some(w) if at_once => self.show(w, to),
            Some(_) => self.motion = Some(Motion::Glide { from: self.page, to, since: Instant::now() }),
            None => self.page = to,
        }
    }
    /// Now and then: still on top, still of our shape, whatever the browser, Windows or a key has done to it.
    fn care(&mut self, w: Small) {
        let young = self.since.elapsed() < Duration::from_secs(1);
        if self.leaves.is_some() || self.cared.elapsed() < if young { Duration::from_millis(15) } else { CARE } {
            return;
        }
        self.cared = Instant::now();
        w.restore();
        let raised = w.raise();
        let area = w.area();
        let edges = w.edges(self.screen.scale).unwrap_or(self.edges);
        if area == self.edges.around(&self.page) && edges == self.edges && !raised {
            self.refused = 0;
            return;
        }
        self.edges = edges;
        self.refused += 1;
        if self.refused > 20 {
            // It cannot be had as we want it, so it stays as it is, and is cut to that.
            self.refused = 0;
            self.page = Rect { x: area.x + edges.left, y: area.y + edges.top, w: area.w - edges.left - edges.right, h: area.h - edges.top - edges.bottom };
        }
        w.place(&self.page, &self.edges, self.screen.scale, true);
    }
}
