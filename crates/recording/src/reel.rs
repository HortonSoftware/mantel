//! Writes the footage of background recording: what comes out of the encoders goes into one short video after another. Each begins with a
//! key, and ends on the edge of a packet of sound exactly where the next one begins, so they can be put together again without a seam.
//!
//! All of it happens on a thread of its own. If the disk is too slow, a gap comes of it, and not a queue that grows.
use crate::aac::PACKET as SAMPLES;
use crate::footage::{form, Footage, Info, Mark, STEP};
use crate::mp4::{Part, Writer, PACKET, VIDEO_RATE};
use crate::step::{place, time};
use crate::tape::{silence, tracks, Hear, Sound};
use crate::video::{Packet, SECOND};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long one video is at least. It ends with the next key.
pub const LONG: i64 = 10 * SECOND;
/// How much of it is written at once, which is also what a crash costs.
const FRAGMENT: u64 = VIDEO_RATE as u64 / 2;
/// Sound comes a moment after its pictures. If it does not come at all, nobody waits longer than this.
const LATE: Duration = Duration::from_secs(3);
/// More than this never waits for the disk.
const WAITS: usize = 64 << 20;

/// Up to which place there is footage now.
pub type Told = Box<dyn FnOnce(u64) + Send>;
pub type Went = Box<dyn FnOnce(io::Result<()>) + Send>;
enum Roll {
    /// What decoders have to know. Another one begins another video.
    Config(Vec<u8>),
    Video(Arc<Packet>),
    Sound(Sound),
    Pause(i64),
    Resume(i64),
    /// Ends the video with the first key from a moment on, and says when it is there.
    Cut(i64, Told),
    Mark(i64, Mark),
    /// Deletes all, also what is being written.
    Forget(Went),
    Finish,
}

pub struct Job {
    pub footage: Footage,
    pub size: (u32, u32),
    pub fps: u32,
    pub hear: Hear,
    /// Nothing before this moment is wanted.
    pub from: i64,
    /// The clock on the wall at a moment, in milliseconds since 1970.
    pub wall: Box<dyn Fn(i64) -> u64 + Send>,
    /// It cannot write any more, and has ended.
    pub trouble: Box<dyn Fn(io::Error) + Send>,
}

pub struct Reel {
    to: Sender<Roll>,
    thread: Option<JoinHandle<()>>,
    waits: Arc<AtomicUsize>,
    most: usize,
    /// The disk is behind, so nothing is handed over.
    choked: bool,
}
impl Reel {
    pub fn new(job: Job) -> io::Result<Reel> {
        let (to, rx) = channel();
        let waits = Arc::new(AtomicUsize::new(0));
        let w = waits.clone();
        let thread = std::thread::Builder::new().name("footage".into()).spawn(move || run(Rolls::new(job), rx, &w))?;
        Ok(Reel { to, thread: Some(thread), waits, most: WAITS, choked: false })
    }
    fn put(&self, r: Roll) {
        // It ends only when it is told to.
        let _ = self.to.send(r);
    }
    pub fn config(&self, c: &[u8]) {
        self.put(Roll::Config(c.to_vec()));
    }
    pub fn video(&mut self, p: &Arc<Packet>) {
        let waits = self.waits.load(Ordering::Relaxed);
        if self.choked && p.key && waits < self.most / 4 {
            self.choked = false;
            self.put(Roll::Resume(p.time));
        } else if !self.choked && waits > self.most {
            self.choked = true;
            self.put(Roll::Pause(p.time));
        }
        if !self.choked {
            self.waits.fetch_add(p.data.len(), Ordering::Relaxed);
            self.put(Roll::Video(p.clone()));
        }
    }
    pub fn sound(&self, s: &Sound) {
        if !self.choked {
            self.put(Roll::Sound(s.clone()));
        }
    }
    pub fn pause(&self, at: i64) {
        self.put(Roll::Pause(at));
    }
    pub fn resume(&self, at: i64) {
        self.put(Roll::Resume(at));
    }
    pub fn cut(&self, at: i64, told: Told) {
        self.put(Roll::Cut(at, told));
    }
    pub fn mark(&self, at: i64, m: Mark) {
        self.put(Roll::Mark(at, m));
    }
    pub fn forget(&self, went: Went) {
        self.put(Roll::Forget(went));
    }
    /// After a pause. Whoever ends the program has to wait for the thread first.
    pub fn finish(mut self) -> Option<JoinHandle<()>> {
        self.put(Roll::Finish);
        self.thread.take()
    }
}

fn run(mut r: Rolls, rx: Receiver<Roll>, waits: &AtomicUsize) {
    let mut works = true;
    loop {
        let next = if r.closing.is_empty() { rx.recv().map_err(RecvTimeoutError::from) } else { rx.recv_timeout(LATE / 4) };
        let mut end = false;
        let went = match next {
            Ok(m) => {
                if let Roll::Video(p) = &m {
                    waits.fetch_sub(p.data.len(), Ordering::Relaxed);
                }
                end = matches!(m, Roll::Finish);
                match m {
                    // Whoever waits for something still has to be told.
                    Roll::Cut(_, told) if !works => {
                        told(r.footage.list().sessions.last().map_or(0, |s| s.to));
                        Ok(())
                    }
                    Roll::Forget(went) if !works => {
                        went(r.footage.clear());
                        Ok(())
                    }
                    m if works => r.take(m),
                    _ => Ok(()),
                }
            }
            Err(RecvTimeoutError::Timeout) => r.close(false),
            Err(RecvTimeoutError::Disconnected) => {
                end = true;
                r.close(true)
            }
        };
        if let Err(e) = went {
            works = false;
            r.give_up(true);
            (r.trouble)(e);
        }
        if end {
            return;
        }
    }
}

/// A video that is being written.
struct Open {
    info: Info,
    path: PathBuf,
    w: Writer<File>,
    /// Which packets of sound are in it. The end is known when the next one begins.
    from: i64,
    to: i64,
    parts: Vec<Part>,
    /// The newest picture and its place. How long it is seen is known when the next one comes.
    held: Option<(u64, Arc<Packet>)>,
    /// How many packets each track with sound has.
    count: Vec<i64>,
    /// When its first picture was seen.
    key: i64,
    settled: i64,
    /// No other picture comes for it.
    full: bool,
    since: Instant,
    told: Vec<Told>,
}
impl Open {
    fn picture(&mut self, p: &Arc<Packet>) -> io::Result<()> {
        let mut at = ((p.time - time(self.from * SAMPLES as i64)).max(0) * 9 / 1000) as u64;
        match self.held.take() {
            // The first one is there from the start on. The head says when it really came.
            None => {
                self.info.lead = at as u32;
                at = 0;
            }
            Some((from, old)) => {
                at = at.max(from + 1);
                self.parts[0].add(&old.data, (at - from) as u32, old.key);
            }
        }
        self.held = Some((at, p.clone()));
        if self.parts[0].len() >= FRAGMENT {
            self.write()?;
            if p.time - self.settled > 2 * SECOND {
                self.settled = p.time;
                self.w.settle()?;
            }
        }
        Ok(())
    }
    fn write(&mut self) -> io::Result<()> {
        self.w.add(&self.parts)?;
        self.parts.iter_mut().enumerate().for_each(|(i, p)| *p = Part::new(i));
        Ok(())
    }
    /// The packet `i` of a track. What is missing before it is silence.
    fn sound(&mut self, track: usize, i: i64, data: &[u8]) {
        let Some(n) = self.count.get_mut(track).filter(|n| **n <= i - self.from) else { return };
        while *n < i - self.from {
            *n += 1;
            self.parts[track + 1].add(silence(), PACKET, true);
        }
        *n += 1;
        self.parts[track + 1].add(data, PACKET, true);
    }
    fn complete(&self) -> bool {
        self.full && self.count.iter().all(|n| *n >= self.to - self.from)
    }
    fn finish(mut self, footage: &Footage) -> io::Result<u64> {
        let n = self.to - self.from;
        for t in 0..self.count.len() {
            if self.count[t] < n {
                self.sound(t, self.to - 1, silence());
            }
        }
        if let Some((at, p)) = self.held.take() {
            self.parts[0].add(&p.data, (n as u64 * STEP).saturating_sub(at).max(1) as u32, p.key);
        }
        self.write()?;
        self.info.steps = n as u64;
        self.w.mark(&self.info.head())?;
        drop(self.w.finish()?);
        footage.add(self.info, &self.path)?;
        Ok(self.info.to())
    }
}

/// What the thread does, without the thread.
struct Rolls {
    footage: Footage,
    trouble: Box<dyn Fn(io::Error) + Send>,
    wall: Box<dyn Fn(i64) -> u64 + Send>,
    info: Info,
    hear: Hear,
    config: Vec<u8>,
    now: Option<Open>,
    /// They wait for their last sound.
    closing: VecDeque<Open>,
    /// Sound that came before its picture.
    early: VecDeque<Sound>,
    /// A new run begins with a key from this moment on.
    waits: Option<i64>,
    /// The first packet of the run, and its place in steps.
    run: Option<(i64, u64)>,
    cuts: Vec<(i64, Told)>,
}
impl Rolls {
    fn new(job: Job) -> Rolls {
        let info = Info { w: job.size.0, h: job.size.1, fps: job.fps, ..Info::default() };
        Rolls {
            footage: job.footage,
            trouble: job.trouble,
            wall: job.wall,
            info,
            hear: job.hear,
            config: vec![],
            now: None,
            closing: VecDeque::new(),
            early: VecDeque::new(),
            waits: Some(job.from),
            run: None,
            cuts: vec![],
        }
    }
    fn take(&mut self, m: Roll) -> io::Result<()> {
        match m {
            Roll::Config(c) => {
                if c != self.config {
                    if let Some(o) = &self.now {
                        let end = o.held.as_ref().map_or(o.key, |h| h.1.time);
                        self.pause(end + SECOND / 60);
                        self.waits = Some(end);
                    }
                    self.config = c;
                }
            }
            Roll::Video(p) => self.video(&p)?,
            Roll::Sound(s) => self.sound(s),
            Roll::Pause(t) => {
                self.pause(t);
                self.waits = None;
            }
            Roll::Resume(t) => {
                self.waits = Some(t);
                self.closing.iter_mut().for_each(|o| o.full = true);
            }
            Roll::Cut(at, told) => match (&self.now, self.closing.back_mut()) {
                (Some(_), _) => self.cuts.push((at, told)),
                (None, Some(o)) => o.told.push(told),
                _ => told(self.footage.list().sessions.last().map_or(0, |s| s.to)),
            },
            Roll::Mark(t, m) => self.mark(t, m),
            Roll::Forget(went) => {
                // It goes on with the next key.
                if self.now.is_some() {
                    self.waits = Some(i64::MIN);
                }
                self.give_up(false);
                went(self.footage.clear());
            }
            Roll::Finish => {
                self.waits = None;
                return self.close(true);
            }
        }
        self.close(false)
    }

    fn video(&mut self, p: &Arc<Packet>) -> io::Result<()> {
        let at = (place(p.time) / SAMPLES as f64).floor() as i64;
        if let Some(o) = &mut self.now {
            // Sound that is in it already stays there.
            let at = at.max(o.from + o.count.iter().copied().max().unwrap_or(0));
            if p.key && at <= o.from && self.cuts.iter().any(|c| p.time >= c.0) {
                // It has only just begun, so all that is asked for is in the ones before it.
                let begun = o.info.from();
                let went = o.picture(p);
                for (_, told) in std::mem::take(&mut self.cuts) {
                    match self.closing.back_mut() {
                        Some(o) => o.told.push(told),
                        None => told(begun),
                    }
                }
                return went;
            }
            if !(p.key && at > o.from && (p.time - o.key >= LONG || self.cuts.iter().any(|c| p.time >= c.0))) {
                return o.picture(p);
            }
            let next = (o.info.run, o.info.at + (at - o.from) as u64);
            self.end(at);
            self.closing.iter_mut().for_each(|o| o.full = true);
            return self.begin(at, p, Some(next));
        }
        // It was still in the encoder when the pause began.
        if let Some(o) = self.closing.back_mut().filter(|o| !o.full && p.time < time(o.to * SAMPLES as i64)) {
            return o.picture(p);
        }
        if p.key && self.waits.is_some_and(|w| p.time >= w) && !self.config.is_empty() {
            self.waits = None;
            let from = at.max(self.closing.back().map_or(i64::MIN, |o| o.to));
            self.closing.iter_mut().for_each(|o| o.full = true);
            self.begin(from, p, None)?;
        }
        Ok(())
    }
    fn begin(&mut self, from: i64, p: &Arc<Packet>, run: Option<(u64, u64)>) -> io::Result<()> {
        let tracks = tracks(self.info.w, self.info.h, &self.config, self.hear);
        let n = tracks.len();
        let lead = ((p.time - time(from * SAMPLES as i64)).max(0) * 9 / 1000) as u32;
        let info = Info { form: form(&tracks), wall: (self.wall)(time(from * SAMPLES as i64)), lead, ..self.info };
        let (info, path, w) = self.footage.begin(info, run, tracks)?;
        let mut o = Open {
            info,
            path,
            w,
            from,
            to: i64::MAX,
            parts: (0..n).map(Part::new).collect(),
            held: None,
            count: vec![0; n - 1],
            key: p.time,
            settled: p.time,
            full: false,
            since: Instant::now(),
            told: vec![],
        };
        if run.is_none() {
            self.run = Some((from, info.at));
        }
        let went = o.picture(p);
        self.now = Some(o);
        std::mem::take(&mut self.early).into_iter().for_each(|s| self.sound(s));
        went
    }
    fn sound(&mut self, s: Sound) {
        let o = self.closing.iter_mut().chain(&mut self.now).find(|o| (o.from..o.to).contains(&s.1));
        match o {
            Some(o) => o.sound(s.0, s.1, &s.2),
            None => {
                self.early.push_back(s);
                // Two seconds. No encoder takes that long for a picture.
                if self.early.len() > 94 * self.hear.names().len() {
                    self.early.pop_front();
                }
            }
        }
    }
    /// What is being written ends before this packet, and only its last sound and pictures still come.
    fn end(&mut self, to: i64) {
        if let Some(mut o) = self.now.take() {
            (o.to, o.since) = (to, Instant::now());
            self.footage.ends(o.info.number, o.info.at + (to - o.from) as u64);
            o.told = std::mem::take(&mut self.cuts).into_iter().map(|c| c.1).collect();
            self.closing.push_back(o);
        }
    }
    fn pause(&mut self, at: i64) {
        if let Some(o) = &self.now {
            let least = o.from + o.count.iter().copied().max().unwrap_or(0).max(1);
            self.end(((place(at) / SAMPLES as f64).round() as i64).max(least));
        }
    }
    /// Finishes those that are complete, and with `all` the others too.
    fn close(&mut self, all: bool) -> io::Result<()> {
        if all {
            if let Some(o) = &self.now {
                let end = o.held.as_ref().map_or(o.key, |h| h.1.time);
                self.pause(end + SECOND / 60);
            }
        }
        while self.closing.front().is_some_and(|o| all || o.complete() || o.since.elapsed() > LATE) {
            let Some(mut o) = self.closing.pop_front() else { break };
            let (number, told) = (o.info.number, std::mem::take(&mut o.told));
            match o.finish(&self.footage) {
                Ok(to) => told.into_iter().for_each(|t| t(to)),
                Err(e) => {
                    self.footage.salvage(number);
                    // They are told with the others when all is given up.
                    self.cuts.extend(told.into_iter().map(|t| (0, t)));
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    /// Lets go of what is being written, and keeps what it can of it or nothing. Whoever waits is told how far it goes then.
    fn give_up(&mut self, keep: bool) {
        let open: Vec<Open> = self.closing.drain(..).chain(self.now.take()).collect();
        let mut told: Vec<Told> = std::mem::take(&mut self.cuts).into_iter().map(|c| c.1).collect();
        for o in open {
            self.footage.used(o.info.at + (o.count.iter().copied().max().unwrap_or(0).max(((o.held.map_or(0, |h| h.0)) / STEP) as i64) + 1) as u64);
            told.extend(o.told);
            drop(o.w);
            match keep {
                true => self.footage.salvage(o.info.number),
                false => self.footage.drop_part(&o.path, o.info.number),
            }
        }
        let to = self.footage.list().sessions.last().map_or(0, |s| s.to);
        told.into_iter().for_each(|t| t(to));
    }
    /// It is put where the pictures of that moment are. Without any it is nowhere.
    fn mark(&mut self, t: i64, m: Mark) {
        let Some((from, at)) = self.run.filter(|_| self.now.is_some()) else { return };
        let steps = place(t) / SAMPLES as f64 - from as f64;
        // What was a moment before the first picture is meant to be on it.
        if steps > -(2.0 * STEPS_A_SECOND) {
            // Footage without its mark is better than none.
            let _ = self.footage.mark(m, ((at as f64 + steps.max(0.0)) * STEP as f64) as u64);
        }
    }
}
const STEPS_A_SECOND: f64 = VIDEO_RATE as f64 / STEP as f64;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footage::tests::ROOM;
    use crate::footage::{Kind, Limits, RATE};
    use crate::mp4::Movie;
    use crate::read::tests::Folder;
    use std::sync::Mutex;

    struct Set {
        r: Rolls,
        f: Footage,
        d: Folder,
    }
    impl Set {
        fn new(name: &str, limits: Limits) -> Set {
            let d = Folder::new(name);
            let f = Footage::open_with(&d.0, limits, Box::new(|_| u64::MAX)).unwrap();
            Set::on(f, d)
        }
        fn on(f: Footage, d: Folder) -> Set {
            let job = Job {
                footage: f.clone(),
                size: (64, 64),
                fps: 60,
                hear: Hear { system: true, microphone: false },
                from: 0,
                wall: Box::new(|t| 1_000_000 + (t / 10_000) as u64),
                trouble: Box::new(|_| {}),
            };
            let mut r = Rolls::new(job);
            r.take(Roll::Config(vec![1, 2, 3])).unwrap();
            Set { r, f, d }
        }
        /// Pictures from one moment to another at times that lie on no edge, and their sound a quarter of a second later.
        fn feed(&mut self, from: i64, to: i64, key: i64) {
            for i in 0.. {
                let t = from + i * SECOND / 60;
                if t >= to {
                    break;
                }
                self.r.take(Roll::Video(Arc::new(Packet { data: t.to_be_bytes().to_vec(), time: t, key: i % (key * 60) == 0 }))).unwrap();
                self.hear(t - SECOND / 4, t - SECOND / 4 + SECOND / 60, from);
            }
        }
        fn hear(&mut self, from: i64, to: i64, least: i64) {
            let n = |t: i64| (place(t) / 1024.0).ceil() as i64;
            for i in n(from).max(n(least)).max(0)..n(to) {
                for lane in 0..self.r.hear.names().len() {
                    self.r.take(Roll::Sound((lane, i, Arc::from(i.to_be_bytes().as_slice())))).unwrap();
                }
            }
        }
    }
    /// Which packets of sound are in it, in turn.
    fn heard(f: &Footage) -> Vec<i64> {
        let mut out = vec![];
        for (i, mut file) in f.take(0, u64::MAX) {
            let m = Movie::read(&mut file).unwrap();
            assert!(m.whole && m.samples[1].len() as u64 == i.steps);
            for s in &m.samples[1] {
                let mut b = vec![0; s.size as usize];
                io::Seek::seek(&mut file, io::SeekFrom::Start(s.at)).unwrap();
                io::Read::read_exact(&mut file, &mut b).unwrap();
                out.push(b.try_into().map_or(-1, i64::from_be_bytes));
            }
        }
        out
    }

    #[test]
    fn videos_follow_each_other_without_a_seam() {
        let mut s = Set::new("reel", ROOM);
        s.feed(123_456, 47 * SECOND, 2);
        s.r.take(Roll::Pause(47 * SECOND)).unwrap();
        s.hear(47 * SECOND - SECOND / 4, 47 * SECOND, 0);
        s.r.take(Roll::Finish).unwrap();
        let l = s.f.list();
        assert_eq!(l.sessions.len(), 1);
        assert!((l.seconds() - 47.0).abs() < 0.05, "{}", l.seconds());
        let parts = s.f.take(0, u64::MAX);
        assert_eq!(parts.len(), 5);
        assert!(parts.iter().all(|p| p.0.lead < STEP as u32));
        // Each packet once, in order, none left out but what silence stands for at the very start.
        let all = heard(&s.f);
        assert!(all.iter().skip(1).enumerate().all(|(n, i)| *i == n as i64 + 1), "{all:?}");
        // Each picture is where it was seen, at the seams as well.
        let mut seen = 0;
        for (i, mut f) in parts {
            let m = Movie::read(&mut f).unwrap();
            for (n, p) in m.samples[0].iter().enumerate() {
                let mut b = [0; 8];
                io::Seek::seek(&mut f, io::SeekFrom::Start(p.at)).unwrap();
                io::Read::read_exact(&mut f, &mut b).unwrap();
                let at = i.from() + if n == 0 { i.lead as u64 } else { p.time };
                assert!((at as i64 - i64::from_be_bytes(b) * 9 / 1000).abs() <= 2);
                seen += 1;
            }
        }
        assert_eq!(seen, 47 * 60);
    }
    #[test]
    fn a_pause_is_a_gap_and_late_pictures_still_count() {
        let mut s = Set::new("reel-pause", ROOM);
        s.feed(0, 3 * SECOND, 2);
        s.r.take(Roll::Pause(3 * SECOND + SECOND / 30)).unwrap();
        // It comes out of the encoder only now.
        s.r.take(Roll::Video(Arc::new(Packet { data: vec![9], time: 3 * SECOND, key: false }))).unwrap();
        s.hear(3 * SECOND - SECOND / 4, 4 * SECOND, 0);
        s.r.take(Roll::Resume(20 * SECOND)).unwrap();
        s.feed(20 * SECOND, 24 * SECOND, 2);
        s.r.take(Roll::Mark(22 * SECOND, Mark::new(Kind::Marker, 7, None))).unwrap();
        s.r.take(Roll::Pause(24 * SECOND)).unwrap();
        s.r.take(Roll::Finish).unwrap();
        let l = s.f.list();
        assert_eq!(l.sessions.len(), 2);
        assert!((l.sessions[0].to as f64 / RATE as f64 - 3.033).abs() < 0.03);
        assert!(l.sessions[1].gap.unwrap().abs_diff(16_966) < 50, "{:?}", l.sessions[1]);
        assert_eq!(l.sessions[0].to, l.sessions[1].from);
        assert!((l.marks[0].at - l.sessions[1].from).abs_diff(2 * RATE) < 2 * STEP, "{:?}", l.marks);
        let m = Movie::read(&mut s.f.take(0, 1)[0].1).unwrap();
        assert_eq!(m.samples[0].len(), 181);
    }
    #[test]
    fn a_cut_says_when_all_up_to_it_is_there() {
        let mut s = Set::new("reel-cut", ROOM);
        s.feed(0, 5 * SECOND, 10);
        let said = Arc::new(Mutex::new(None));
        let on = said.clone();
        s.r.take(Roll::Cut(5 * SECOND, Box::new(move |to| *on.lock().unwrap() = Some(to)))).unwrap();
        assert!(said.lock().unwrap().is_none());
        // The engine gives a key as soon as it can.
        s.hear(5 * SECOND - SECOND / 4, 5 * SECOND, 0);
        s.feed(5 * SECOND, 5 * SECOND + SECOND / 2, 10);
        let to = said.lock().unwrap().expect("half a second is enough");
        assert!(to.abs_diff(5 * RATE) <= STEP);
        assert_eq!(s.f.list().sessions[0].to, to);
        // Again in the same moment as a video begins. Its key was that moment, and the next one can be ten seconds away.
        let mut s2 = Set::new("reel-cut-soon", ROOM);
        s2.r.take(Roll::Video(Arc::new(Packet { data: vec![1], time: SECOND, key: true }))).unwrap();
        let soon = Arc::new(Mutex::new(None));
        let on = soon.clone();
        s2.r.take(Roll::Cut(SECOND + 1000, Box::new(move |to| *on.lock().unwrap() = Some(to)))).unwrap();
        s2.r.take(Roll::Video(Arc::new(Packet { data: vec![1], time: SECOND + 2000, key: true }))).unwrap();
        assert_eq!(*soon.lock().unwrap(), Some(0), "nothing is there yet, and it says so at once");
        // All is deleted while it goes on.
        let (say, hear) = channel();
        s.r.take(Roll::Forget(Box::new(move |r| say.send(r).unwrap()))).unwrap();
        hear.recv().unwrap().unwrap();
        assert!(s.f.list().sessions.is_empty());
        assert!(std::fs::read_dir(s.d.0.join(crate::footage::NAME)).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().contains("mp4")));
        s.feed(6 * SECOND, 8 * SECOND, 2);
        s.r.take(Roll::Finish).unwrap();
        let l = s.f.list();
        assert!((l.seconds() - 2.0).abs() < 0.05 && l.sessions[0].from >= to, "no place is used twice: {l:?}");
    }
    #[test]
    fn two_writers_never_get_the_same_places() {
        let mut old = Set::new("reel-two", ROOM);
        old.feed(0, 7 * SECOND, 2);
        // Other settings: the next one begins while this one still waits for its last sound, and once before it even knows of its end.
        let mut new = Set::on(old.f.clone(), Folder::new("reel-two-new"));
        new.feed(7 * SECOND, 10 * SECOND, 2);
        old.r.take(Roll::Pause(7 * SECOND)).unwrap();
        let mut last = Set::on(old.f.clone(), Folder::new("reel-two-last"));
        new.r.take(Roll::Pause(10 * SECOND)).unwrap();
        last.feed(10 * SECOND, 12 * SECOND, 2);
        for s in [&mut last, &mut new, &mut old] {
            s.r.take(Roll::Finish).unwrap();
        }
        let l = old.f.list();
        assert_eq!(l.sessions.iter().map(|s| ((s.to - s.from) as f64 / RATE as f64).round()).collect::<Vec<_>>(), [7.0, 3.0, 2.0]);
        assert!(l.sessions.windows(2).all(|s| s[0].to <= s[1].from && s[0].start < s[1].start), "{l:?}");
        assert_eq!(l.sessions[1].to, l.sessions[2].from, "nothing is left out where the end is known");
        old.f.close();
        let f = Footage::open(&old.d.0, ROOM).unwrap();
        assert_eq!(f.list(), l);
        f.clear().unwrap();
        assert!(std::fs::read_dir(old.d.0.join(crate::footage::NAME)).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().contains("mp4")));
    }
    #[test]
    fn what_is_still_being_finished_is_deleted_with_the_rest() {
        let mut s = Set::new("reel-forget", ROOM);
        s.feed(0, 13 * SECOND, 2);
        s.r.take(Roll::Pause(13 * SECOND)).unwrap();
        s.f.clear().unwrap();
        s.r.take(Roll::Finish).unwrap();
        assert!(s.f.list().sessions.is_empty());
        assert!(std::fs::read_dir(s.d.0.join(crate::footage::NAME)).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().contains("mp4")));
        // Whoever begins after that is not meant.
        let mut s = Set::on(s.f.clone(), s.d);
        s.feed(20 * SECOND, 22 * SECOND, 2);
        s.r.take(Roll::Finish).unwrap();
        assert_eq!(s.f.list().sessions.len(), 1);
    }
    #[test]
    fn a_disk_that_is_too_slow_makes_a_gap_and_no_queue() {
        let d = Folder::new("reel-slow");
        let f = Footage::open(&d.0, ROOM).unwrap();
        let wall = Box::new(|_| {
            std::thread::sleep(Duration::from_millis(300));
            0
        });
        let job = Job { footage: f.clone(), size: (64, 64), fps: 60, hear: Hear::default(), from: 0, wall, trouble: Box::new(|_| {}) };
        let mut r = Reel::new(job).unwrap();
        r.most = 100_000;
        r.config(&[1, 2, 3]);
        for i in 0..60 {
            r.video(&Arc::new(Packet { data: vec![1; 10_000], time: i * SECOND / 60, key: i % 10 == 0 }));
            assert!(r.waits.load(Ordering::Relaxed) <= 120_000);
        }
        assert!(r.choked);
        std::thread::sleep(Duration::from_millis(600));
        for i in 60..120 {
            r.video(&Arc::new(Packet { data: vec![1; 100], time: i * SECOND / 60, key: i % 10 == 0 }));
        }
        r.pause(2 * SECOND);
        r.finish().unwrap().join().unwrap();
        assert_eq!(f.list().sessions.len(), 2);
    }
}
