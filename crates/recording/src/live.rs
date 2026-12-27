//! What is being recorded and kept right now. One thread has all of it: whatever happens anywhere comes to it as an [`Ask`], in turn, and
//! after each it says how things look, as a [`Face`]. It sleeps in between.
use crate::flow::{self, Do, Engine, Eyes, Msg, Names, News, Plan};
use crate::grab::Source;
use crate::ring::Limits;
use crate::sound::{Heard, Listen, There, Which};
use crate::store::{name, place, Read, Store};
use crate::tape::{Hear, Made, Why};
use crate::video::Shape;
use mantel_capture::store::now;
use mantel_protocol::Value;
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE};

/// Hears how something went that was asked for.
pub type Answer = Box<dyn FnOnce(Result<(), String>) + Send>;

/// Which source the button takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    Area,
    Window,
    #[default]
    Screen,
}
impl Pick {
    pub const ALL: [(Pick, &'static str, &'static str); 3] = [(Pick::Area, "area", "Area"), (Pick::Window, "window", "Window"), (Pick::Screen, "screen", "Screen")];
    pub fn read(s: &str) -> Option<Pick> {
        Self::ALL.iter().find(|p| p.1 == s).map(|p| p.0)
    }
    pub fn id(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub pick: Pick,
    pub hear: Hear,
    pub replay: bool,
    pub limits: Limits,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { pick: Pick::Screen, hear: Hear { system: true, microphone: false }, replay: false, limits: Limits { seconds: 60, bytes: 256 << 20 } }
    }
}
impl Settings {
    /// As Core has them. What cannot be read is as if nobody had changed it.
    pub fn read(v: &Value) -> Settings {
        let d = Settings::default();
        let yes = |k: &str, or: bool| v[k].as_bool().unwrap_or(or);
        let one = |k: &str| v[k].as_str().and_then(|s| s.parse::<u32>().ok());
        Settings {
            pick: v["source"].as_str().and_then(Pick::read).unwrap_or(d.pick),
            hear: Hear { system: yes("sound", d.hear.system), microphone: yes("microphone", d.hear.microphone) },
            replay: yes("replay", d.replay),
            limits: Limits { seconds: one("replay_seconds").unwrap_or(d.limits.seconds).clamp(10, 1200), bytes: one("replay_memory").map_or(d.limits.bytes, |m| (m.clamp(32, 4096) as usize) << 20) },
        }
    }
}

/// A recording as the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    /// When it would have begun if it had never been paused, in milliseconds since 1970.
    pub since: u64,
    /// How long it is, while it is paused.
    pub paused: Option<u64>,
    /// The source cannot be seen at the moment.
    pub lost: bool,
    /// What is listened to right now.
    pub hear: Hear,
    /// A device for sound that is wanted and not there.
    pub silent: Option<Which>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub settings: Settings,
    pub going: Option<Going>,
    /// The replay is running. It can be switched on and not be running.
    pub replay: bool,
    pub no_card: bool,
    /// What went wrong last, until something works again.
    pub trouble: Option<String>,
    /// The one that has just been saved.
    pub saved: Option<u64>,
}

pub enum Ask {
    Start(Source, Hear, Answer),
    Stop(Answer),
    /// Or go on.
    Pause(bool, Answer),
    Save(Answer),
    Set(Settings),
    News(u32, News),
    There(u32, Which, bool),
    /// A file is in the store now, or it could not be read again.
    Stored(Result<u64, String>),
    /// A file came into the store in another way.
    New(u64),
    /// Something went wrong elsewhere, or works again.
    Trouble(Option<String>),
    /// The files are different.
    Changed,
    Quit,
}

/// What pictures and sound come from. Another one is there for tests.
pub trait World: Send {
    fn size(&self, s: &Source) -> Option<(u32, u32)>;
    fn eyes(&self, s: &Source) -> Box<dyn Eyes>;
    fn listen(&self, which: Which, heard: Heard, there: There) -> Option<Box<dyn Any + Send>>;
    fn kind(&self) -> D3D_DRIVER_TYPE;
}
pub struct Real;
impl World for Real {
    fn size(&self, s: &Source) -> Option<(u32, u32)> {
        s.size()
    }
    fn eyes(&self, s: &Source) -> Box<dyn Eyes> {
        Box::new(*s)
    }
    fn listen(&self, which: Which, heard: Heard, there: There) -> Option<Box<dyn Any + Send>> {
        Listen::new(which, heard, there).ok().map(|l| Box::new(l) as Box<dyn Any + Send>)
    }
    fn kind(&self) -> D3D_DRIVER_TYPE {
        D3D_DRIVER_TYPE_HARDWARE
    }
}

/// An engine and what it is for.
struct Run {
    id: u32,
    to: Sender<Msg>,
    source: Source,
    hear: Hear,
    replay: Option<Limits>,
    /// Until its file is made, which is a moment after it was told to stop.
    recording: bool,
    /// What is listened to. It can be less than there are tracks for.
    on: Hear,
    /// By [`Which`], like the ones below: devices that are not there.
    absent: [bool; 2],
    ears: [Option<Box<dyn Any + Send>>; 2],
    /// The source cannot be seen.
    lost: bool,
}
impl Run {
    fn silent(&self) -> Option<Which> {
        // Somebody speaks into it, so that is the one to know about first.
        [(self.on.microphone, Which::Microphone), (self.on.system, Which::System)].into_iter().find(|(on, w)| *on && self.absent[*w as usize]).map(|w| w.1)
    }
}

/// How long the bar says that something was saved.
const SAID: Duration = Duration::from_secs(8);

pub struct Live {
    world: Box<dyn World>,
    store: Arc<Mutex<Store>>,
    folder: PathBuf,
    show: Box<dyn Fn(&Face) + Send>,
    to: Sender<Ask>,
    asks: Receiver<Ask>,
    face: Face,
    runs: Vec<Run>,
    /// The one that `going` tells about. One that was stopped and still writes is not it any more.
    current: Option<u32>,
    threads: Vec<JoinHandle<()>>,
    next: u32,
    /// Files that are being read again.
    storing: usize,
    quitting: bool,
    said: Option<Instant>,
}

impl Live {
    pub fn new(world: Box<dyn World>, store: Arc<Mutex<Store>>, show: Box<dyn Fn(&Face) + Send>) -> (Live, Sender<Ask>) {
        let (to, asks) = channel();
        let folder = lock(&store).folder().to_path_buf();
        let l = Live { world, store, folder, show, to: to.clone(), asks, face: Face::default(), runs: vec![], current: None, threads: vec![], next: 0, storing: 0, quitting: false, said: None };
        (l, to)
    }

    /// Until it is told to end and all is written.
    pub fn run(mut self) {
        loop {
            let ask = match self.said {
                Some(t) => self.asks.recv_timeout(t.saturating_duration_since(Instant::now())),
                None => self.asks.recv().map_err(RecvTimeoutError::from),
            };
            match ask {
                Ok(a) => self.take(a),
                Err(RecvTimeoutError::Timeout) => (self.said, self.face.saved) = (None, None),
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tidy();
            if self.quitting && self.runs.is_empty() {
                // What they still had to say about their files is in the queue after this.
                self.threads.drain(..).for_each(|t| drop(t.join()));
                while let Ok(a) = self.asks.try_recv() {
                    self.take(a);
                }
                if self.storing == 0 {
                    return;
                }
            }
            (self.show)(&self.face);
        }
    }

    fn take(&mut self, a: Ask) {
        match a {
            Ask::Start(source, hear, answer) => {
                let r = self.start(source, hear);
                if let Err(why) = &r {
                    self.face.trouble = Some(why.clone());
                }
                answer(r);
            }
            Ask::Stop(answer) => answer(self.stop()),
            Ask::Pause(pause, answer) => answer(self.pause(pause)),
            Ask::Save(answer) => {
                let run = self.runs.iter().find(|r| r.replay.is_some());
                answer(match run {
                    Some(r) => {
                        let _ = r.to.send(Msg::Do(Do::Save(self.names("Replay"))));
                        Ok(())
                    }
                    None => Err("Instant replay is off.".into()),
                });
            }
            Ask::Set(s) => {
                self.face.no_card &= s.replay;
                let was = std::mem::replace(&mut self.face.settings, s).hear;
                // Whoever switches the microphone off means now, not after the recording. What was chosen for this one alone stays.
                for (from, to, which) in [(was.system, s.hear.system, Which::System), (was.microphone, s.hear.microphone, Which::Microphone)] {
                    if let Some(i) = self.running().filter(|_| from != to) {
                        self.listen(i, which, to);
                    }
                }
            }
            Ask::News(id, n) => self.news(id, n),
            Ask::There(id, which, on) => {
                if let Some(r) = self.runs.iter_mut().find(|r| r.id == id) {
                    r.absent[which as usize] = !on;
                }
            }
            Ask::Stored(r) => {
                self.storing -= 1;
                match r {
                    Ok(id) => self.saved(id),
                    Err(e) => self.face.trouble = Some(format!("The recording could not be read again: {e}")),
                }
            }
            Ask::New(id) => self.saved(id),
            Ask::Trouble(t) => self.face.trouble = t,
            Ask::Changed => {
                let gone = self.face.saved.is_some_and(|id| lock(&self.store).get(id).is_none());
                if gone {
                    (self.face.saved, self.said) = (None, None);
                }
            }
            Ask::Quit => {
                self.quitting = true;
                let _ = self.stop();
            }
        }
    }
    fn saved(&mut self, id: u64) {
        (self.face.saved, self.said) = (Some(id), Some(Instant::now() + SAID));
    }
    fn names(&self, what: &'static str) -> Names {
        let folder = self.folder.clone();
        Box::new(move || place(&folder, &name(what, now())))
    }

    fn start(&mut self, source: Source, hear: Hear) -> Result<(), String> {
        if self.quitting {
            return Err("Recording is ending.".into());
        }
        if self.face.going.is_some() {
            return Err("Something is being recorded already.".into());
        }
        // The replay looks at the same thing already, so it is only encoded once.
        let at = match self.runs.iter().position(|r| !r.recording && r.source == source && r.hear == hear) {
            Some(i) => i,
            None => {
                self.open(source, hear, false)?;
                self.runs.len() - 1
            }
        };
        let names = self.names("Recording");
        let r = &mut self.runs[at];
        r.recording = true;
        self.current = Some(r.id);
        let _ = r.to.send(Msg::Do(Do::Record(names)));
        self.face.trouble = None;
        (self.face.saved, self.said) = (None, None);
        self.face.going = Some(Going { since: now(), paused: None, lost: false, hear, silent: None });
        Ok(())
    }
    fn running(&self) -> Option<usize> {
        self.runs.iter().position(|r| Some(r.id) == self.current)
    }
    fn ended(&mut self, id: u32) {
        if self.current == Some(id) {
            (self.current, self.face.going) = (None, None);
        }
    }
    fn stop(&mut self) -> Result<(), String> {
        let Some(i) = self.running() else { return Err("Nothing is being recorded.".into()) };
        let _ = self.runs[i].to.send(Msg::Do(Do::Stop));
        self.ended(self.runs[i].id);
        Ok(())
    }
    fn pause(&mut self, pause: bool) -> Result<(), String> {
        let run = self.running().map(|i| &self.runs[i]);
        let (Some(r), Some(g)) = (run, &mut self.face.going) else { return Err("Nothing is being recorded.".into()) };
        match (pause, g.paused) {
            (true, None) => g.paused = Some(now().saturating_sub(g.since)),
            (false, Some(long)) => (g.since, g.paused) = (now() - long, None),
            _ => return Ok(()),
        }
        let _ = r.to.send(Msg::Do(if pause { Do::Pause } else { Do::Resume }));
        Ok(())
    }

    fn open(&mut self, source: Source, hear: Hear, card: bool) -> Result<(), String> {
        let (w, h) = self.world.size(&source).ok_or("It is not there any more.")?;
        let plan = Plan { shape: Shape::fit(w, h, 60), hear, kind: self.world.kind(), card };
        let id = self.next;
        self.next += 1;
        let (to, msgs) = channel();
        let (eyes, tell, back) = (self.world.eyes(&source), to.clone(), Mutex::new(self.to.clone()));
        let thread = std::thread::Builder::new().name("recording".into()).spawn(move || {
            let news = Arc::new(move |n| drop(lock(&back).send(Ask::News(id, n))));
            flow::run(Engine::new(plan, eyes, tell, news, flow::now()), msgs);
        });
        self.threads.push(thread.map_err(|e| e.to_string())?);
        self.runs.push(Run { id, to, source, hear, replay: None, recording: false, on: Hear::default(), absent: [false; 2], ears: [None, None], lost: false });
        for (on, which) in [(hear.system, Which::System), (hear.microphone, Which::Microphone)] {
            self.listen(self.runs.len() - 1, which, on);
        }
        Ok(())
    }
    /// Begins to listen, or ends it. Then the track goes on in silence. A track that was not there from the start cannot come later.
    fn listen(&mut self, i: usize, which: Which, on: bool) {
        let r = &mut self.runs[i];
        let (has, is) = match which {
            Which::System => (r.hear.system, &mut r.on.system),
            Which::Microphone => (r.hear.microphone, &mut r.on.microphone),
        };
        if !has || *is == on {
            return;
        }
        *is = on;
        r.absent[which as usize] = false;
        // Waits until nobody listens any more, which is at once.
        r.ears[which as usize] = None;
        if on {
            let (id, to, back) = (r.id, r.to.clone(), self.to.clone());
            let heard: Heard = Box::new(move |at, v| drop(to.send(Msg::Sound(which as usize, at, v))));
            r.ears[which as usize] = self.world.listen(which, heard, Box::new(move |on| drop(back.send(Ask::There(id, which, on)))));
        }
    }

    fn news(&mut self, id: u32, n: News) {
        let at = self.runs.iter().position(|r| r.id == id);
        let current = self.current == Some(id);
        match n {
            News::Rolling { .. } => {
                // The time begins with the first picture.
                if let Some(g) = self.face.going.as_mut().filter(|g| current && g.paused.is_none()) {
                    g.since = now();
                }
            }
            News::Lost | News::Found => {
                if let Some(i) = at {
                    self.runs[i].lost = matches!(n, News::Lost);
                }
            }
            News::Slept(t) => {
                if let Some(g) = self.face.going.as_mut().filter(|g| current && g.paused.is_none()) {
                    g.since += (t / 10_000) as u64;
                }
            }
            News::Gone => {
                // It has stopped by itself, and its file comes next.
                self.ended(id);
                if let Some(i) = at.filter(|i| !self.runs[*i].recording) {
                    self.close(i);
                }
            }
            News::NoCard => {
                self.face.no_card = true;
                if let Some(i) = at {
                    self.runs[i].replay = None;
                }
            }
            News::Nothing => self.face.trouble = Some("There is nothing to save yet.".into()),
            News::Made(m) => {
                if m.last {
                    if let Some(i) = at {
                        if m.why != Why::Asked {
                            // The engine does not know yet, and would take no other recording.
                            let _ = self.runs[i].to.send(Msg::Do(Do::Ended));
                        }
                        self.runs[i].recording = false;
                    }
                    self.ended(id);
                }
                self.made(m, "recorded");
            }
            News::Saved(m) => self.made(m, "saved"),
        }
    }
    fn made(&mut self, m: Made, what: &str) {
        self.face.trouble = match (m.why, &m.path) {
            (Why::Full, _) => Some("The disk is full, so the recording has ended.".into()),
            (Why::Disk, _) => Some("The disk could not be written to, so the recording has ended.".into()),
            (_, None) => Some(format!("Nothing was {what}.")),
            _ => None,
        };
        let Some(path) = m.path else { return };
        self.storing += 1;
        let (store, to) = (self.store.clone(), self.to.clone());
        std::thread::spawn(move || {
            let r = add(&store, &path);
            let _ = to.send(Ask::Stored(r));
        });
    }

    fn close(&mut self, i: usize) {
        let r = self.runs.remove(i);
        let _ = r.to.send(Msg::Do(Do::End));
        // Waits until nobody listens any more, which is at once.
        drop(r.ears);
    }
    /// Brings the replay to what is wanted, and lets go of what nobody needs.
    fn tidy(&mut self) {
        let s = self.face.settings;
        let want = s.replay && !self.face.no_card && !self.quitting;
        for i in (0..self.runs.len()).rev() {
            let r = &mut self.runs[i];
            let keep = want && r.replay.is_some();
            if r.replay.is_some() && !want {
                r.replay = None;
                let _ = r.to.send(Msg::Do(Do::Replay(None)));
            }
            if keep && r.hear == s.hear && r.replay != Some(s.limits) {
                r.replay = Some(s.limits);
                let _ = r.to.send(Msg::Do(Do::Replay(r.replay)));
            }
            // With other sound it begins anew, but not in the middle of a recording.
            if !r.recording && !(keep && r.hear == s.hear) {
                self.close(i);
            }
        }
        // Without a screen it is tried again with the next thing that happens.
        if want && self.runs.iter().all(|r| r.replay.is_none()) && self.open(Source::Main, s.hear, true).is_ok() {
            if let Some(r) = self.runs.last_mut() {
                r.replay = Some(s.limits);
                let _ = r.to.send(Msg::Do(Do::Replay(r.replay)));
            }
        }
        // It may have joined the replay, which has known this for long.
        if let (Some(i), Some(g)) = (self.running(), &mut self.face.going) {
            let r = &self.runs[i];
            (g.lost, g.hear, g.silent) = (r.lost, r.on, r.silent());
        }
        self.face.replay = self.runs.iter().any(|r| r.replay.is_some());
        self.threads.retain(|t| !t.is_finished());
    }
}
/// Reads a file that is there and puts it into the list.
pub fn add(store: &Mutex<Store>, path: &Path) -> Result<u64, String> {
    let r = Read::new(path).map_err(|e| e.to_string())?;
    Ok(lock(store).add(r).id)
}
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::tests::{Made as Screen, Shows};
    use crate::read::tests::Folder;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    /// A made-up screen, and devices that only say whether they are there.
    struct Stage {
        shows: Arc<Mutex<Shows>>,
        opened: Arc<Mutex<Vec<Source>>>,
        microphone: bool,
        card: bool,
        /// Whether each of them is listened to now.
        ears: Arc<Mutex<[bool; 2]>>,
    }
    struct Ear(Arc<Mutex<[bool; 2]>>, Which);
    impl Drop for Ear {
        fn drop(&mut self) {
            lock(&self.0)[self.1 as usize] = false;
        }
    }
    impl World for Stage {
        fn size(&self, _: &Source) -> Option<(u32, u32)> {
            Some((320, 180))
        }
        fn eyes(&self, s: &Source) -> Box<dyn Eyes> {
            lock(&self.opened).push(*s);
            Box::new(Screen(self.shows.clone()))
        }
        fn listen(&self, which: Which, _: Heard, there: There) -> Option<Box<dyn Any + Send>> {
            there(which == Which::System || self.microphone);
            lock(&self.ears)[which as usize] = true;
            Some(Box::new(Ear(self.ears.clone(), which)))
        }
        fn kind(&self) -> D3D_DRIVER_TYPE {
            if self.card {
                D3D_DRIVER_TYPE_HARDWARE
            } else {
                D3D_DRIVER_TYPE_WARP
            }
        }
    }
    struct Set {
        to: Sender<Ask>,
        faces: Receiver<Face>,
        last: Face,
        store: Arc<Mutex<Store>>,
        shows: Arc<Mutex<Shows>>,
        opened: Arc<Mutex<Vec<Source>>>,
        ears: Arc<Mutex<[bool; 2]>>,
        thread: JoinHandle<()>,
        _dir: Folder,
    }
    impl Set {
        fn new(name: &str, card: bool) -> Set {
            let dir = Folder::new(name);
            let store = Arc::new(Mutex::new(Store::open(&dir.0).unwrap()));
            let (say, faces) = channel();
            let shows = Arc::new(Mutex::new(Shows { at: flow::now(), ..Default::default() }));
            let opened = Arc::new(Mutex::new(vec![]));
            let ears = Arc::new(Mutex::new([false; 2]));
            let world = Stage { shows: shows.clone(), opened: opened.clone(), microphone: false, card, ears: ears.clone() };
            let (l, to) = Live::new(Box::new(world), store.clone(), Box::new(move |f| drop(say.send(f.clone()))));
            let thread = std::thread::spawn(move || l.run());
            Set { to, faces, last: Face::default(), store, shows, opened, ears, thread, _dir: dir }
        }
        fn ask(&self, a: impl FnOnce(Answer) -> Ask) -> Result<(), String> {
            let (say, hear) = channel();
            self.to.send(a(Box::new(move |r| drop(say.send(r))))).unwrap();
            hear.recv_timeout(Duration::from_secs(10)).unwrap()
        }
        fn until(&mut self, what: &str, f: impl Fn(&Face) -> bool) -> Face {
            while !f(&self.last) {
                self.last = self.faces.recv_timeout(Duration::from_secs(15)).unwrap_or_else(|_| panic!("{what} did not come: {:?}", self.last));
            }
            self.last.clone()
        }
        /// With the replay on. False if there is no encoder on the card.
        fn replay(&mut self, hear: Hear) -> bool {
            self.to.send(Ask::Set(Settings { replay: true, hear, ..Settings::default() })).unwrap();
            self.until("the replay", |f| f.replay || f.no_card);
            std::thread::sleep(Duration::from_millis(1500));
            self.to.send(Ask::Changed).unwrap();
            self.last = self.faces.try_iter().last().unwrap_or(self.last.clone());
            if self.last.no_card {
                eprintln!("no encoder on the card");
            }
            !self.last.no_card
        }
        fn end(self) -> Arc<Mutex<Store>> {
            self.to.send(Ask::Quit).unwrap();
            self.thread.join().unwrap();
            self.store
        }
    }
    const QUIET: Hear = Hear { system: false, microphone: false };

    #[test]
    fn a_recording_from_start_to_list() {
        let mut s = Set::new("live", false);
        assert!(s.ask(Ask::Stop).is_err());
        let both = Hear { system: true, microphone: true };
        s.ask(|a| Ask::Start(Source::Main, both, a)).unwrap();
        let f = s.until("the start", |f| f.going.as_ref().is_some_and(|g| g.silent.is_some()));
        assert_eq!(f.going.unwrap().silent, Some(Which::Microphone));
        assert!(s.ask(|a| Ask::Start(Source::Main, both, a)).is_err());
        std::thread::sleep(Duration::from_millis(1200));
        s.ask(|a| Ask::Pause(true, a)).unwrap();
        let long = s.until("the pause", |f| f.going.as_ref().is_some_and(|g| g.paused.is_some())).going.unwrap().paused.unwrap();
        std::thread::sleep(Duration::from_millis(700));
        s.ask(|a| Ask::Pause(false, a)).unwrap();
        let since = s.until("the rest", |f| f.going.as_ref().is_some_and(|g| g.paused.is_none())).going.unwrap().since;
        assert!((now() - since).abs_diff(long) < 300, "the pause does not count");
        s.ask(Ask::Stop).unwrap();
        let id = s.until("the file", |f| f.saved.is_some()).saved.unwrap();
        assert!(s.last.going.is_none() && s.last.trouble.is_none());
        let e = lock(&s.store).get(id).unwrap().clone();
        assert!((e.seconds - long as f64 / 1000.0).abs() < 0.5, "{} of {long}", e.seconds);
        let store = s.end();
        assert_eq!(lock(&store).newest().count(), 1);
    }
    #[test]
    fn a_recording_right_after_another_one_has_its_own_pill_and_stop() {
        let mut s = Set::new("live-again", false);
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        std::thread::sleep(Duration::from_millis(900));
        s.ask(Ask::Stop).unwrap();
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        let f = s.until("the first file", |f| f.saved.is_some());
        assert!(f.going.is_some(), "the second one goes on");
        assert!(s.ask(|a| Ask::Start(Source::Main, QUIET, a)).is_err());
        std::thread::sleep(Duration::from_millis(600));
        s.ask(Ask::Stop).unwrap();
        assert!(s.ask(Ask::Stop).is_err());
        let store = s.end();
        assert_eq!(lock(&store).newest().count(), 2);
    }
    #[test]
    fn a_microphone_that_is_switched_off_is_not_heard_any_more() {
        let mut s = Set::new("live-off", false);
        let both = Hear { system: true, microphone: true };
        // Chosen for this one alone: the setting says no all the time, and saying it again changes nothing.
        s.ask(|a| Ask::Start(Source::Main, both, a)).unwrap();
        s.to.send(Ask::Set(Settings { pick: Pick::Area, ..Settings::default() })).unwrap();
        let f = s.until("the setting", |f| f.settings.pick == Pick::Area);
        assert_eq!((f.going.unwrap().hear, *lock(&s.ears)), (both, [true, true]));
        for on in [true, false, true] {
            s.to.send(Ask::Set(Settings { hear: Hear { system: true, microphone: on }, ..Settings::default() })).unwrap();
            let f = s.until("the switch", |f| f.settings.hear.microphone == on);
            let g = f.going.unwrap();
            assert_eq!((g.hear.microphone, *lock(&s.ears)), (on, [true, on]));
            assert!(on || g.silent.is_none(), "nothing is missing");
        }
        s.end();
    }
    #[test]
    fn what_is_missing_is_known_when_a_recording_joins_the_replay() {
        let mut s = Set::new("live-join", true);
        let both = Hear { system: true, microphone: true };
        if !s.replay(both) {
            return;
        }
        s.ask(|a| Ask::Start(Source::Main, both, a)).unwrap();
        let f = s.until("the start", |f| f.going.is_some());
        assert_eq!(f.going.unwrap().silent, Some(Which::Microphone));
        assert_eq!(lock(&s.opened).len(), 1);
        s.end();
    }
    #[test]
    fn a_screen_that_is_lost_already_is_known_when_a_recording_joins_the_replay() {
        let mut s = Set::new("live-join-lost", true);
        lock(&s.shows).refuses = u32::MAX;
        s.to.send(Ask::Set(Settings { replay: true, hear: QUIET, ..Settings::default() })).unwrap();
        s.until("the replay", |f| f.replay);
        std::thread::sleep(Duration::from_millis(1500));
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        assert!(s.until("the start", |f| f.going.is_some()).going.unwrap().lost);
        lock(&s.shows).refuses = 0;
        s.until("the screen", |f| f.going.as_ref().is_some_and(|g| !g.lost));
        s.end();
    }
    #[test]
    fn a_replay_is_on_the_disk_when_all_has_ended() {
        let mut s = Set::new("live-save-quit", true);
        if !s.replay(Hear { system: true, microphone: false }) {
            return;
        }
        s.ask(Ask::Save).unwrap();
        let store = s.end();
        assert_eq!(lock(&store).newest().count(), 1);
    }
    #[test]
    fn nothing_is_lost_when_it_has_to_end() {
        let s = Set::new("live-quit", false);
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        std::thread::sleep(Duration::from_millis(900));
        let store = s.end();
        assert_eq!(lock(&store).newest().count(), 1);
    }
    #[test]
    fn a_window_that_closes_ends_its_recording() {
        let mut s = Set::new("live-gone", false);
        s.ask(|a| Ask::Start(Source::Window(7), QUIET, a)).unwrap();
        s.until("the start", |f| f.going.is_some());
        std::thread::sleep(Duration::from_millis(600));
        lock(&s.shows).gone = true;
        s.until("the file", |f| f.saved.is_some() && f.going.is_none());
        s.end();
    }
    #[test]
    fn the_replay_runs_beside_a_recording_and_shares_with_it() {
        let mut s = Set::new("live-replay", true);
        let on = Settings { replay: true, hear: QUIET, ..Settings::default() };
        s.to.send(Ask::Set(on)).unwrap();
        let f = s.until("the replay", |f| f.replay || f.no_card);
        std::thread::sleep(Duration::from_millis(1500));
        s.to.send(Ask::Changed).unwrap();
        let f = if f.no_card { f } else { s.faces.try_iter().last().unwrap_or(f) };
        if f.no_card {
            return eprintln!("no encoder on the card");
        }
        // The same source and the same sound: nothing else is opened.
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        s.ask(Ask::Save).unwrap();
        s.until("the replay as a file", |f| f.saved.is_some() && f.going.is_some());
        // Switched off, the recording goes on.
        s.to.send(Ask::Set(Settings { replay: false, ..on })).unwrap();
        s.until("the end of the replay", |f| !f.replay);
        assert!(s.ask(Ask::Save).is_err());
        s.ask(Ask::Stop).unwrap();
        s.until("the end", |f| f.going.is_none());
        let opened = s.opened.clone();
        let store = s.end();
        assert_eq!(lock(&opened).as_slice(), [Source::Main]);
        let files: Vec<_> = lock(&store).newest().map(|e| e.file.split(' ').next().unwrap().to_string()).collect();
        assert_eq!(files.len(), 2);
        assert!(files.contains(&"Replay".into()) && files.contains(&"Recording".into()));
    }
    #[test]
    fn a_replay_without_the_card_says_so() {
        let mut s = Set::new("live-card", false);
        s.to.send(Ask::Set(Settings { replay: true, hear: QUIET, ..Settings::default() })).unwrap();
        s.until("the news", |f| f.no_card && !f.replay);
        assert!(s.ask(Ask::Save).is_err());
        s.end();
    }
    #[test]
    fn settings_are_read_as_core_has_them() {
        let v = mantel_protocol::json!({ "source": "window", "sound": false, "microphone": true, "replay": true, "replay_seconds": "120", "replay_memory": "512" });
        let s = Settings::read(&v);
        assert_eq!(s, Settings { pick: Pick::Window, hear: Hear { system: false, microphone: true }, replay: true, limits: Limits { seconds: 120, bytes: 512 << 20 } });
        assert_eq!(Settings::read(&Value::Null), Settings::default());
        assert!(!Settings::default().replay);
        assert!(Pick::ALL.iter().all(|p| p.0.id() == p.1));
    }
}
