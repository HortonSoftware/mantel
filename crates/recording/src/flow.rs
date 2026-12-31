//! What runs while something is recorded or kept for a replay: pictures of one source and the sound go through one encoder each, and
//! from there into a file, into the memory of the replay, or both. All of it happens on one thread that sleeps until something comes.
use crate::aac::Aac;
use crate::footage::{Footage, Mark};
use crate::gpu::{Draw, Gpu};
use crate::reel::{self, Reel};
use crate::ring::{Limits, Ring};
use crate::step::{self, place, Lane};
use crate::tape::{Hear, Job, Keeper, Made, Sound, To, LEAST};
use crate::video::*;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// The clock that pictures and sound carry the time of.
pub fn now() -> i64 {
    let (mut n, mut f) = (0, 1);
    unsafe {
        let _ = QueryPerformanceCounter(&mut n);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (n as i128 * SECOND as i128 / f as i128) as i64
}

/// Where pictures come from.
pub trait Eyes: Send {
    /// `tell` is called from any thread when there may be a new one.
    fn open(&mut self, gpu: &Gpu, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn Look>>;
}
pub trait Look {
    /// Takes the newest picture, and says when it was seen. None if there is no new one.
    fn look(&mut self, gpu: &Gpu) -> Result<Option<i64>>;
    /// How it is put together. Empty until there is a picture.
    fn draws(&self, shape: Shape) -> Vec<Draw<'_>>;
    /// The window was closed, or the screen is gone.
    fn gone(&self) -> bool;
}

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub shape: Shape,
    /// How many bits a second it is to have, if not the usual number for its size.
    pub bits: Option<u32>,
    pub hear: Hear,
    pub kind: D3D_DRIVER_TYPE,
    /// Rather nothing than the processor. For the replay, which runs all the time.
    pub card: bool,
}

pub enum Msg {
    Seen,
    /// From the system (0), microphone (1) or game (2), and when its first sample was heard.
    Sound(usize, i64, Vec<f32>),
    Encoder(u32, Said),
    Do(Do),
}
pub enum Do {
    /// How the next file is called.
    Record(Names),
    /// Replace just the capture session. The encoder, its clock and the replay survive the move.
    Follow(Box<dyn Eyes>),
    Pause,
    Resume,
    Stop,
    /// The file has ended by itself.
    Ended,
    Replay(Option<Limits>),
    Save(Names),
    /// Background recording: everything goes into the footage as well, or no more.
    Footage(Option<Footing>),
    /// Brings all up to now into the footage, and then says up to where it goes.
    Cut(reel::Told),
    /// At this moment of the clock of the pictures.
    Mark(i64, Mark),
    /// Deletes all footage and goes on.
    Forget(reel::Went),
    /// Finishes what is being recorded, and ends.
    End,
}
pub struct Footing {
    pub footage: Footage,
    /// The clock on the wall at a moment of the clock of the pictures.
    pub wall: Box<dyn Fn(i64) -> u64 + Send>,
}
pub type Names = Box<dyn FnMut() -> PathBuf + Send>;

#[derive(Debug)]
pub enum News {
    /// It records. Whether the graphics card encodes it.
    Rolling {
        card: bool,
    },
    /// A file is there, or there is none.
    Made(Made),
    /// A replay was saved.
    Saved(Made),
    /// There is nothing to save yet.
    Nothing,
    /// Pictures do not come at the moment. It goes on trying.
    Lost,
    Found,
    /// This much time was left out of the recording, because the computer slept.
    Slept(i64),
    /// The window or the screen is gone.
    Gone,
    /// What runs all the time needs an encoder on the graphics card, and there is none.
    NoCard,
    /// The footage could not be written, and nothing more goes into it.
    NoFootage(std::io::Error),
}
pub type Hears = Arc<dyn Fn(News) + Send + Sync>;

/// How much later sound may come than it was heard.
const LATE: i64 = SECOND / 4;
/// How many packets of sound are still in the encoder, and one that is cut in the middle.
const INSIDE: i64 = 3;
/// It wakes at least once in a second. If it did not for this long, the computer slept, and nobody wants that time as a still picture and
/// silence, which would also have to be made all at once.
const SLEPT: i64 = 10 * SECOND;
const PACKET: i64 = crate::aac::PACKET as i64;

/// What is gone when the graphics device is.
struct Rig {
    gpu: Gpu,
    look: Box<dyn Look>,
    encoder: Encoder,
    /// How many pictures are still in the encoder, and since when nothing came out.
    inside: u32,
    quiet: i64,
}

#[derive(PartialEq)]
enum State {
    Runs,
    Paused,
    /// Waits for what belongs to the time before this moment.
    Ends(i64),
}
struct Filed {
    keeper: Keeper,
    state: State,
    from: i64,
    told: bool,
}

/// Where background recording goes.
struct Foot {
    reel: Reel,
    /// It was told to end, and waits for what belongs to the time before this moment.
    ends: Option<i64>,
    /// Somebody waits for a key since this moment.
    cut: Option<i64>,
}

pub struct Engine {
    plan: Plan,
    eyes: Box<dyn Eyes>,
    tell: Sender<Msg>,
    news: Hears,
    zero: i64,
    rig: Option<Rig>,
    turn: u32,
    /// When it is tried again, and how long to wait after that.
    retry: i64,
    wait: i64,
    lost: bool,
    config: Vec<u8>,
    /// A picture is there that was not encoded yet, and when it was seen.
    fresh: Option<i64>,
    next: i64,
    last: i64,
    key: i64,
    want: bool,
    lanes: Vec<(usize, Lane)>,
    aacs: Vec<Aac>,
    /// Sound is encoded up to this packet.
    heard: i64,
    file: Option<Filed>,
    ring: Option<Ring>,
    foot: Option<Foot>,
    saves: Vec<(i64, Names)>,
    /// The replay was switched off, but something is still to be saved from it.
    off: bool,
    over: bool,
    /// When it was awake last.
    awake: i64,
    /// Pictures from before this moment are not for the replay any more.
    woke: i64,
    /// Threads that still write to the disk.
    disks: Vec<JoinHandle<()>>,
}

impl Engine {
    pub fn new(plan: Plan, eyes: Box<dyn Eyes>, tell: Sender<Msg>, news: Hears, now: i64) -> Engine {
        let lanes = [plan.hear.system, plan.hear.microphone, plan.hear.system].into_iter().enumerate().filter(|l| l.1).map(|l| (l.0, Lane::default())).collect();
        let aacs = plan.hear.names().iter().filter_map(|_| Aac::new().ok()).collect();
        let mut e = Engine {
            plan,
            eyes,
            tell,
            news,
            zero: now,
            rig: None,
            turn: 0,
            retry: 0,
            wait: SECOND / 2,
            lost: false,
            config: vec![],
            fresh: None,
            next: 0,
            last: -SECOND,
            key: -SECOND * 100,
            want: true,
            lanes,
            aacs,
            heard: 0,
            file: None,
            ring: None,
            foot: None,
            saves: vec![],
            off: false,
            over: false,
            awake: 0,
            woke: 0,
            disks: vec![],
        };
        e.build(0);
        e
    }

    fn build(&mut self, now: i64) {
        self.turn += 1;
        let (turn, seen, said) = (self.turn, Mutex::new(self.tell.clone()), Mutex::new(self.tell.clone()));
        let made = (|| {
            let gpu = Gpu::new(self.plan.kind)?;
            let encoder = Encoder::new(
                &gpu,
                self.plan.shape,
                self.plan.bits,
                Arc::new(move |s| {
                    let _ = said.lock().unwrap().send(Msg::Encoder(turn, s));
                }),
            )?;
            let look = self.eyes.open(
                &gpu,
                Arc::new(move || {
                    let _ = seen.lock().unwrap().send(Msg::Seen);
                }),
            )?;
            Ok(Rig { gpu, look, encoder, inside: 0, quiet: now })
        })();
        let made: Result<Rig> = made;
        (self.want, self.fresh) = (true, None);
        match made {
            Ok(r) => {
                if self.lost {
                    (self.news)(News::Found);
                }
                self.lost = false;
                if let Some(f) = self.foot.as_ref().filter(|f| f.ends.is_none()) {
                    f.reel.resume(now);
                }
                self.rig = Some(r);
                self.seen(now);
            }
            Err(_) => self.fail(now),
        }
    }
    /// Without the device the sound goes on, and the last picture stays until there is one again.
    fn fail(&mut self, now: i64) {
        self.rig = None;
        // Nobody wants hours of a picture that is not there any more.
        if let Some(f) = self.foot.as_ref().filter(|f| f.ends.is_none()) {
            f.reel.pause(now);
        }
        self.retry = now + self.wait;
        self.wait = (self.wait * 2).min(30 * SECOND);
        if !self.lost {
            (self.news)(News::Lost);
        }
        self.lost = true;
    }
    fn wanted(&self) -> bool {
        self.ring.is_some() || self.foot.as_ref().is_some_and(|f| f.ends.is_none()) || self.file.as_ref().is_some_and(|f| f.state == State::Runs)
    }
    fn interval(&self) -> i64 {
        SECOND / self.rig.as_ref().map_or(self.plan.shape, |r| r.encoder.shape).fps as i64
    }

    /// Leaves out the time in which the computer slept: it is a pause for the file, and the replay begins anew.
    fn wake(&mut self, now: i64) {
        let was = std::mem::replace(&mut self.awake, now);
        if now - was < SLEPT {
            return;
        }
        if !self.lanes.is_empty() {
            self.hear(place(was) as i64 / PACKET);
            let to = place(now) as i64 / PACKET;
            self.lanes.iter_mut().for_each(|l| l.1.skip(to * PACKET));
            for t in 0..self.aacs.len() {
                let rest = self.aacs[t].skip(to).unwrap_or_default();
                self.give(t, rest);
            }
            self.heard = to;
        }
        for (t, name) in std::mem::take(&mut self.saves) {
            self.save(t, name);
        }
        if let Some(r) = &mut self.ring {
            *r = Ring::new(r.limits);
        }
        if let Some(f) = self.foot.as_ref().filter(|f| f.ends.is_none()) {
            f.reel.pause(was);
            f.reel.resume(now);
        }
        if let Some(f) = self.file.as_ref().filter(|f| f.state == State::Runs) {
            f.keeper.put(To::Pause(was));
            f.keeper.put(To::Resume(now));
            (self.news)(News::Slept(now - was));
        }
        if let Some(r) = &mut self.rig {
            r.quiet = now;
        }
        (self.woke, self.want) = (now, true);
    }

    pub fn take(&mut self, m: Msg, at: i64) {
        let now = at - self.zero;
        self.wake(now);
        match m {
            Msg::Seen => self.seen(now),
            Msg::Sound(from, at, v) => {
                if let Some(l) = self.lanes.iter_mut().find(|l| l.0 == from) {
                    l.1.push((at - self.zero).max(0), &v);
                }
            }
            Msg::Encoder(turn, s) if turn == self.turn => {
                let Some(r) = &mut self.rig else { return };
                match r.encoder.said(s) {
                    Ok(()) => {
                        self.drain(now);
                        self.put(now);
                    }
                    Err(_) => self.fail(now),
                }
            }
            Msg::Encoder(..) => {}
            Msg::Do(d) => self.act(d, now),
        }
    }
    fn act(&mut self, d: Do, now: i64) {
        match d {
            Do::Record(name) if self.file.is_none() => {
                let news = self.news.clone();
                let made = Box::new(move |m| news(News::Made(m)));
                let keeper = Keeper::new(Job { name, size: (self.plan.shape.w, self.plan.shape.h), hear: self.plan.hear, from: now, made, clip: false, least: LEAST });
                if !self.config.is_empty() {
                    keeper.put(To::Config(self.config.clone()));
                }
                self.file = Some(Filed { keeper, state: State::Runs, from: now, told: false });
                self.want = true;
            }
            Do::Record(_) => {}
            Do::Follow(eyes) => {
                self.eyes = eyes;
                (self.fresh, self.want, self.retry) = (None, true, now);
                if let Some(r) = &mut self.rig {
                    let seen = self.tell.clone();
                    match self.eyes.open(&r.gpu, Arc::new(move || drop(seen.send(Msg::Seen)))) {
                        Ok(look) => {
                            r.look = look;
                            self.seen(now);
                        }
                        Err(_) => self.fail(now),
                    }
                }
            }
            Do::Pause => {
                if let Some(f) = self.file.as_mut().filter(|f| f.state == State::Runs) {
                    f.state = State::Paused;
                    f.keeper.put(To::Pause(now));
                }
            }
            Do::Resume => {
                if let Some(f) = self.file.as_mut().filter(|f| f.state == State::Paused) {
                    f.state = State::Runs;
                    f.keeper.put(To::Resume(now));
                    self.want = true;
                }
            }
            Do::Stop => self.stop(now),
            Do::Ended => self.file = None,
            Do::Replay(None) => self.forget(),
            Do::Replay(Some(l)) => {
                self.off = false;
                match &mut self.ring {
                    Some(r) => r.limits = l,
                    None => {
                        self.ring = Some(Ring::new(l));
                        self.want = true;
                    }
                }
            }
            Do::Save(name) => self.saves.push((now, name)),
            Do::Footage(Some(f)) if self.foot.is_none() => self.footing(f, now),
            Do::Footage(Some(_)) => {}
            Do::Footage(None) => self.unfoot(now),
            Do::Cut(told) => {
                if let Some(f) = &mut self.foot {
                    f.reel.cut(now, told);
                    if f.ends.is_none() {
                        f.cut = Some(now);
                        self.want = true;
                    }
                }
            }
            Do::Mark(at, m) => {
                if let Some(f) = &self.foot {
                    f.reel.mark(at - self.zero, m);
                }
            }
            Do::Forget(went) => {
                if let Some(f) = &self.foot {
                    f.reel.forget(went);
                    self.want = true;
                }
            }
            Do::End => {
                self.unfoot(now);
                self.stop(now);
                self.over = true;
            }
        }
        self.put(now);
    }
    fn footing(&mut self, f: Footing, now: i64) {
        let (news, zero, wall) = (self.news.clone(), self.zero, f.wall);
        let made = Reel::new(reel::Job {
            footage: f.footage,
            size: (self.plan.shape.w, self.plan.shape.h),
            fps: self.plan.shape.fps,
            hear: self.plan.hear,
            from: now,
            wall: Box::new(move |t| wall(t + zero)),
            trouble: Box::new(move |e| news(News::NoFootage(e))),
        });
        match made {
            Ok(reel) => {
                if !self.config.is_empty() {
                    reel.config(&self.config);
                }
                self.foot = Some(Foot { reel, ends: None, cut: None });
                self.want = true;
            }
            Err(e) => (self.news)(News::NoFootage(e)),
        }
    }
    fn unfoot(&mut self, now: i64) {
        if let Some(f) = self.foot.as_mut().filter(|f| f.ends.is_none()) {
            f.reel.pause(now);
            f.ends = Some(now);
        }
    }
    /// Lets go of the replay, but not before what was asked for is saved. Its last sound may still be on the way.
    fn forget(&mut self) {
        self.off = !self.saves.is_empty();
        if !self.off {
            self.ring = None;
        }
    }
    fn stop(&mut self, now: i64) {
        if let Some(f) = self.file.as_mut().filter(|f| !matches!(f.state, State::Ends(_))) {
            // What is seen now belongs to it, no matter how late it is encoded.
            f.keeper.put(To::Pause(now));
            f.state = State::Ends(now);
        }
    }

    fn seen(&mut self, now: i64) {
        let Some(r) = &mut self.rig else { return };
        match r.look.look(&r.gpu) {
            Ok(Some(at)) => self.fresh = Some((at - self.zero).clamp(0, now)),
            Ok(None) => {}
            Err(_) => return self.fail(now),
        }
        self.put(now);
    }
    /// Encodes the picture if it is time for one.
    fn put(&mut self, now: i64) {
        let every = self.interval();
        let wanted = self.wanted();
        let Some(r) = &mut self.rig else { return };
        // Screens and clocks waver, so a little too early is in time.
        let due = now >= self.next - every / 3 && self.fresh.is_some() || now - self.last >= SECOND || self.want;
        if !wanted || !due || !r.encoder.ready() {
            return;
        }
        if self.plan.card && self.file.is_none() && !r.encoder.on_the_card() {
            self.ring = None;
            self.unfoot(now);
            return (self.news)(News::NoCard);
        }
        let draws = r.look.draws(r.encoder.shape);
        if draws.is_empty() {
            return;
        }
        let time = if self.want { now } else { self.fresh.unwrap_or(now) }.max(self.last + 1);
        // More often while something moves: a replay and a cut can begin only at a key. For a still screen it would be nearly all it costs.
        // Footage alone needs only one for each of its videos.
        let still = if self.ring.is_none() && self.file.is_none() { reel::LONG } else { 5 * SECOND };
        let key = self.want || time - self.key >= if self.fresh.is_some() { 2 * SECOND } else { still };
        let done = r.encoder.put(&r.gpu, Input::Draws(&draws), time, key);
        drop(draws);
        if done.is_err() {
            return self.fail(now);
        }
        if r.inside == 0 {
            r.quiet = now;
        }
        r.inside += 1;
        self.next = (self.next + every).max(now);
        (self.last, self.fresh, self.want) = (time, None, false);
        if key {
            self.key = time;
        }
        self.drain(now);
    }
    /// Gives away what came out of the encoder.
    fn drain(&mut self, now: i64) {
        let Some(r) = &mut self.rig else { return };
        while let Some(p) = r.encoder.out.pop_front() {
            r.inside = r.inside.saturating_sub(1);
            (r.quiet, self.wait) = (now, SECOND / 2);
            if let Some(c) = r.encoder.config.as_ref().filter(|c| **c != self.config) {
                self.config = c.clone();
                if let Some(ring) = &mut self.ring {
                    // What was kept cannot be in one file with what comes now.
                    *ring = Ring::new(ring.limits);
                }
                if let Some(f) = &self.file {
                    f.keeper.put(To::Config(self.config.clone()));
                }
                if let Some(f) = &self.foot {
                    f.reel.config(&self.config);
                }
            }
            let p = Arc::new(p);
            if let Some(ring) = self.ring.as_mut().filter(|_| p.time >= self.woke) {
                ring.video(&p);
            }
            if let Some(f) = &mut self.foot {
                if p.key && f.cut.is_some_and(|c| p.time >= c) {
                    f.cut = None;
                }
                f.reel.video(&p);
            }
            if let Some(f) = &mut self.file {
                if p.key && p.time >= f.from && !f.told {
                    f.told = true;
                    (self.news)(News::Rolling { card: r.encoder.on_the_card() });
                }
                f.keeper.put(To::Video(p));
            }
        }
    }
    /// Encodes the sound up to this packet.
    fn hear(&mut self, until: i64) {
        if self.lanes.is_empty() || until <= self.heard {
            return;
        }
        let mut tracks: Vec<Vec<f32>> = self.lanes.iter_mut().map(|l| l.1.pull(until * PACKET)).collect();
        if tracks.len() > 1 {
            tracks.insert(0, step::mix(&tracks));
        }
        debug_assert_eq!(tracks.len(), self.plan.hear.names().len());
        for (t, sound) in tracks.iter().enumerate().take(self.aacs.len()) {
            let packets = self.aacs[t].put(sound).unwrap_or_default();
            self.give(t, packets);
        }
        self.heard = until;
    }
    fn give(&mut self, track: usize, packets: Vec<(i64, Vec<u8>)>) {
        for (i, p) in packets {
            let s: Sound = (track, i, p.into());
            if let Some(r) = &mut self.ring {
                r.sound(&s);
            }
            if let Some(f) = &self.foot {
                f.reel.sound(&s);
            }
            if let Some(f) = &self.file {
                f.keeper.put(To::Sound(s));
            }
        }
    }

    /// Does what is due, and says when it wants to be called again at the latest.
    pub fn tick(&mut self, at: i64) -> Option<i64> {
        let now = at - self.zero;
        self.wake(now);
        if self.rig.is_none() && now >= self.retry && (self.file.is_some() || self.wanted()) {
            self.build(now);
        }
        if self.rig.as_ref().is_some_and(|r| r.look.gone()) {
            (self.news)(News::Gone);
            self.stop(now);
            self.forget();
            self.unfoot(now);
            (self.rig, self.retry) = (None, i64::MAX);
        }
        // A driver that hangs says nothing.
        if self.rig.as_ref().is_some_and(|r| r.inside > 0 && now - r.quiet > 5 * SECOND) {
            self.fail(now);
        }
        self.put(now);
        self.hear(place((now - LATE).max(0)) as i64 / PACKET);
        let empty = self.rig.as_ref().is_none_or(|r| r.inside == 0);
        let here = |t: i64| (self.lanes.is_empty() || step::time((self.heard - INSIDE) * PACKET) >= t) && empty || now > t + 2 * SECOND;
        let ends = self.file.as_ref().and_then(|f| if let State::Ends(t) = f.state { Some(t) } else { None }).filter(|t| here(*t));
        let left = self.foot.as_ref().and_then(|f| f.ends).filter(|t| here(*t));
        let (ready, later) = std::mem::take(&mut self.saves).into_iter().partition(|s| here(s.0));
        self.saves = later;
        if let Some((t, f)) = ends.and_then(|t| Some((t, self.file.take()?))) {
            self.write(f.keeper, t);
        }
        // No key comes at the moment. What there is ends without one.
        if let Some(f) = self.foot.as_mut() {
            if let Some(c) = f.cut.take_if(|c| now - *c > 2 * SECOND) {
                f.reel.pause(c);
                f.reel.resume(now);
                self.want = true;
            }
        }
        let ready: Vec<(i64, Names)> = ready;
        ready.into_iter().for_each(|(t, name)| self.save(t, name));
        if let Some(f) = left.and_then(|_| self.foot.take()) {
            self.disks.retain(|d| !d.is_finished());
            self.disks.extend(f.reel.finish());
        }
        if self.off {
            self.forget();
        }
        if self.done() {
            return None;
        }
        // The next picture that is due, the next sound, or the next try.
        let mut next = self.last + SECOND;
        if self.fresh.is_some() {
            next = next.min(self.next - self.interval() / 3);
        }
        if !self.wanted() || self.rig.as_ref().is_none_or(|r| !r.encoder.ready()) {
            next = now + SECOND;
        }
        if self.rig.is_none() {
            next = next.min(self.retry);
        }
        if !self.lanes.is_empty() || matches!(&self.file, Some(f) if matches!(f.state, State::Ends(_))) || self.foot.as_ref().is_some_and(|f| f.ends.or(f.cut).is_some()) || !self.saves.is_empty() {
            next = next.min(now + SECOND / 10);
        }
        Some(next.max(now + 10_000) + self.zero)
    }
    fn write(&mut self, k: Keeper, t: i64) {
        self.disks.retain(|d| !d.is_finished());
        self.disks.extend(k.finish(t));
    }
    fn save(&mut self, t: i64, name: Names) {
        let Some(c) = self.ring.as_ref().and_then(|r| r.clip(t)) else { return (self.news)(News::Nothing) };
        let news = self.news.clone();
        let made = Box::new(move |m| news(News::Saved(m)));
        let k = Keeper::new(Job { name, size: (self.plan.shape.w, self.plan.shape.h), hear: self.plan.hear, from: 0, made, clip: true, least: LEAST });
        k.put(To::Config(self.config.clone()));
        let mut sound = c.sound.into_iter().peekable();
        for v in c.video {
            while let Some(s) = sound.next_if(|s| step::time(s.1 * PACKET) < v.time) {
                k.put(To::Sound(s));
            }
            k.put(To::Video(v));
        }
        sound.for_each(|s| {
            k.put(To::Sound(s));
        });
        self.write(k, t);
    }
    /// It was told to end, and everything is written.
    pub fn done(&self) -> bool {
        self.over && self.file.is_none() && self.foot.is_none() && self.saves.is_empty()
    }
    /// How much the replay holds.
    pub fn kept(&self) -> usize {
        self.ring.as_ref().map_or(0, |r| r.bytes())
    }
}

/// Runs until it is told to end, and all is on the disk.
pub fn run(mut e: Engine, rx: Receiver<Msg>) {
    let mut next = Some(now());
    while let Some(at) = next {
        match rx.recv_timeout(Duration::from_nanos((at - now()).max(0) as u64 * 100)) {
            Ok(m) => e.take(m, now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(m) = rx.try_recv() {
            e.take(m, now());
        }
        next = e.tick(now());
    }
    e.disks.drain(..).for_each(|d| drop(d.join()));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::gpu::Picture;
    use crate::mp4::Movie;
    use crate::read::tests::{number, onset, Folder};
    use crate::read::{sound, Form, Reader};
    use crate::tape::Why;
    use crate::video::tests::{bar, whole};
    use std::sync::mpsc::channel;
    use windows::Win32::Graphics::Direct3D::*;

    /// What a made-up screen shows: the number of its picture and since when. A window can be closed, a device can fail to come back.
    #[derive(Default)]
    pub struct Shows {
        pub number: u32,
        pub at: i64,
        pub gone: bool,
        pub refuses: u32,
    }
    pub struct Made(pub Arc<Mutex<Shows>>);
    struct Screen {
        of: Arc<Mutex<Shows>>,
        last: Option<u32>,
        picture: Option<Picture>,
    }
    impl Eyes for Made {
        fn open(&mut self, _: &Gpu, _: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn Look>> {
            let mut s = self.0.lock().unwrap();
            if s.refuses > 0 {
                s.refuses -= 1;
                return Err(Error::empty());
            }
            Ok(Box::new(Screen { of: self.0.clone(), last: None, picture: None }))
        }
    }
    impl Look for Screen {
        fn look(&mut self, gpu: &Gpu) -> Result<Option<i64>> {
            let s = self.of.lock().unwrap();
            if self.last == Some(s.number) {
                return Ok(None);
            }
            self.last = Some(s.number);
            self.picture = Some(bar(gpu, 320, 180, s.number));
            Ok(Some(s.at))
        }
        fn draws(&self, _: Shape) -> Vec<Draw<'_>> {
            self.picture.iter().flat_map(whole).collect()
        }
        fn gone(&self) -> bool {
            self.of.lock().unwrap().gone
        }
    }

    /// A recording with a clock of its own, which runs as fast as it can.
    struct Set {
        e: Engine,
        rx: Receiver<Msg>,
        news: Receiver<News>,
        shows: Arc<Mutex<Shows>>,
        now: i64,
        dir: Folder,
        /// How fast the sound card is, and how many samples it gave.
        ppm: f64,
        given: i64,
        /// The microphone hears a click whenever the picture changes.
        clicks: bool,
        lit: i64,
    }
    const START: i64 = 1234 * SECOND + 4321;
    impl Set {
        fn new(name: &str, hear: Hear) -> Set {
            let (tell, rx) = channel();
            let (say, news) = channel();
            let say = Mutex::new(say);
            let shows = Arc::new(Mutex::new(Shows { at: START, ..Default::default() }));
            let plan = Plan { shape: Shape { w: 320, h: 180, fps: 30 }, bits: None, hear, kind: D3D_DRIVER_TYPE_WARP, card: false };
            let hears: Hears = Arc::new(move |n| say.lock().unwrap().send(n).unwrap());
            let e = Engine::new(plan, Box::new(Made(shows.clone())), tell, hears, START);
            Set { e, rx, news, shows, now: START, dir: Folder::new(name), ppm: 0.0, given: 0, clicks: true, lit: START }
        }
        fn act(&mut self, d: Do) {
            self.e.take(Msg::Do(d), self.now);
        }
        fn names(&self, name: &'static str) -> Names {
            let (dir, mut n) = (self.dir.0.clone(), 0);
            Box::new(move || {
                n += 1;
                dir.join(format!("{name}{n}.mp4"))
            })
        }
        fn record(&mut self) {
            let n = self.names("rec");
            self.act(Do::Record(n));
        }
        fn show(&mut self, number: u32) {
            let mut s = self.shows.lock().unwrap();
            (s.number, s.at, self.lit) = (number, self.now, self.now);
            drop(s);
            self.e.take(Msg::Seen, self.now);
        }
        /// Time passes, 10 milliseconds at a time, as the sound card counts them.
        fn pass(&mut self, seconds: f64) {
            let end = self.now + (seconds * SECOND as f64) as i64;
            while self.now < end {
                self.now = (self.now + SECOND / 100).min(end);
                let own = 48_000.0 * (1.0 + self.ppm / 1e6);
                while (((self.given + 480) as f64) / own * SECOND as f64) as i64 <= self.now - START {
                    let at = START + (self.given as f64 / own * SECOND as f64) as i64;
                    let v: Vec<f32> = (0..480)
                        .flat_map(|i| {
                            let t = at + (i as f64 / own * SECOND as f64) as i64 - self.lit;
                            [if self.clicks && (0..SECOND / 50).contains(&t) { 0.7 } else { 0.0 }; 2]
                        })
                        .collect();
                    for l in 0..2 {
                        self.e.take(Msg::Sound(l, at, v.clone()), self.now);
                    }
                    self.given += 480;
                }
                while let Ok(m) = self.rx.try_recv() {
                    self.e.take(m, self.now);
                }
                self.e.tick(self.now);
            }
        }
        /// Time goes on, but nobody is awake.
        fn sleep(&mut self, seconds: i64) {
            self.now += seconds * SECOND;
            self.given += seconds * 48_000;
        }
        fn made(&mut self) -> crate::tape::Made {
            loop {
                match self.news.recv_timeout(Duration::from_secs(20)).expect("no file came") {
                    News::Made(m) | News::Saved(m) => return m,
                    _ => {}
                }
            }
        }
        fn stop(&mut self) -> PathBuf {
            self.act(Do::Stop);
            self.pass(0.5);
            let m = self.made();
            assert_eq!((m.why, m.last), (Why::Asked, true));
            m.path.unwrap()
        }
    }
    const ALL: Hear = Hear { system: true, microphone: true };
    fn movie(p: &std::path::Path) -> Movie {
        let m = Movie::read(&mut std::fs::File::open(p).unwrap()).unwrap();
        assert!(m.whole);
        m
    }
    fn frames(p: &std::path::Path) -> Vec<(i64, u32)> {
        let mut r = Reader::video(p, Form::Colours).unwrap();
        std::iter::from_fn(|| r.frame().unwrap()).map(|f| (f.time, number(&f))).collect()
    }

    #[test]
    fn an_hour_with_a_wrong_sound_clock_stays_in_step() {
        let mut s = Set::new("hour", Hear { system: true, microphone: false });
        s.ppm = 180.0;
        s.record();
        // The picture changes once a minute with a click, and is still in between.
        for i in 1..=60 {
            s.pass(60.0 - if i == 1 { 0.0 } else { 0.013 });
            s.show(i % 30);
            s.pass(0.013);
        }
        s.pass(2.0);
        let path = s.stop();
        let m = movie(&path);
        assert!((m.seconds() - 3602.0).abs() < 0.1, "{}", m.seconds());
        assert!((m.len(0) as f64 / 90_000.0 - m.len(1) as f64 / 48_000.0).abs() < 0.001);
        // About one picture in a second: a still screen costs nothing.
        assert!(m.samples[0].len() < 3700, "{}", m.samples[0].len());
        let pcm = sound(&path, 0).unwrap();
        let mut worst = 0.0f64;
        let mut last = 0;
        for (time, n) in frames(&path) {
            if n != last {
                last = n;
                let seen = time as f64 / SECOND as f64;
                let heard = onset(&pcm, ((seen - 0.2) * 48_000.0) as usize) as f64 / 48_000.0;
                worst = worst.max((seen - heard).abs());
            }
        }
        println!("sound at most {:.2} ms off in an hour, {} pictures, {} KB", worst * 1000.0, m.samples[0].len(), std::fs::metadata(&path).unwrap().len() / 1024);
        assert!(worst < 0.002, "{worst}");
    }
    #[test]
    fn a_pause_is_not_recorded_and_changes_nothing_afterwards() {
        let mut s = Set::new("pause", ALL);
        s.record();
        for i in 1..=60 {
            s.pass(1.0 / 30.0);
            s.show(i % 30);
        }
        for _ in 0..3 {
            s.act(Do::Pause);
            // What happens now is seen and heard by nobody.
            for _ in 0..30 {
                s.pass(0.05);
                s.show(35);
            }
            s.pass(0.5);
            s.show(0);
            s.pass(0.1);
            s.act(Do::Resume);
            s.pass(0.5);
            s.show(20);
            s.pass(0.5);
        }
        let path = s.stop();
        let m = movie(&path);
        assert_eq!(m.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Screen", "All sound", "System", "Microphone", "Game"]);
        assert!((m.seconds() - 5.0).abs() < 0.05, "{}", m.seconds());
        let f = frames(&path);
        assert!(f.iter().all(|f| f.1 != 35));
        for track in 0..3 {
            let pcm = sound(&path, track).unwrap();
            for (i, (time, _)) in f.windows(2).filter(|w| w[0].1 == 0 && w[1].1 == 20 && w[1].0 > 2 * SECOND).map(|w| w[1]).enumerate() {
                let seen = time as f64 / SECOND as f64;
                let heard = onset(&pcm, ((seen - 0.2) * 48_000.0) as usize) as f64 / 48_000.0;
                assert!((seen - heard).abs() < 0.002, "pause {i}, track {track}: {seen} {heard}");
            }
        }
    }
    #[test]
    fn a_lost_graphics_device_costs_only_the_moment() {
        let mut s = Set::new("lost", Hear { system: true, microphone: false });
        s.record();
        for i in 1..=30 {
            s.pass(1.0 / 30.0);
            s.show(i);
        }
        s.shows.lock().unwrap().refuses = 1;
        let turn = s.e.turn;
        s.e.take(Msg::Encoder(turn, Said::Broken), s.now);
        // It fails once more, and is there again after a second and a half: the sound goes on.
        s.pass(3.0);
        s.show(5);
        s.pass(1.0);
        let path = s.stop();
        let news: Vec<_> = s.news.try_iter().collect();
        assert!(news.is_empty());
        let m = movie(&path);
        assert!((m.seconds() - 5.0).abs() < 0.05, "{}", m.seconds());
        let f = frames(&path);
        assert_eq!(f.last().unwrap().1, 5);
        let (seen, pcm) = (f.iter().rev().find(|f| f.1 != 5).unwrap().0, sound(&path, 0).unwrap());
        let change = f.iter().find(|f| f.0 > seen).unwrap().0 as f64 / SECOND as f64;
        assert!((onset(&pcm, 3 * 48_000 + 24_000) as f64 / 48_000.0 - change).abs() < 0.002);
    }
    #[test]
    fn another_encoder_means_another_file() {
        let mut s = Set::new("other", Hear::default());
        s.record();
        s.pass(2.0);
        // The device came back as another one, which encodes in another size.
        s.e.plan.shape = Shape { w: 640, h: 360, fps: 30 };
        let turn = s.e.turn;
        s.e.take(Msg::Encoder(turn, Said::Broken), s.now);
        s.pass(3.0);
        s.act(Do::Stop);
        s.pass(0.5);
        let (a, b) = (s.made(), s.made());
        assert_eq!((a.why, a.last, b.why, b.last), (Why::Changed, false, Why::Asked, true));
        assert!((movie(&a.path.unwrap()).seconds() - 2.0).abs() < 1.1);
        assert!((movie(&b.path.unwrap()).seconds() - 2.5).abs() < 0.1);
    }
    #[test]
    fn a_closed_window_ends_the_recording_cleanly() {
        let mut s = Set::new("closed", Hear { system: true, microphone: false });
        s.record();
        s.pass(2.0);
        s.shows.lock().unwrap().gone = true;
        s.pass(1.0);
        let m = s.made();
        assert!((movie(&m.path.unwrap()).seconds() - 2.0).abs() < 0.05);
    }
    #[test]
    fn a_game_joining_replay_has_its_own_sound_before_and_after_trimming() {
        use crate::store::Room;
        use crate::trim::{trim, Cut};
        let mut s = Set::new("game-sound", ALL);
        // Supply independent bursts instead of the usual click duplicated on both inputs.
        s.given = 10 * 48_000;
        s.act(Do::Replay(Some(Limits { seconds: 5, bytes: 10 << 20 })));
        s.record();
        s.pass(0.3);
        let burst = |s: &mut Set, lane| {
            let pcm = (0..4800).flat_map(|i| [(i as f32 * 0.12).sin() * 0.4; 2]).collect();
            s.e.take(Msg::Sound(lane, s.now, pcm), s.now);
            s.pass(0.5);
        };
        burst(&mut s, 0);
        // The game opens on a second screen. Record an unmistakably different picture.
        s.act(Do::Follow(Box::new(Made(Arc::new(Mutex::new(Shows { at: s.now, number: 17, ..Shows::default() }))))));
        burst(&mut s, crate::sound::GAME);
        burst(&mut s, 1);
        burst(&mut s, 0);
        s.act(Do::Save(s.names("late")));
        s.pass(0.5);
        let replay = s.made().path.unwrap();
        let recording = s.stop();
        let pictures = frames(&replay);
        assert_eq!((pictures.first().unwrap().1, pictures.last().unwrap().1), (0, 17));
        let room = Room::new(&s.dir.0, "cut").unwrap();
        let cut = room.to.clone();
        trim(&replay, room, Cut::near(0.0, 2.1, movie(&replay).seconds())).unwrap();
        for path in [&recording, &replay, &cut] {
            let m = movie(path);
            assert_eq!(m.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Screen", "All sound", "System", "Microphone", "Game"]);
            for (i, expected) in [[true; 4], [true, false, false, true], [false, false, true, false], [false, true, false, false]].into_iter().enumerate() {
                assert_eq!(m.tracks[i + 1].main, i == 0);
                assert_eq!(m.len(i + 1), m.len(1));
                let pcm = sound(path, i as u32).unwrap();
                let heard = [0, 1, 2, 3].map(|n| {
                    let at = 96_000 * n / 2 + 30_000;
                    pcm[at..at + 6000].iter().any(|x| x.abs() > 0.1)
                });
                assert_eq!(heard, expected, "track {i}");
            }
        }
        println!("Decoded recording, replay and trim. Each has a mix, two desktop bursts, one microphone burst and one separate game burst. Replay contains both screens.");
    }
    #[test]
    fn a_replay_is_saved_while_it_goes_on_and_while_a_recording_runs() {
        let mut s = Set::new("replay", Hear { system: true, microphone: false });
        s.act(Do::Replay(Some(Limits { seconds: 5, bytes: 50 << 20 })));
        s.pass(0.1);
        let mut n = 0;
        let mut run = |s: &mut Set, seconds: u32| {
            for _ in 0..seconds * 2 {
                s.pass(0.5);
                n += 1;
                s.show(n % 30);
            }
        };
        run(&mut s, 12);
        s.record();
        run(&mut s, 2);
        let names = s.names("clip");
        s.act(Do::Save(names));
        run(&mut s, 2);
        let clip = s.made().path.unwrap();
        // The recording began within what the replay holds, and neither takes from the other.
        let path = s.stop();
        assert!((movie(&path).seconds() - 4.0).abs() < 0.05);
        let m = movie(&clip);
        assert!((5.0..=7.1).contains(&m.seconds()), "{}", m.seconds());
        let f = frames(&clip);
        // It ends with what was on the screen when it was saved: the 28th change.
        assert_eq!(f.last().unwrap().1, 28);
        let pcm = sound(&clip, 0).unwrap();
        let change = f.iter().find(|x| x.1 == 27).unwrap().0 as f64 / SECOND as f64;
        assert!((onset(&pcm, ((change - 0.2) * 48_000.0) as usize) as f64 / 48_000.0 - change).abs() < 0.002);
        // Off means that nothing is kept.
        s.act(Do::Replay(None));
        assert_eq!(s.e.kept(), 0);
    }
    #[test]
    fn the_time_in_which_the_computer_slept_is_left_out() {
        let mut s = Set::new("slept", ALL);
        s.act(Do::Replay(Some(Limits { seconds: 60, bytes: 50 << 20 })));
        s.record();
        s.pass(1.0);
        s.show(10);
        s.pass(1.0);
        // A replay of the time before it is asked for just then.
        let names = s.names("before");
        s.act(Do::Save(names));
        s.sleep(3600);
        s.pass(1.0);
        s.show(20);
        s.pass(1.0);
        let names = s.names("after");
        s.act(Do::Save(names));
        s.pass(0.5);
        s.act(Do::Stop);
        s.pass(0.5);
        let (mut files, mut slept) = (0, 0);
        while files < 3 {
            match s.news.recv_timeout(Duration::from_secs(20)).expect("a file is missing") {
                News::Slept(t) => slept += t,
                News::Made(_) | News::Saved(_) => files += 1,
                _ => {}
            }
        }
        assert!((slept - 3600 * SECOND).abs() < SECOND / 10, "{slept}");
        let path = s.dir.0.join("rec1.mp4");
        let m = movie(&path);
        assert!((m.seconds() - 4.5).abs() < 0.05, "{}", m.seconds());
        assert_eq!(m.len(0) * 48 / 90, m.len(1));
        let long = |n: &str| movie(&s.dir.0.join(n)).seconds();
        assert!((long("before1.mp4") - 2.0).abs() < 0.05, "{}", long("before1.mp4"));
        assert!((long("after1.mp4") - 2.0).abs() < 0.05, "{}", long("after1.mp4"));
        // Pictures and sound still belong together, in each track, before and after.
        let f = frames(&path);
        for track in 0..3 {
            let pcm = sound(&path, track).unwrap();
            for n in [10, 20] {
                let seen = f.iter().find(|f| f.1 == n).unwrap().0 as f64 / SECOND as f64;
                let heard = onset(&pcm, ((seen - 0.2) * 48_000.0) as usize) as f64 / 48_000.0;
                assert!((seen - heard).abs() < 0.002, "track {track}: {seen} {heard}");
            }
        }
    }
    #[test]
    fn footage_has_gaps_where_nothing_was_to_be_seen() {
        use crate::footage::{Footage, Kind, Limits as Bounds, RATE};
        let mut s = Set::new("foot", Hear { system: true, microphone: false });
        let footage = Footage::open(&s.dir.0, Bounds { long: 3600 * RATE, bytes: 1 << 40, floor: 0 }).unwrap();
        s.act(Do::Footage(Some(Footing { footage: footage.clone(), wall: Box::new(|t| (t / 10_000) as u64) })));
        for i in 1..=24 {
            s.pass(0.5);
            s.show(i);
        }
        s.act(Do::Mark(s.now - SECOND, Mark::new(Kind::Marker, 1, None)));
        s.sleep(3600);
        s.pass(2.0);
        // The screen is gone for a while, and with it the pictures.
        s.shows.lock().unwrap().refuses = 1;
        let turn = s.e.turn;
        s.e.take(Msg::Encoder(turn, Said::Broken), s.now);
        s.pass(3.0);
        s.show(29);
        s.pass(1.0);
        s.act(Do::End);
        s.pass(0.5);
        assert!(s.e.done());
        s.e.disks.drain(..).for_each(|d| d.join().unwrap());
        let l = footage.list();
        let long: Vec<f64> = l.sessions.iter().map(|s| (s.to - s.from) as f64 / RATE as f64).collect();
        assert_eq!(long.len(), 3, "{l:?}");
        assert!((long[0] - 12.0).abs() < 0.05 && (long[1] - 2.0).abs() < 0.05 && (long[2] - 2.5).abs() < 0.1, "{long:?}");
        assert!(l.sessions[1].gap.unwrap().abs_diff(3_600_000) < 100 && l.sessions[2].gap.unwrap().abs_diff(1500) < 100);
        assert!((l.marks[0].at as f64 / RATE as f64 - 11.0).abs() < 0.05);
        // The click is heard when its picture is seen, in the middle of it as well.
        let p = crate::clips::piece(&footage, 5 * RATE, 11 * RATE).unwrap();
        let (mut r, pcm) = (p.pictures(Form::Colours).unwrap(), p.sound().unwrap());
        let f: Vec<_> = std::iter::from_fn(|| r.frame().unwrap()).map(|f| (f.time, number(&f))).collect();
        let seen = f.iter().find(|f| f.1 == 20).unwrap().0 as f64 / SECOND as f64;
        let heard = onset(&pcm, ((seen - 0.2) * 48_000.0) as usize) as f64 / 48_000.0;
        assert!((seen - heard).abs() < 0.002, "{seen} {heard}");
    }
    #[test]
    fn a_replay_that_was_asked_for_is_saved_although_it_is_switched_off() {
        let mut s = Set::new("off", Hear { system: true, microphone: false });
        s.act(Do::Replay(Some(Limits { seconds: 60, bytes: 50 << 20 })));
        s.pass(2.0);
        let names = s.names("clip");
        s.act(Do::Save(names));
        s.act(Do::Replay(None));
        s.pass(0.5);
        assert!((movie(&s.made().path.unwrap()).seconds() - 2.0).abs() < 0.05);
        assert_eq!(s.e.kept(), 0, "and then it is gone");
    }
    #[test]
    fn a_slow_disk_is_waited_for_at_the_end() {
        let dir = Folder::new("slow");
        let (tell, rx) = channel();
        let (say, news) = channel();
        let say = Mutex::new(say);
        let shows = Arc::new(Mutex::new(Shows { at: now(), ..Default::default() }));
        let plan = Plan { shape: Shape { w: 320, h: 180, fps: 30 }, bits: None, hear: Hear::default(), kind: D3D_DRIVER_TYPE_WARP, card: false };
        let path = dir.0.join("a.mp4");
        let slow: Names = Box::new(move || {
            std::thread::sleep(Duration::from_millis(400));
            path.clone()
        });
        let to = tell.clone();
        let ends = std::thread::spawn(move || {
            let hears: Hears = Arc::new(move |n| say.lock().unwrap().send(n).unwrap());
            run(Engine::new(plan, Box::new(Made(shows)), to, hears, now()), rx)
        });
        tell.send(Msg::Do(Do::Replay(Some(Limits { seconds: 60, bytes: 50 << 20 })))).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        for d in [Do::Save(slow), Do::Replay(None), Do::End] {
            tell.send(Msg::Do(d)).unwrap();
        }
        ends.join().unwrap();
        let saved = news.try_iter().find_map(|n| if let News::Saved(m) = n { m.path } else { None });
        movie(&saved.expect("it did not wait"));
    }
    #[test]
    fn a_killed_recording_is_whole_up_to_the_last_half_second() {
        let mut s = Set::new("killed", Hear { system: true, microphone: false });
        s.record();
        for i in 1..=100 {
            s.pass(1.0 / 30.0);
            s.show(i % 30);
        }
        // The file as it is on the disk at this moment, a little torn at the end.
        let part = s.dir.0.join("rec1.mp4.part");
        let whole = |at: &std::path::Path| std::fs::metadata(at).map_or(0, |m| m.len());
        let mut size = whole(&part);
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(20));
            if std::mem::replace(&mut size, whole(&part)) == whole(&part) && size > 0 {
                break;
            }
        }
        let torn = s.dir.0.join("torn.mp4");
        std::fs::copy(&part, &torn).unwrap();
        let mut f = std::fs::File::options().read(true).append(true).open(&torn).unwrap();
        std::io::Write::write_all(&mut f, &[0, 0, 9, 9, b'm', b'o', b'o', b'f', 1, 2, 3]).unwrap();
        drop(f);
        let f = std::fs::File::options().read(true).write(true).open(&torn).unwrap();
        assert!(crate::mp4::repair(f).unwrap());
        let m = movie(&torn);
        assert!(m.seconds() > 100.0 / 30.0 - 0.7, "{}", m.seconds());
        let f = frames(&torn);
        assert_eq!(f.len(), m.samples[0].len(), "every picture can be decoded");
    }
}
