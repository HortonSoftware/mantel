//! What is being recorded and kept right now. One thread has all of it: whatever happens anywhere comes to it as an [`Ask`], in turn, and
//! after each it says how things look, as a [`Face`]. It sleeps in between.
use crate::clips::{self, Start};
use crate::flow::{self, Do, Engine, Eyes, Footing, Msg, Names, News, Plan};
use crate::footage::{Change, Footage, Kind, Limits as Bounds, Mark, Watch, FLOOR, RATE};
use crate::game::Game;
use crate::grab::{Sight, Source};
use crate::ring::Limits;
use crate::sound::{Heard, Input, Listen, State, There, Which};
use crate::store::{name, place, Read, Store};
use crate::tape::{Hear, Made, Why};
use crate::video::Shape;
use mantel_capture::store::now;
use mantel_protocol::Value;
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE};
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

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
    pub volume: u32,
    pub replay: bool,
    pub replay_fps: u32,
    pub limits: Limits,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { pick: Pick::Screen, hear: Hear { system: true, microphone: false }, volume: 100, replay: false, replay_fps: 60, limits: Limits::automatic(60) }
    }
}
impl Settings {
    /// As Core has them. What cannot be read is as if nobody had changed it.
    pub fn read(v: &Value) -> Settings {
        let d = Settings::default();
        let yes = |k: &str, or: bool| v[k].as_bool().unwrap_or(or);
        let one = |k: &str| v[k].as_str().and_then(|s| s.parse::<u32>().ok());
        let seconds = one("replay_seconds").unwrap_or(d.limits.seconds).clamp(10, 1200);
        let mut limits = Limits::automatic(seconds);
        if let Some(mb) = one("replay_memory") {
            limits.bytes = (mb.clamp(32, 4096) as usize) << 20;
        }
        Settings {
            pick: v["source"].as_str().and_then(Pick::read).unwrap_or(d.pick),
            hear: Hear { system: yes("sound", d.hear.system), microphone: yes("microphone", d.hear.microphone) },
            volume: v["microphone_volume"].as_u64().filter(|n| *n <= 200).map_or(d.volume, |n| n as u32),
            replay: yes("replay", d.replay),
            replay_fps: one("replay_fps").filter(|f| matches!(f, 60 | 120 | 144)).unwrap_or(d.replay_fps),
            limits,
        }
    }
}

/// How background recording is set.
#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    pub on: bool,
    /// How much of it is kept, in places of the footage and in bytes.
    pub long: u64,
    pub bytes: u64,
    pub bits: u32,
    pub fps: u32,
    /// The sound of the computer goes by the setting for all recordings.
    pub microphone: bool,
    /// Without one it is with the other data of the module.
    pub folder: Option<PathBuf>,
}
impl Default for Background {
    fn default() -> Self {
        Background { on: false, long: 2 * 3600 * RATE, bytes: 50 << 30, bits: 20_000_000, fps: 60, microphone: false, folder: None }
    }
}
impl Background {
    pub fn read(v: &Value) -> Background {
        let d = Background::default();
        let one = |k: &str| v[k].as_str().and_then(|s| s.parse::<f64>().ok()).filter(|n| n.is_finite());
        Background {
            on: v["background"].as_bool().unwrap_or(d.on),
            long: one("background_hours").map_or(d.long, |h| (h.clamp(0.1, 48.0) * 3600.0 * RATE as f64) as u64),
            bytes: one("background_size").map_or(d.bytes, |g| (g.clamp(1.0, 2000.0) as u64) << 30),
            bits: one("background_rate").map_or(d.bits, |m| (m.clamp(2.0, 100.0) * 1e6) as u32),
            fps: one("background_fps").map_or(d.fps, |f| f.clamp(10.0, 144.0) as u32),
            microphone: v["background_microphone"].as_bool().unwrap_or(d.microphone),
            folder: v["background_folder"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from),
        }
    }
    fn bounds(&self) -> Bounds {
        Bounds { long: self.long, bytes: self.bytes, floor: FLOOR }
    }
}
/// What background recording does now.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Back {
    #[default]
    Off,
    Runs,
    /// By the person, until the person wants it again.
    Paused,
    /// There is nothing to be seen: the screen is off or gone.
    Waits,
    /// The disk is nearly full.
    Full,
    Broken(String),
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
    pub devices: Vec<(String, String)>,
    pub device: String,
    pub going: Option<Going>,
    pub background: Background,
    pub back: Back,
    /// How many minutes of footage there are, if there is any.
    pub kept: Option<u64>,
    /// The replay is running. It can be switched on and not be running.
    pub replay: bool,
    pub no_card: bool,
    pub combined: bool,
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
    Devices,
    Device(String, Answer),
    News(u32, News),
    There(u32, Input, State),
    /// A file is in the store now, or it could not be read again.
    Stored(Result<u64, String>),
    /// A file came into the store in another way.
    New(u64),
    Background(Background),
    /// Both at once.
    All(Settings, Background),
    /// Pauses background recording or goes on with it. It stays paused when the program starts anew.
    Hold(bool, Answer),
    /// Puts a mark on the footage, at its time.
    Mark(Mark, Answer),
    /// Saves a part of the footage as a video, and says which ones came of it. It is in the list then.
    Clip(u64, u64, Clipped),
    /// Called when all up to now is in the footage, which otherwise comes about every ten seconds.
    Fresh(Box<dyn FnOnce() + Send>),
    /// Deletes all footage.
    Forget(Answer),
    /// The last seconds up to this place are to be saved.
    Upto(u64),
    Clipped(Result<Vec<u64>, String>),
    /// The footage is different, and whether there is more of it.
    Kept(bool),
    /// All screens are off, or on again.
    Dark(bool),
    /// Something went wrong elsewhere, or works again.
    Trouble(Option<String>),
    /// The files are different.
    Changed,
    Quit,
}

/// Hears which videos came of a clip.
pub type Clipped = Box<dyn FnOnce(Result<Vec<u64>, String>) + Send>;
/// The footage, for whoever shows it. None as long as there is none.
pub type Shelf = Arc<Mutex<Option<Footage>>>;

/// What pictures and sound come from. Another one is there for tests.
pub trait World: Send {
    fn size(&self, s: &Source) -> Option<(u32, u32)>;
    fn eyes(&self, s: &Source, fps: u32) -> Box<dyn Eyes>;
    fn listen(&self, input: Input, heard: Heard, there: There) -> Option<Box<dyn Any + Send>>;
    fn game(&self, _: Option<Game>) -> Option<Game> {
        None
    }
    fn devices(&self) -> Vec<(String, String)> {
        vec![]
    }
    fn kind(&self) -> D3D_DRIVER_TYPE;
    /// Says whether the screens are off, now and whenever that changes, until what it gives back is dropped.
    fn dark(&self, _: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any + Send>> {
        None
    }
    /// Which screen is the main one, and how large it is. None if that cannot be known.
    fn main(&self) -> Option<(isize, u32, u32)> {
        None
    }
    /// How much room there is on a disk.
    fn free(&self) -> Box<dyn Fn(&Path) -> u64 + Send> {
        Box::new(|dir| crate::tape::free(&dir.join("x")))
    }
}
pub struct Real;
impl World for Real {
    fn size(&self, s: &Source) -> Option<(u32, u32)> {
        s.size()
    }
    fn eyes(&self, s: &Source, fps: u32) -> Box<dyn Eyes> {
        Box::new(Sight { source: *s, fps })
    }
    fn listen(&self, input: Input, heard: Heard, there: There) -> Option<Box<dyn Any + Send>> {
        Listen::new(input, heard, there).ok().map(|l| Box::new(l) as Box<dyn Any + Send>)
    }
    fn game(&self, previous: Option<Game>) -> Option<Game> {
        crate::game::detect(previous)
    }
    fn devices(&self) -> Vec<(String, String)> {
        crate::sound::microphones().unwrap_or_default()
    }
    fn kind(&self) -> D3D_DRIVER_TYPE {
        D3D_DRIVER_TYPE_HARDWARE
    }
    fn main(&self) -> Option<(isize, u32, u32)> {
        crate::grab::main()
    }
    fn dark(&self, tell: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any + Send>> {
        Screens::new(tell).map(|s| Box::new(s) as Box<dyn Any + Send>)
    }
}
type Tell = Box<dyn Fn(bool) + Send + Sync>;
/// Hears from Windows when the screens go off.
struct Screens {
    at: isize,
    /// Windows has its address.
    tell: *mut Tell,
}
unsafe impl Send for Screens {}
impl Screens {
    fn new(tell: Tell) -> Option<Screens> {
        let tell = Box::into_raw(Box::new(tell));
        let how = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(screens), Context: tell as _ };
        let mut at = std::ptr::null_mut();
        let done = unsafe { PowerSettingRegisterNotification(&GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_CALLBACK, HANDLE(&how as *const _ as _), &mut at) };
        if done.is_err() {
            drop(unsafe { Box::from_raw(tell) });
            return None;
        }
        Some(Screens { at: at as isize, tell })
    }
}
impl Drop for Screens {
    fn drop(&mut self) {
        unsafe {
            // If Windows keeps it, it may still call.
            if PowerSettingUnregisterNotification(HPOWERNOTIFY(self.at)).is_ok() {
                drop(Box::from_raw(self.tell));
            }
        }
    }
}
unsafe extern "system" fn screens(tell: *const core::ffi::c_void, what: u32, with: *const core::ffi::c_void) -> u32 {
    if what == windows::Win32::UI::WindowsAndMessaging::PBT_POWERSETTINGCHANGE && !tell.is_null() && !with.is_null() {
        let s = unsafe { &*(with as *const POWERBROADCAST_SETTING) };
        if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
            // 0 is off, 1 is on and 2 is dimmed.
            unsafe { (*(tell as *const Tell))(s.Data[0] == 0) };
        }
    }
    0
}

/// Says up to where the footage goes when it is dropped, so that it is said in any case. 0 is nothing.
struct End(Sender<Ask>, u64);
impl End {
    fn is(&mut self, at: u64) {
        self.1 = at;
    }
}
impl Drop for End {
    fn drop(&mut self) {
        let _ = self.0.send(Ask::Upto(self.1));
    }
}

/// What footage is made like.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Like {
    hear: Hear,
    fps: u32,
    bits: u32,
}

/// An engine and what it is for.
struct Run {
    id: u32,
    to: Sender<Msg>,
    source: Source,
    hear: Hear,
    replay: Option<Limits>,
    footage: Option<Like>,
    /// What its pictures get: how many a second, and how many bits. None is the usual for the size.
    fps: u32,
    bits: Option<u32>,
    size: (u32, u32),
    /// The main screen when it began.
    main: Option<(isize, u32, u32)>,
    /// Until its file is made, which is a moment after it was told to stop.
    recording: bool,
    /// What is listened to. It can be less than there are tracks for.
    on: Hear,
    /// By [`Which`]. A single listener owns both halves of computer sound.
    inputs: [Option<Input>; 2],
    state: [State; 2],
    ears: [Option<Box<dyn Any + Send>>; 2],
    /// The source cannot be seen.
    lost: bool,
}
impl Run {
    fn silent(&self) -> Option<Which> {
        // Somebody speaks into it, so that is the one to know about first.
        [Which::Microphone, Which::System].into_iter().find(|w| self.state[*w as usize] == State::Missing)
    }
}

impl Run {
    /// Whether what it encodes is good enough for a recording.
    fn fits(&self) -> bool {
        self.fps >= 60 && self.bits.is_none_or(|b| b >= Shape::fit(self.size.0, self.size.1, 60).bits())
    }
}
/// It is there while background recording is paused by the person.
const HOLD: &str = "background.paused";
/// Dynamic choices live in the module. Core's manifest only offers fixed choices.
const DEVICE: &str = "microphone.id";
/// After this long it is tried again to write footage. Windows tells nobody when there is room on a disk.
const AGAIN: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(30) };

/// Something else can have all of its encoders for a moment, so that is tried again too, less and less often.
const NO_CARD: &str = "Background recording needs a graphics card that encodes video.";

/// How long the bar says that something was saved.
const SAID: Duration = Duration::from_secs(8);

pub struct Live {
    world: Box<dyn World>,
    game: Option<Game>,
    scan: Option<Instant>,
    volume: Arc<AtomicU32>,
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
    /// Where background recording has its things. It needs this.
    data: Option<PathBuf>,
    shelf: Shelf,
    /// The folder in which that is.
    root: PathBuf,
    kept: Option<Watch>,
    /// The settings have come once. From then on switching it on is what the person does.
    told: bool,
    paused: bool,
    dark: bool,
    screens: Option<Box<dyn Any + Send>>,
    /// It cannot be written at the moment, and when that is tried again.
    held: Option<(Back, Instant)>,
    /// How often in turn there was no encoder on the card for it.
    misses: u32,
}

impl Live {
    pub fn new(world: Box<dyn World>, store: Arc<Mutex<Store>>, show: Box<dyn Fn(&Face) + Send>) -> (Live, Sender<Ask>) {
        let (to, asks) = channel();
        let folder = lock(&store).folder().to_path_buf();
        let l = Live {
            world,
            game: None,
            scan: None,
            volume: Arc::new(AtomicU32::new(Settings::default().volume)),
            store,
            folder,
            show,
            to: to.clone(),
            asks,
            face: Face::default(),
            runs: vec![],
            current: None,
            threads: vec![],
            next: 0,
            storing: 0,
            quitting: false,
            said: None,
            data: None,
            shelf: Shelf::default(),
            root: PathBuf::new(),
            kept: None,
            told: false,
            paused: false,
            dark: false,
            screens: None,
            held: None,
            misses: 0,
        };
        (l, to)
    }
    /// With this folder for its data it can record in the background too.
    pub fn with(mut self, data: &Path) -> Live {
        self.paused = data.join(HOLD).exists();
        self.face.device = std::fs::read_to_string(data.join(DEVICE)).unwrap_or_default();
        self.data = Some(data.to_path_buf());
        self
    }
    pub fn shelf(&self) -> Shelf {
        self.shelf.clone()
    }

    /// Until it is told to end and all is written.
    pub fn run(mut self) {
        loop {
            let ask = match self.said.into_iter().chain(self.held.as_ref().map(|h| h.1)).chain(self.scan).min() {
                Some(t) => self.asks.recv_timeout(t.saturating_duration_since(Instant::now())),
                None => self.asks.recv().map_err(RecvTimeoutError::from),
            };
            match ask {
                Ok(a) => self.take(a),
                Err(RecvTimeoutError::Timeout) => {
                    if self.scan.is_some_and(|t| t <= Instant::now()) && !self.detect() {
                        // No need to publish the same panel again on every poll.
                        continue;
                    }
                    if self.said.is_some_and(|t| t <= Instant::now()) {
                        (self.said, self.face.saved) = (None, None);
                    }
                    self.again();
                }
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

    fn detect(&mut self) -> bool {
        let old = self.game;
        self.game = self.world.game(old);
        self.scan = Some(Instant::now() + Duration::from_millis(500));
        self.game != old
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
            Ask::Save(answer) if !self.face.replay && self.runs.iter().any(|r| r.footage.is_some()) => {
                let mut end = End(self.to.clone(), 0);
                self.cut(Box::new(move |at| end.is(at)));
                self.storing += 1;
                answer(Ok(()));
            }
            Ask::Upto(to) => {
                self.storing -= 1;
                let footage = lock(&self.shelf).clone();
                match footage.and_then(|f| f.back(to, self.face.settings.limits.seconds)).filter(|from| *from < to) {
                    Some(from) => self.clip(from, to, Start::Key, "Replay", Box::new(|_| {})),
                    None => self.face.trouble = Some("There is nothing to save yet.".into()),
                }
            }
            Ask::Clip(from, to, answer) => self.clip(from, to, Start::Exact, "Clip", answer),
            Ask::Clipped(r) => {
                self.storing -= 1;
                match r {
                    Ok(ids) => {
                        self.face.trouble = None;
                        ids.last().into_iter().for_each(|id| self.saved(*id));
                    }
                    Err(e) => self.face.trouble = Some(format!("The clip could not be saved: {e}")),
                }
            }
            Ask::Fresh(ready) => self.cut(Box::new(move |_| ready())),
            Ask::Mark(m, answer) => {
                let run = self.runs.iter().find(|r| r.footage.is_some() && !r.lost);
                answer(match run {
                    Some(r) => {
                        // The clock of the pictures at that moment.
                        let at = flow::now() - (now() as i64 - m.time as i64) * 10_000;
                        let _ = r.to.send(Msg::Do(Do::Mark(at, m)));
                        Ok(())
                    }
                    None => Err("Nothing is being recorded in the background.".into()),
                });
            }
            Ask::Forget(answer) => {
                let went = move |r: std::io::Result<()>| answer(r.map_err(|e| e.to_string()));
                let run = self.runs.iter().find(|r| r.footage.is_some());
                let footage = lock(&self.shelf).clone();
                match (run, footage) {
                    (Some(r), _) => drop(r.to.send(Msg::Do(Do::Forget(Box::new(went))))),
                    (None, Some(f)) => went(f.clear()),
                    _ => went(Ok(())),
                }
            }
            Ask::Background(b) => {
                if self.told && b.on && !self.face.background.on && self.paused {
                    let _ = self.hold(false);
                }
                self.told = true;
                if b != self.face.background {
                    (self.held, self.misses) = (None, 0);
                }
                self.face.background = b;
                self.stock();
            }
            Ask::All(s, b) => {
                self.take(Ask::Set(s));
                self.take(Ask::Background(b));
            }
            Ask::Hold(on, answer) => answer(match self.face.background.on {
                true => self.hold(on),
                false => Err("Background recording is off.".into()),
            }),
            Ask::Dark(d) => self.dark = d,
            Ask::Kept(more) if more => self.works(),
            Ask::Kept(_) => {}
            Ask::Save(answer) => {
                let run = self.runs.iter().find(|r| r.replay.is_some());
                answer(match run {
                    Some(r) => {
                        let _ = r.to.send(Msg::Do(Do::Save(self.names("Replay"))));
                        Ok(())
                    }
                    None if self.face.background.on => Err("Nothing is being kept at the moment.".into()),
                    None => Err("Instant replay is off.".into()),
                });
            }
            Ask::Devices => self.face.devices = self.world.devices(),
            Ask::Device(id, answer) => answer(self.microphone(id)),
            Ask::Set(s) => {
                self.volume.store(s.volume, std::sync::atomic::Ordering::Relaxed);
                self.face.no_card &= s.replay && self.face.settings.replay_fps == s.replay_fps;
                let was = std::mem::replace(&mut self.face.settings, s).hear;
                // Whoever switches the microphone off means now, not after the recording. What was chosen for this one alone stays.
                for (from, to, which) in [(was.system, s.hear.system, Which::System), (was.microphone, s.hear.microphone, Which::Microphone)] {
                    if let Some(i) = self.running().filter(|_| from != to) {
                        self.listen(i, which, to);
                    }
                }
            }
            Ask::News(id, n) => self.news(id, n),
            Ask::There(id, input, state) => {
                let slot = input.which() as usize;
                if let Some(r) = self.runs.iter_mut().find(|r| r.id == id && r.inputs[slot].as_ref() == Some(&input)) {
                    r.state[slot] = state;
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
    fn microphone(&mut self, id: String) -> Result<(), String> {
        if !id.is_empty() && !self.face.devices.iter().any(|d| d.0 == id) {
            return Err("That microphone is not connected.".into());
        }
        let data = self.data.as_ref().ok_or("There is no settings folder.")?;
        let new = data.join("microphone.new");
        std::fs::write(&new, &id).and_then(|()| std::fs::rename(&new, data.join(DEVICE))).map_err(|e| format!("The microphone choice could not be saved. {e}"))?;
        self.face.device = id;
        Ok(())
    }
    fn names(&self, what: &'static str) -> Names {
        let folder = self.folder.clone();
        Box::new(move || place(&folder, &name(what, now())))
    }

    /// Everything up to now goes into the footage, and then whoever asked is told up to where that is.
    fn cut(&self, told: crate::reel::Told) {
        match self.runs.iter().find(|r| r.footage.is_some()) {
            Some(r) => drop(r.to.send(Msg::Do(Do::Cut(told)))),
            None => told(lock(&self.shelf).as_ref().and_then(|f| f.list().sessions.last().map(|s| s.to)).unwrap_or(0)),
        }
    }
    /// Saves a part of the footage in the folder of the videos, and puts a mark where it ends.
    fn clip(&mut self, from: u64, to: u64, start: Start, what: &'static str, answer: Clipped) {
        let Some(footage) = lock(&self.shelf).clone() else { return answer(Err("There is no footage.".into())) };
        self.storing += 1;
        let (store, back, folder) = (self.store.clone(), self.to.clone(), self.folder.clone());
        std::thread::spawn(move || {
            let made = clips::save(&footage, from, to, start, &folder, &name(what, now())).map_err(|e| e.to_string());
            let r = made.and_then(|all| {
                all.into_iter()
                    .map(|s| {
                        let id = add(&store, &s.path)?;
                        let _ = footage.mark(Mark::new(Kind::Clip, now(), Some(s.path.to_string_lossy().into_owned())), s.to.saturating_sub(1));
                        Ok(id)
                    })
                    .collect::<Result<Vec<u64>, String>>()
            });
            answer(r.clone());
            let _ = back.send(Ask::Clipped(r));
        });
    }

    fn hold(&mut self, on: bool) -> Result<(), String> {
        let Some(data) = &self.data else { return Err("Background recording is off.".into()) };
        let path = data.join(HOLD);
        self.paused = on;
        // Whoever goes on with it means now.
        (self.held, self.misses) = (None, 0);
        let done = match on {
            true => std::fs::write(&path, b""),
            false => std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        done.map_err(|e| format!("This could not be kept for the next start: {e}"))
    }
    /// Has the footage of the folder that is set ready, if there is any, and sees to its limits.
    fn stock(&mut self) {
        let Some(data) = &self.data else { return };
        let root = self.face.background.folder.clone().unwrap_or_else(|| data.join("footage"));
        let there = lock(&self.shelf).clone();
        if let Some(f) = there {
            if root == self.root {
                return f.limit(self.face.background.bounds());
            }
            // Whoever still writes to it finishes that first.
            self.runs.iter_mut().filter(|r| r.footage.is_some()).for_each(stop_footage);
            (*lock(&self.shelf), self.kept) = (None, None);
            f.retire();
        }
        self.root = root;
        if Footage::is_in(&self.root) {
            // If that fails and it is wanted, it is said then.
            let _ = self.shelve();
        }
    }
    fn shelve(&mut self) -> Result<Footage, String> {
        if let Some(f) = lock(&self.shelf).clone() {
            return Ok(f);
        }
        match (&self.face.background.folder, &self.data) {
            (None, Some(_)) => std::fs::create_dir_all(&self.root).map_err(|e| e.to_string())?,
            _ if !mantel_protocol::files::on_drive(&self.root) || !self.root.is_dir() => return Err("The folder for the footage is not there.".into()),
            _ => {}
        }
        let f = Footage::open_with(&self.root, self.face.background.bounds(), self.world.free()).map_err(|e| e.to_string())?;
        let to = Mutex::new(self.to.clone());
        self.kept = Some(f.watch(move |c| drop(lock(&to).send(Ask::Kept(matches!(c, Change::Added(_)))))));
        *lock(&self.shelf) = Some(f.clone());
        Ok(f)
    }
    /// Tries again to write footage if it is time.
    fn again(&mut self) {
        let Some((why, at)) = &self.held else { return };
        if *at > Instant::now() {
            return;
        }
        // Nothing has to make room for what is not wanted now.
        let full = *why == Back::Full && !self.paused && lock(&self.shelf).as_ref().is_some_and(|f| !f.room(true));
        self.held = full.then(|| (Back::Full, Instant::now() + AGAIN));
    }
    /// There is new footage. That is also the time to see whether it still shows the main screen: nobody is woken for that alone.
    fn works(&mut self) {
        let main = self.world.main();
        let Some(r) = self.runs.iter_mut().find(|r| r.footage.is_some()) else { return };
        (self.misses, self.face.no_card) = (0, false);
        if !r.recording && r.main.is_some() && main.is_some() && r.main != main {
            stop_footage(r);
        }
    }
    fn cannot(&mut self, why: Back) {
        self.held = Some((why, Instant::now() + AGAIN));
    }

    fn start(&mut self, source: Source, hear: Hear) -> Result<(), String> {
        if self.quitting {
            return Err("Recording is ending.".into());
        }
        if self.face.going.is_some() {
            return Err("Something is being recorded already.".into());
        }
        if hear.system && self.scan.is_none() {
            self.detect();
        }
        // The replay looks at the same thing already, so it is only encoded once.
        let at = match self.runs.iter().position(|r| !r.recording && r.source == source && r.hear == hear && r.fits()) {
            Some(i) => i,
            None => {
                self.open(source, hear, false, 60, None)?;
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

    fn open(&mut self, source: Source, hear: Hear, card: bool, fps: u32, bits: Option<u32>) -> Result<(), String> {
        let main = self.world.main().filter(|_| source == Source::Main);
        let (w, h) = self.world.size(&source).ok_or("It is not there any more.")?;
        let plan = Plan { shape: Shape::fit(w, h, fps), bits, hear, kind: self.world.kind(), card };
        let id = self.next;
        self.next += 1;
        let (to, msgs) = channel();
        let (eyes, tell, back) = (self.world.eyes(&source, fps), to.clone(), Mutex::new(self.to.clone()));
        let thread = std::thread::Builder::new().name("recording".into()).spawn(move || {
            let news = Arc::new(move |n| drop(lock(&back).send(Ask::News(id, n))));
            flow::run(Engine::new(plan, eyes, tell, news, flow::now()), msgs);
        });
        self.threads.push(thread.map_err(|e| e.to_string())?);
        self.runs.push(Run {
            id,
            to,
            source,
            hear,
            replay: None,
            footage: None,
            fps,
            bits,
            size: (w, h),
            main,
            recording: false,
            on: Hear::default(),
            inputs: [None, None],
            state: [State::On; 2],
            ears: [None, None],
            lost: false,
        });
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
        let slot = which as usize;
        let input = (has && on).then(|| match which {
            Which::System => Input::Computer(self.game.map(|g| g.pid)),
            Which::Microphone => Input::Microphone(self.face.device.clone()),
        });
        if r.inputs[slot] == input {
            return;
        }
        *is = input.is_some();
        r.inputs[slot] = input.clone();
        r.state[slot] = State::On;
        // Waits until nobody listens any more, which is at once.
        r.ears[slot] = None;
        if let Some(input) = input {
            let (id, to, back) = (r.id, r.to.clone(), self.to.clone());
            let volume = self.volume.clone();
            let heard: Heard = Box::new(move |lane, at, mut v| {
                if which == Which::Microphone {
                    crate::sound::gain(&mut v, volume.load(std::sync::atomic::Ordering::Relaxed));
                }
                let _ = to.send(Msg::Sound(lane, at, v));
            });
            r.ears[slot] = self.world.listen(input.clone(), heard, Box::new(move |state| drop(back.send(Ask::There(id, input.clone(), state)))));
            if r.ears[slot].is_none() {
                r.state[slot] = State::Missing;
            }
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
                let Some(r) = at.map(|i| &mut self.runs[i]) else { return };
                self.face.no_card |= r.replay.take().is_some();
                if r.footage.is_some() {
                    stop_footage(r);
                    self.held = Some((Back::Broken(NO_CARD.into()), Instant::now() + AGAIN * (1 << self.misses.min(5))));
                    self.misses += 1;
                }
            }
            News::NoFootage(e) => {
                if let Some(i) = at {
                    stop_footage(&mut self.runs[i]);
                }
                let full = matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded);
                self.cannot(if full { Back::Full } else { Back::Broken(format!("The footage could not be written: {e}")) });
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
        let b = &self.face.background;
        let background = b.on && self.data.is_some();
        let like = Like { hear: Hear { system: s.hear.system, microphone: b.microphone }, fps: b.fps, bits: b.bits };
        if background != self.screens.is_some() {
            self.screens = None;
            self.dark = false;
            if background {
                let to = Mutex::new(self.to.clone());
                // If Windows does not say it, the screens are always on.
                let told = self.world.dark(Box::new(move |d| drop(lock(&to).send(Ask::Dark(d)))));
                self.screens = Some(told.unwrap_or_else(|| Box::new(())));
            }
        }
        let on = background && !self.paused && !self.dark && !self.quitting;
        if on && self.held.is_none() {
            match self.shelve() {
                Ok(f) if f.room(false) => {}
                Ok(_) => self.cannot(Back::Full),
                Err(e) => self.cannot(Back::Broken(e)),
            }
        }
        let keeps = (on && self.held.is_none()).then_some(like);
        let replay = s.replay && !self.face.no_card && !self.quitting && !(background && (self.paused || self.dark));
        let watch = replay || keeps.is_some_and(|l| l.hear.system) || self.runs.iter().any(|r| r.recording && r.on.system);
        if !watch {
            (self.game, self.scan) = (None, None);
        } else if self.scan.is_none_or(|t| t <= Instant::now()) {
            self.detect();
        }
        let source = self.game.map_or(Source::Main, |g| Source::display(g.area));
        // Background footage still covers the main display. A game elsewhere needs its own replay.
        let want = replay && (keeps.is_none_or(|l| l.fps != s.replay_fps) || source != Source::Main);
        for i in (0..self.runs.len()).rev() {
            let r = &mut self.runs[i];
            let keep = want && r.replay.is_some() && r.fps == s.replay_fps && (!r.recording || r.source == source);
            if r.replay.is_some() && !keep {
                r.replay = None;
                let _ = r.to.send(Msg::Do(Do::Replay(None)));
            }
            if keep && r.source != source {
                r.source = source;
                let _ = r.to.send(Msg::Do(Do::Follow(self.world.eyes(&source, r.fps))));
            }
            if r.footage.is_some() && r.footage != keeps {
                stop_footage(r);
            }
            if keep && r.hear == s.hear && r.replay != Some(s.limits) {
                r.replay = Some(s.limits);
                let _ = r.to.send(Msg::Do(Do::Replay(r.replay)));
            }
            // With other sound it begins anew, but not in the middle of a recording.
            if !r.recording && r.footage.is_none() && !(keep && r.hear == s.hear) {
                self.close(i);
            }
        }
        if let Some(l) = keeps {
            match self.runs.iter().position(|r| r.footage.is_some()) {
                Some(i) if !self.runs[i].recording => {
                    // A recording that was with it may have switched something off.
                    for (on, which) in [(l.hear.system, Which::System), (l.hear.microphone, Which::Microphone)] {
                        self.listen(i, which, on);
                    }
                }
                Some(_) => {}
                None => {
                    let footage = lock(&self.shelf).clone();
                    if let (Some(footage), Ok(())) = (footage, self.open(Source::Main, l.hear, true, l.fps, Some(l.bits))) {
                        if let Some(r) = self.runs.last_mut() {
                            r.footage = Some(l);
                            let wall = Box::new(|t: i64| (now() as i64 - (flow::now() - t) / 10_000).max(0) as u64);
                            let _ = r.to.send(Msg::Do(Do::Footage(Some(Footing { footage, wall }))));
                        }
                    }
                }
            }
        }
        // Without a screen it is tried again with the next thing that happens.
        if want && self.runs.iter().all(|r| r.replay.is_none()) && self.open(source, s.hear, true, s.replay_fps, None).is_ok() {
            if let Some(r) = self.runs.last_mut() {
                r.replay = Some(s.limits);
                let _ = r.to.send(Msg::Do(Do::Replay(r.replay)));
            }
        }
        // A new game or microphone changes only its own listener. All tracks and clocks stay in place.
        for i in 0..self.runs.len() {
            let on = self.runs[i].on;
            self.listen(i, Which::System, on.system);
            self.listen(i, Which::Microphone, on.microphone);
        }
        self.face.combined = self.runs.iter().any(|r| r.state[Which::System as usize] == State::Combined);
        // It may have joined the replay, which has known this for long.
        if let (Some(i), Some(g)) = (self.running(), &mut self.face.going) {
            let r = &self.runs[i];
            (g.lost, g.hear, g.silent) = (r.lost, r.on, r.silent());
        }
        self.face.replay = self.runs.iter().any(|r| r.replay.is_some());
        self.face.back = match self.runs.iter().find(|r| r.footage.is_some()) {
            _ if !background => Back::Off,
            _ if self.paused => Back::Paused,
            Some(r) if !r.lost => Back::Runs,
            _ => self.held.as_ref().map_or(Back::Waits, |h| h.0.clone()),
        };
        self.face.kept = lock(&self.shelf).as_ref().map(|f| f.long()).filter(|l| *l > 0).map(|l| l / RATE / 60);
        self.threads.retain(|t| !t.is_finished());
    }
}
fn stop_footage(r: &mut Run) {
    if r.footage.take().is_some() {
        let _ = r.to.send(Msg::Do(Do::Footage(None)));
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
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    /// A made-up screen, and devices that only say whether they are there.
    #[derive(Default)]
    struct Stage {
        game: Arc<Mutex<Option<Game>>>,
        rates: Arc<Mutex<Vec<u32>>>,
        shows: Arc<Mutex<Shows>>,
        opened: Arc<Mutex<Vec<Source>>>,
        microphone: bool,
        card: Arc<AtomicBool>,
        main: Arc<Mutex<(isize, u32, u32)>>,
        /// Whether each of them is listened to now.
        ears: Arc<Mutex<[bool; 2]>>,
        free: Arc<AtomicU64>,
        /// Says that the screens are off.
        dark: Arc<Mutex<Option<Tell>>>,
    }
    struct Ear(Arc<Mutex<[bool; 2]>>, Which);
    impl Drop for Ear {
        fn drop(&mut self) {
            lock(&self.0)[self.1 as usize] = false;
        }
    }
    impl World for Stage {
        fn game(&self, _: Option<Game>) -> Option<Game> {
            *lock(&self.game)
        }
        fn size(&self, _: &Source) -> Option<(u32, u32)> {
            let m = *lock(&self.main);
            Some((m.1, m.2))
        }
        fn main(&self) -> Option<(isize, u32, u32)> {
            Some(*lock(&self.main))
        }
        fn eyes(&self, s: &Source, fps: u32) -> Box<dyn Eyes> {
            lock(&self.opened).push(*s);
            lock(&self.rates).push(fps);
            Box::new(Screen(self.shows.clone()))
        }
        fn listen(&self, input: Input, _: Heard, there: There) -> Option<Box<dyn Any + Send>> {
            let which = input.which();
            there(if which == Which::System || self.microphone { State::On } else { State::Missing });
            lock(&self.ears)[which as usize] = true;
            Some(Box::new(Ear(self.ears.clone(), which)))
        }
        fn kind(&self) -> D3D_DRIVER_TYPE {
            if self.card.load(Ordering::Relaxed) {
                D3D_DRIVER_TYPE_HARDWARE
            } else {
                D3D_DRIVER_TYPE_WARP
            }
        }
        fn dark(&self, tell: Box<dyn Fn(bool) + Send + Sync>) -> Option<Box<dyn Any + Send>> {
            *lock(&self.dark) = Some(tell);
            None
        }
        fn free(&self) -> Box<dyn Fn(&Path) -> u64 + Send> {
            let f = self.free.clone();
            // What is deleted is free again.
            Box::new(move |dir| f.load(Ordering::Relaxed).saturating_sub(std::fs::read_dir(dir).unwrap().flatten().map(|e| e.metadata().map_or(0, |m| m.len())).sum()))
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
        free: Arc<AtomicU64>,
        dark: Arc<Mutex<Option<Tell>>>,
        shelf: Shelf,
        card: Arc<AtomicBool>,
        main: Arc<Mutex<(isize, u32, u32)>>,
        dir: Folder,
    }
    impl Set {
        fn new(name: &str, card: bool) -> Set {
            Set::of(Folder::new(name), card)
        }
        fn of(dir: Folder, card: bool) -> Set {
            let store = Arc::new(Mutex::new(Store::open(&dir.0).unwrap()));
            let (free, dark) = (Arc::new(AtomicU64::new(u64::MAX)), Arc::new(Mutex::new(None)));
            let (say, faces) = channel();
            let shows = Arc::new(Mutex::new(Shows { at: flow::now(), ..Default::default() }));
            let opened = Arc::new(Mutex::new(vec![]));
            let ears = Arc::new(Mutex::new([false; 2]));
            let (card, main) = (Arc::new(AtomicBool::new(card)), Arc::new(Mutex::new((1, 320, 180))));
            let world = Stage { shows: shows.clone(), opened: opened.clone(), card: card.clone(), main: main.clone(), ears: ears.clone(), free: free.clone(), dark: dark.clone(), ..Stage::default() };
            let (l, to) = Live::new(Box::new(world), store.clone(), Box::new(move |f| drop(say.send(f.clone()))));
            let l = l.with(&dir.0);
            let shelf = l.shelf();
            let thread = std::thread::spawn(move || l.run());
            Set { to, faces, last: Face::default(), store, shows, opened, ears, thread, free, dark, shelf, card, main, dir }
        }
        fn ask(&self, a: impl FnOnce(Answer) -> Ask) -> Result<(), String> {
            let (say, hear) = channel();
            self.to.send(a(Box::new(move |r| drop(say.send(r))))).unwrap();
            hear.recv_timeout(Duration::from_secs(10)).unwrap()
        }
        fn until(&mut self, what: &str, f: impl Fn(&Face) -> bool) -> Face {
            let end = Instant::now() + Duration::from_secs(20);
            while !f(&self.last) {
                self.last = self.faces.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("{what} did not come: {:?}", self.last));
            }
            self.last.clone()
        }
        /// With the replay on. False if there is no encoder on the card.
        fn replay(&mut self, hear: Hear) -> bool {
            self.to.send(Ask::Set(Settings { replay: true, hear, ..Settings::default() })).unwrap();
            self.until("the replay", |f| f.replay || f.no_card);
            // An encoder can take a while to begin when others do so too.
            std::thread::sleep(Duration::from_millis(3000));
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

    const BACK: Background = Background { on: true, long: 3600 * RATE, bytes: 50 << 30, bits: 20_000_000, fps: 60, microphone: false, folder: None };
    impl Set {
        /// With background recording on. False if there is no encoder on the card.
        fn background(&mut self, b: Background) -> bool {
            self.to.send(Ask::All(Settings { hear: QUIET, ..Settings::default() }, b)).unwrap();
            self.until("background recording", |f| f.back != Back::Off);
            let end = Instant::now() + Duration::from_secs(20);
            while self.now().back == Back::Runs {
                self.fresh();
                if self.footage().list().sessions.last().is_some_and(|s| s.to - s.from >= RATE) {
                    break;
                }
                assert!(Instant::now() < end, "no footage came");
                std::thread::sleep(Duration::from_millis(100));
            }
            let card = self.last.back != Back::Broken(NO_CARD.into());
            if !card {
                eprintln!("no encoder on the card");
            }
            card
        }
        /// Waits until there are so many runs, and the last of them has so many seconds. An encoder can take a while to begin.
        fn lasts(&self, runs: usize, seconds: f64) {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                self.fresh();
                let l = self.footage().list();
                if l.sessions.len() >= runs && l.sessions.last().is_some_and(|s| (s.to - s.from) as f64 >= seconds * RATE as f64) {
                    return;
                }
                assert!(Instant::now() < end, "{l:?}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        fn now(&mut self) -> Face {
            self.to.send(Ask::Changed).unwrap();
            self.last = self.faces.recv_timeout(Duration::from_secs(5)).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            self.last = self.faces.try_iter().last().unwrap_or(self.last.clone());
            self.last.clone()
        }
        fn footage(&self) -> Footage {
            lock(&self.shelf).clone().expect("there is footage")
        }
        fn fresh(&self) {
            let (say, hear) = channel();
            self.to.send(Ask::Fresh(Box::new(move || say.send(()).unwrap()))).unwrap();
            hear.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }

    #[test]
    fn background_recording_saves_the_last_seconds_with_one_encoder() {
        let mut s = Set::new("back", true);
        if !s.background(BACK) {
            return;
        }
        s.ask(|a| Ask::Mark(Mark::new(Kind::Marker, now(), None), a)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        // Instant replay is off, and it can be saved all the same.
        s.ask(Ask::Save).unwrap();
        let f = s.until("the clip", |f| f.saved.is_some());
        assert_eq!((f.back, f.replay, f.trouble), (Back::Runs, false, None));
        let e = lock(&s.store).get(f.saved.unwrap()).unwrap().clone();
        assert!(e.file.starts_with("Replay") && (0.5..3.0).contains(&e.seconds), "{e:?}");
        let l = s.footage().list();
        assert_eq!(l.marks.iter().map(|m| m.kind).collect::<Vec<_>>(), [Kind::Marker, Kind::Clip]);
        assert!(l.marks[1].file.as_ref().is_some_and(|f| f.ends_with(&e.file)));
        assert!(now().abs_diff(l.wall(l.marks[0].at).unwrap()) < 5000);
        // It is good enough for a recording of this small screen, which needs no other encoder.
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        s.ask(Ask::Stop).unwrap();
        s.until("the recording", |f| f.going.is_none() && f.saved.is_some_and(|id| id != e.id));
        assert_eq!(lock(&s.opened).len(), 1);
        // With fewer bits it is not.
        s.to.send(Ask::Background(Background { bits: 2_000_000, ..BACK })).unwrap();
        s.ask(|a| Ask::Start(Source::Main, QUIET, a)).unwrap();
        s.now();
        assert_eq!(lock(&s.opened).len(), 3);
        // The part between two places, as the window asks for it.
        s.fresh();
        let l = s.footage().list();
        let (say, hear) = channel();
        let to = l.sessions[0].from + RATE / 2;
        s.to.send(Ask::Clip(l.sessions[0].from, to, Box::new(move |r| drop(say.send(r))))).unwrap();
        let ids = hear.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        assert!((lock(&s.store).get(ids[0]).unwrap().seconds - 0.5).abs() < 0.03);
        s.ask(Ask::Forget).unwrap();
        assert!(s.footage().list().sessions.is_empty());
        s.end();
    }
    #[test]
    fn a_pause_of_background_recording_survives_a_restart() {
        let mut s = Set::new("back-pause", true);
        if !s.background(BACK) {
            return;
        }
        // With instant replay on, that does not go on instead.
        s.to.send(Ask::Set(Settings { hear: QUIET, replay: true, ..Settings::default() })).unwrap();
        s.ask(|a| Ask::Hold(true, a)).unwrap();
        let f = s.until("the pause", |f| f.back == Back::Paused);
        assert!(!f.replay && s.ask(Ask::Save).is_err());
        assert!(s.ask(|a| Ask::Mark(Mark::new(Kind::Marker, now(), None), a)).is_err());
        s.to.send(Ask::Quit).unwrap();
        let Set { thread, dir, shelf, .. } = s;
        thread.join().unwrap();
        *lock(&shelf) = None;

        let mut s = Set::of(dir, true);
        s.to.send(Ask::All(Settings { hear: QUIET, ..Settings::default() }, BACK)).unwrap();
        let f = s.until("the settings", |f| f.background.on);
        assert_eq!((f.back, f.kept), (Back::Paused, Some(0)), "what was recorded is still there");
        std::thread::sleep(Duration::from_millis(300));
        assert!(lock(&s.opened).is_empty(), "nothing is looked at");
        s.ask(|a| Ask::Hold(false, a)).unwrap();
        s.until("the rest", |f| f.back == Back::Runs);
        // Paused, switched off and on again by the person: that is a wish to record.
        s.ask(|a| Ask::Hold(true, a)).unwrap();
        for on in [false, true] {
            s.to.send(Ask::Background(Background { on, ..BACK })).unwrap();
        }
        s.until("a new start", |f| f.background.on && f.back == Back::Runs);
        s.end();
    }
    #[test]
    fn background_recording_waits_for_room_and_for_the_screen() {
        let mut s = Set::new("back-room", true);
        if !s.background(BACK) {
            return;
        }
        lock(&s.dark).as_ref().unwrap()(true);
        s.until("the dark", |f| f.back == Back::Waits);
        std::thread::sleep(Duration::from_millis(400));
        lock(&s.dark).as_ref().unwrap()(false);
        s.until("the light", |f| f.back == Back::Runs);
        s.lasts(2, 0.1);
        let l = s.footage().list();
        assert_eq!(l.sessions.len(), 2, "that is a gap");
        assert!((300..3000).contains(&l.sessions[1].gap.unwrap()), "{l:?}");
        // Another program fills the disk. It is seen with the next video that is finished.
        s.free.store(5 << 30, Ordering::Relaxed);
        s.fresh();
        s.until("the end of it", |f| f.back == Back::Full);
        assert!(s.ask(Ask::Save).is_err());
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(s.now().back, Back::Full);
        s.free.store(20 << 30, Ordering::Relaxed);
        s.until("the rest", |f| f.back == Back::Runs);
        s.end();
    }
    #[test]
    fn it_never_stops_while_old_footage_can_make_room() {
        let dir = Folder::new("back-floor");
        let root = dir.0.join("footage");
        std::fs::create_dir(&root).unwrap();
        let old = Footage::open(&root, crate::footage::tests::ROOM).unwrap();
        crate::footage::tests::run(&old, 1_000_000, 20, 1 << 20);
        drop(old);
        let mut s = Set::of(dir, true);
        s.free.store(FLOOR + (12 << 20), Ordering::Relaxed);
        if !s.background(BACK) {
            return;
        }
        let was = s.footage().long();
        s.free.fetch_sub(3 << 20, Ordering::Relaxed);
        for _ in 0..5 {
            s.fresh();
            assert_eq!(s.now().back, Back::Runs);
        }
        assert!(s.faces.try_iter().all(|f| f.back == Back::Runs) && s.footage().long() < was);
        s.end();
    }
    #[test]
    fn a_pause_counts_with_a_full_disk_too() {
        let mut s = Set::new("back-full-pause", true);
        if !s.background(BACK) {
            return;
        }
        s.to.send(Ask::Set(Settings { hear: QUIET, replay: true, ..Settings::default() })).unwrap();
        s.free.store(5 << 30, Ordering::Relaxed);
        s.fresh();
        s.until("the replay instead", |f| f.back == Back::Full && f.replay);
        s.ask(|a| Ask::Hold(true, a)).unwrap();
        s.until("the pause", |f| f.back == Back::Paused);
        assert!(!s.last.replay);
        std::thread::sleep(Duration::from_millis(700));
        let f = s.now();
        assert!(f.back == Back::Paused && !f.replay && s.ask(Ask::Save).is_err());
        s.end();
    }
    #[test]
    fn background_recording_goes_on_when_the_card_has_an_encoder_again() {
        use crate::{gpu::Gpu, video::Encoder};
        let shape = Shape { w: 320, h: 180, fps: 60 };
        if Gpu::new(D3D_DRIVER_TYPE_HARDWARE).and_then(|g| Encoder::card(&g, shape, Arc::new(|_| {})).map(drop)).is_err() {
            return eprintln!("no encoder on the card");
        }
        let mut s = Set::new("back-card", false);
        assert!(!s.background(BACK));
        assert!(!s.last.no_card, "that is about instant replay");
        s.card.store(true, Ordering::Relaxed);
        s.until("another try", |f| f.back == Back::Runs);
        s.until("the rest", |f| f.kept.is_some() || f.back != Back::Runs);
        s.lasts(1, 0.5);
        assert_eq!(s.now().back, Back::Runs);
        s.end();
    }
    #[test]
    fn another_main_screen_begins_another_session() {
        let mut s = Set::new("back-screen", true);
        if !s.background(BACK) {
            return;
        }
        *lock(&s.main) = (2, 640, 360);
        s.lasts(2, 0.5);
        let l = s.footage().list();
        assert_eq!(l.sessions.iter().map(|s| s.w).collect::<Vec<_>>(), [320, 640]);
        assert_eq!(lock(&s.opened).len(), 2);
        assert_eq!(s.now().back, Back::Runs);
        s.end();
    }
    #[test]
    fn a_folder_that_is_not_there_is_said_and_tried_again() {
        let mut s = Set::new("back-folder", true);
        let there = s.dir.0.join("away");
        if !s.background(Background { folder: Some(there.clone()), ..BACK }) {
            return;
        }
        assert!(matches!(&s.last.back, Back::Broken(w) if w.contains("not there")), "{:?}", s.last.back);
        std::fs::create_dir(&there).unwrap();
        std::fs::write(there.join("holiday.mp4"), b"mine").unwrap();
        s.until("the folder", |f| f.back == Back::Runs);
        std::thread::sleep(Duration::from_millis(500));
        s.fresh();
        s.ask(Ask::Forget).unwrap();
        assert_eq!(std::fs::read(there.join("holiday.mp4")).unwrap(), b"mine");
        // Another folder: what is in the old one stays there.
        s.fresh();
        s.to.send(Ask::Background(BACK)).unwrap();
        s.until("the other folder", |f| f.background.folder.is_none() && f.back == Back::Runs);
        assert!(s.dir.0.join("footage").join(crate::footage::NAME).is_dir());
        s.end();
    }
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
    fn replay_follows_only_the_game_and_retargets_both_sound_streams() {
        use mantel_capture::geom::area;
        let dir = Folder::new("follow");
        let stage = Stage::default();
        *lock(&stage.main) = (1, 320, 180);
        let game = stage.game.clone();
        let store = Arc::new(Mutex::new(Store::open(&dir.0).unwrap()));
        let (mut live, _) = Live::new(Box::new(stage), store, Box::new(|_| {}));
        live.take(Ask::Set(Settings { replay: true, ..Settings::default() }));
        live.tidy();
        let first = live.runs[0].id;
        let update = |live: &mut Live, new: Option<Game>, source| {
            *lock(&game) = new;
            live.detect();
            live.tidy();
            let r = live.runs.iter().find(|r| r.replay.is_some()).unwrap();
            assert_eq!(r.source, source);
            assert_eq!(r.inputs, [Some(Input::Computer(new.map(|g| g.pid))), None]);
            r.id
        };
        let other = area(-320, 0, 320, 180);
        let playing = Game { pid: 9, window: 5, area: other };
        assert_eq!(update(&mut live, Some(playing), Source::Display(other)), first);
        assert_eq!(update(&mut live, Some(Game { area: area(0, 0, 320, 180), ..playing }), Source::Main), first);
        assert_eq!(update(&mut live, None, Source::Main), first);
        // A shared recording must stay where the person put it.
        live.start(Source::Main, Settings::default().hear).unwrap();
        assert_ne!(update(&mut live, Some(playing), Source::Display(other)), first);
        let manual = &live.runs[live.running().unwrap()];
        assert_eq!((manual.id, manual.source, manual.replay), (first, Source::Main, None));
        assert_eq!(manual.inputs[0], Some(Input::Computer(Some(9))));
        live.take(Ask::Quit);
        live.run();
        println!("Simulated game opened on the left, moved to main and exited. Replay kept its encoder until a manual recording needed to stay on main.");
    }
    #[test]
    fn the_replay_runs_beside_a_recording_and_shares_with_it() {
        let mut s = Set::new("live-replay", true);
        let on = Settings { replay: true, hear: QUIET, ..Settings::default() };
        s.to.send(Ask::Set(on)).unwrap();
        let f = s.until("the replay", |f| f.replay || f.no_card);
        std::thread::sleep(Duration::from_millis(4000));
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
    fn microphone_choice_survives_restart_and_never_substitutes_a_missing_input() {
        use mantel_protocol::json;
        let dir = Folder::new("mic-choice");
        let start = || {
            let stage = Stage::default();
            *lock(&stage.main) = (1, 320, 180);
            let store = Arc::new(Mutex::new(Store::open(&dir.0).unwrap()));
            Live::new(Box::new(stage), store, Box::new(|_| {})).0.with(&dir.0)
        };
        let mut live = start();
        assert!(live.face.device.is_empty());
        live.face.devices.push(("pinned".into(), "Headset".into()));
        assert!(live.microphone("unknown".into()).is_err());
        live.microphone("pinned".into()).unwrap();
        drop(live);
        let mut live = start();
        live.take(Ask::Devices);
        assert!(live.face.devices.is_empty());
        let settings = Settings::read(&json!({"sound":false, "microphone":true, "replay":true, "microphone_volume":64}));
        live.take(Ask::Set(settings));
        live.tidy();
        assert_eq!(live.volume.load(Ordering::Relaxed), 64);
        assert_eq!(live.runs[0].inputs, [None, Some(Input::Microphone("pinned".into()))]);
        let id = live.runs[0].id;
        live.take(Ask::There(id, Input::Microphone("pinned".into()), State::Missing));
        assert_eq!(live.runs[0].silent(), Some(Which::Microphone));
        live.microphone(String::new()).unwrap();
        live.tidy();
        assert_eq!(live.runs[0].id, id, "no new replay when changing input");
        assert_eq!(live.runs[0].inputs, [None, Some(Input::Microphone(String::new()))]);
        live.take(Ask::Quit);
        live.tidy();
        live.threads.drain(..).for_each(|t| t.join().unwrap());
        assert!(start().face.device.is_empty());
        println!("A pinned device survived restart and a disconnect. Returning to Windows default kept the same replay.");
    }
    #[test]
    fn replay_rates_reach_capture_and_the_budget_covers_five_minutes() {
        use mantel_protocol::json;
        let dir = Folder::new("rates");
        let stage = Stage::default();
        *lock(&stage.main) = (1, 320, 180);
        let rates = stage.rates.clone();
        let store = Arc::new(Mutex::new(Store::open(&dir.0).unwrap()));
        let (mut live, _) = Live::new(Box::new(stage), store, Box::new(|_| {}));
        let manifest: Value = serde_json::from_str(include_str!("../module.json")).unwrap();
        let choices = |key: &str| manifest["settings"].as_array().unwrap().iter().find(|s| s["key"] == key).unwrap()["value"]["enum"].clone();
        assert_eq!(choices("replay_fps"), json!(["60", "120", "144"]));
        for fps in [60u32, 120, 144] {
            for seconds in [30u32, 60, 120, 300] {
                let v = json!({"sound":false, "replay":true, "replay_fps":fps.to_string(), "replay_seconds":seconds.to_string(), "replay_memory":"Auto"});
                let s = Settings::read(&v);
                live.take(Ask::Set(s));
                live.tidy();
                assert_eq!(live.runs.len(), 1);
                assert_eq!((live.runs[0].fps, live.runs[0].replay), (fps, Some(s.limits)));
                let peak = Shape::fit(3840, 2160, fps).bits() as usize * 3 / 2 / 8;
                let audio = 4 * 24_000;
                let packets = (fps as usize + 4 * 47) * 96;
                let need = (peak + audio + packets) * (seconds as usize + 7);
                assert!(s.limits.bytes >= need);
                if seconds == 300 {
                    println!("{fps} fps for {seconds}s with four audio tracks and keyframe margin needs {} MiB at peak, Auto allows {} MiB.", need.div_ceil(1 << 20), s.limits.bytes >> 20);
                }
            }
        }
        assert_eq!(*lock(&rates), [60, 120, 144], "only a frame rate change restarts capture");
        assert_eq!(Settings::read(&json!({"replay_fps":"90"})).replay_fps, 60);
        for mb in [128, 256, 512, 1024, 2048, 4096] {
            let value = mb.to_string();
            assert!(choices("replay_memory").as_array().unwrap().contains(&json!(value)));
            assert_eq!(Settings::read(&json!({"replay_memory":value})).limits.bytes, (mb as usize) << 20);
        }
        live.take(Ask::Quit);
        live.tidy();
        live.threads.drain(..).for_each(|t| t.join().unwrap());
    }
    #[test]
    fn settings_are_read_as_core_has_them() {
        let v = mantel_protocol::json!({ "source": "window", "sound": false, "microphone": true, "replay": true, "replay_seconds": "120", "replay_memory": "512" });
        let s = Settings::read(&v);
        assert_eq!(s, Settings { pick: Pick::Window, hear: Hear { system: false, microphone: true }, replay: true, limits: Limits { seconds: 120, bytes: 512 << 20 }, ..Settings::default() });
        assert_eq!(Settings::read(&Value::Null), Settings::default());
        assert!(!Settings::default().replay);
        assert!(Pick::ALL.iter().all(|p| p.0.id() == p.1));
    }
}
