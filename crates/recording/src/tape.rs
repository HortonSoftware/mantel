//! Puts encoded pictures and sound into a file. The times of a recording go on while it is paused, those of the file do not. A file is
//! made of spans that begin and end where a packet of sound does, so sound and pictures are moved by exactly the same amount each time,
//! and no number of pauses can bring them apart.
use crate::aac::{Aac, CONFIG};
use crate::mp4::*;
use crate::step::{place, time};
use crate::video::{Packet, SECOND};
use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;

/// One packet of sound: its track among those with sound, which one it is since the start, and its bytes.
pub type Sound = (usize, i64, Arc<[u8]>);

/// Which tracks with sound there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hear {
    pub system: bool,
    pub microphone: bool,
}
impl Hear {
    /// Reserve the game track even before a game opens. Keep the existing microphone number.
    /// Players take the mix first. The remaining tracks are the individual inputs, in lane order.
    pub fn names(self) -> &'static [&'static str] {
        match (self.system, self.microphone) {
            (true, true) => &["All sound", "System", "Microphone", "Game"],
            (true, false) => &["All sound", "System", "Game"],
            (false, true) => &["Microphone"],
            _ => &[],
        }
    }
}
pub fn tracks(w: u32, h: u32, config: &[u8], hear: Hear) -> Vec<Track> {
    let mut t = vec![Track { kind: Kind::Video { w, h }, name: "Screen".into(), config: config.to_vec(), main: true }];
    t.extend(hear.names().iter().enumerate().map(|(i, n)| Track { kind: Kind::Sound, name: n.to_string(), config: CONFIG.to_vec(), main: i == 0 }));
    t
}

/// Packets of sound from `from` up to `to`, which are in the file from `at` on.
struct Span {
    from: i64,
    to: i64,
    at: i64,
    /// The key it began with.
    key: i64,
}
/// A packet of sound in the time of a video track.
const PER: i64 = PACKET as i64 * VIDEO_RATE as i64 / SOUND_RATE as i64;
/// What a crash can cost at most, and a little more for the sound, which comes later than the pictures.
const FRAGMENT: u64 = VIDEO_RATE as u64 / 2;

pub struct Tape<D: Disk> {
    w: Writer<D>,
    spans: Vec<Span>,
    /// It waits for a key from this time on.
    waits: Option<i64>,
    /// The newest picture and its time in the file. How long it is seen is known when the next one comes.
    held: Option<(i64, Arc<Packet>)>,
    parts: Vec<Part>,
    /// Sound that came before the key it belongs to.
    early: VecDeque<Sound>,
    /// How long it recorded in spans that have ended, in packets. Each span is rounded so that all of them together come close to it.
    spoken: f64,
    /// How many packets of each track are in the file.
    count: Vec<i64>,
}

pub fn silence() -> &'static [u8] {
    static ONE: OnceLock<Vec<u8>> = OnceLock::new();
    ONE.get_or_init(|| Aac::new().and_then(|mut a| a.put(&[0.0; PACKET as usize * 2 * 6])).ok().and_then(|p| p.into_iter().last()).map(|p| p.1).unwrap_or_default())
}

impl<D: Disk> Tape<D> {
    pub fn new(disk: D, tracks: Vec<Track>, from: i64) -> io::Result<Tape<D>> {
        let n = tracks.len();
        Ok(Tape { w: Writer::new(disk, tracks)?, spans: vec![], waits: Some(from), held: None, parts: (0..n).map(Part::new).collect(), early: VecDeque::new(), spoken: 0.0, count: vec![0; n - 1] })
    }
    fn end(&self) -> i64 {
        self.spans.last().map_or(0, |s| s.at + s.to - s.from)
    }
    pub fn video(&mut self, p: &Arc<Packet>) -> io::Result<()> {
        let now = |s: &Span| s.at * PER + (p.time - time(s.from * PACKET as i64)) * 9 / 1000;
        match self.spans.last() {
            Some(s) if p.time < time(s.to.saturating_mul(PACKET as i64)) => {
                let at = now(s);
                self.hold(at, p);
            }
            _ if self.waits.is_some_and(|w| p.key && p.time >= w) => {
                self.waits = None;
                let at = self.end();
                let from = (place(p.time) as i64 / PACKET as i64).max(self.spans.last().map_or(0, |s| s.to));
                self.spans.push(Span { from, to: i64::MAX / 4096, at, key: p.time });
                let at = now(&self.spans[self.spans.len() - 1]);
                // What is seen first is seen from the start on, although its sound begins up to a packet earlier.
                self.hold(if self.held.is_none() { 0 } else { at }, p);
                for s in std::mem::take(&mut self.early) {
                    self.sound(&s);
                }
            }
            _ => {}
        }
        if self.parts[0].len() >= FRAGMENT {
            self.write()?;
        }
        Ok(())
    }
    fn hold(&mut self, at: i64, p: &Arc<Packet>) {
        let mut at = at;
        if let Some((from, old)) = self.held.take() {
            at = at.max(from + 1);
            self.parts[0].add(&old.data, (at - from) as u32, old.key);
        }
        self.held = Some((at, p.clone()));
    }
    pub fn sound(&mut self, s: &Sound) {
        let (track, i, data) = s;
        let Some(span) = self.spans.iter().rev().find(|s| s.from <= *i) else {
            return self.keep(s);
        };
        if *i >= span.to {
            return self.keep(s);
        }
        let at = span.at + i - span.from;
        // Something was left out. Everything behind it still has to be at its place.
        while self.count[*track] < at {
            self.count[*track] += 1;
            self.parts[track + 1].add(silence(), PACKET, true);
        }
        if self.count[*track] == at {
            self.count[*track] += 1;
            self.parts[track + 1].add(data, PACKET, true);
        }
    }
    fn keep(&mut self, s: &Sound) {
        self.early.push_back(s.clone());
        // Two seconds. No encoder takes that long for a picture.
        if self.early.len() > 94 * self.count.len() {
            self.early.pop_front();
        }
    }
    pub fn pause(&mut self, at: i64) {
        self.waits = None;
        if let Some(s) = self.spans.last_mut().filter(|s| s.to > i64::MAX / 8192) {
            self.spoken += (place(at) - place(s.key)).max(0.0) / PACKET as f64;
            s.to = s.from + ((self.spoken - s.at as f64).round() as i64).max(1);
        }
    }
    pub fn resume(&mut self, at: i64) {
        self.waits = Some(at);
    }
    fn write(&mut self) -> io::Result<()> {
        self.w.add(&self.parts)?;
        for (i, p) in self.parts.iter_mut().enumerate() {
            *p = Part::new(i);
        }
        Ok(())
    }
    pub fn bytes(&self) -> u64 {
        self.w.bytes()
    }
    pub fn settle(&mut self) -> io::Result<()> {
        self.w.settle()
    }
    /// Ends it at this moment, or where it was paused, which has to be said at once if sound is still to come. None if there is nothing in it.
    pub fn finish(mut self, at: i64) -> io::Result<Option<D>> {
        self.pause(at);
        let Some((from, last)) = self.held.take() else { return Ok(None) };
        let len = (self.end() * PER - from).max(1);
        self.parts[0].add(&last.data, len as u32, last.key);
        // If this does not fit any more, the rest is still good.
        let _ = self.write();
        self.w.finish().map(Some)
    }
    /// After an error: keeps what is written.
    pub fn save(self) -> io::Result<D> {
        self.w.finish()
    }
}

/// What a recording is called while it is not finished.
pub const PART: &str = "part";

#[derive(Debug)]
pub enum To {
    /// What decoders have to know. It comes first, and again when the graphics device was made anew.
    Config(Vec<u8>),
    Video(Arc<Packet>),
    Sound(Sound),
    Pause(i64),
    Resume(i64),
    Finish(i64),
}
/// Why a file ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Asked,
    /// The disk is full, or nearly.
    Full,
    /// The disk refused it or is gone.
    Disk,
    /// The pictures go on in another file, because the graphics device now encodes them differently.
    Changed,
}
#[derive(Debug)]
pub struct Made {
    /// None if nothing was recorded.
    pub path: Option<PathBuf>,
    pub why: Why,
    pub last: bool,
}

/// Writes on a thread of its own, so that a slow disk holds nothing up.
pub struct Keeper {
    to: Sender<To>,
    thread: Option<JoinHandle<()>>,
}
pub struct Job {
    /// Gives a free place for the next file.
    pub name: Box<dyn FnMut() -> PathBuf + Send>,
    pub size: (u32, u32),
    pub hear: Hear,
    pub from: i64,
    pub made: Box<dyn Fn(Made) + Send>,
    /// A clip has its place on the disk only when it is whole, and need not outlive a crash.
    pub clip: bool,
    /// It ends when the disk has less than this left. Usually [`LEAST`].
    pub least: u64,
}
/// With less than this left Windows itself gets into trouble.
pub const LEAST: u64 = 300 << 20;

impl Keeper {
    pub fn new(job: Job) -> Keeper {
        let (to, rx) = channel();
        let thread = std::thread::Builder::new().name("disk".into()).spawn(move || keep(job, rx)).ok();
        Keeper { to, thread }
    }
    /// Ends the file at this moment. Whoever ends the program has to wait for the thread first, or the file is cut off.
    pub fn finish(self, at: i64) -> Option<JoinHandle<()>> {
        self.put(To::Finish(at));
        self.thread
    }
    /// False if it has already ended.
    pub fn put(&self, m: To) -> bool {
        self.to.send(m).is_ok()
    }
}

/// Nobody else may write to it or take it away, and a second Mantel can see that it is still being written.
pub fn create(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    File::options().read(true).write(true).create_new(true).share_mode(1).open(path)
}
fn full(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded | io::ErrorKind::FileTooLarge)
}
/// How much room there is where this file is. Windows wants to be asked about the folder, and refuses a file.
pub fn free(file: &Path) -> u64 {
    let folder = file.parent().unwrap_or(file);
    let mut n = 0;
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&windows::core::HSTRING::from(folder), Some(&mut n), None, None) }.map_or(u64::MAX, |_| n)
}

fn keep(mut job: Job, rx: Receiver<To>) {
    let mut config: Vec<u8> = vec![];
    let mut now: Option<(Tape<File>, PathBuf)> = None;
    let mut settled = 0;
    let mut from = job.from;
    // What it is called at the end, or None if there was nothing.
    let done = |file: io::Result<Option<File>>, part: &Path| -> Option<PathBuf> {
        let good = matches!(file, Ok(Some(_)));
        // Without its table it can still be repaired at the next start, so it stays.
        let empty = matches!(file, Ok(None));
        drop(file);
        if empty {
            let _ = std::fs::remove_file(part);
        }
        let to = part.with_extension("");
        (good && std::fs::rename(part, &to).is_ok()).then_some(to)
    };
    while let Ok(m) = rx.recv() {
        let mut at = None;
        let went = (|| -> io::Result<()> {
            match m {
                To::Config(c) if c != config => {
                    config = c;
                    if let Some((tape, part)) = now.take() {
                        let made = done(tape.finish(from + SECOND / 60), &part);
                        (job.made)(Made { path: made, why: Why::Changed, last: false });
                    }
                    let mut part = (job.name)().into_os_string();
                    part.push(".");
                    part.push(PART);
                    let part = PathBuf::from(part);
                    if let Some(p) = part.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    now = Some((Tape::new(create(&part)?, tracks(job.size.0, job.size.1, &config, job.hear), from)?, part));
                }
                To::Config(_) => {}
                To::Video(p) => {
                    let Some((tape, part)) = &mut now else { return Ok(()) };
                    from = p.time;
                    tape.video(&p)?;
                    if !job.clip && p.time - settled > 2 * SECOND {
                        settled = p.time;
                        tape.settle()?;
                        if free(part) < job.least {
                            return Err(io::ErrorKind::StorageFull.into());
                        }
                    }
                }
                To::Sound(s) => {
                    if let Some((t, _)) = &mut now {
                        t.sound(&s);
                    }
                }
                To::Pause(t) => {
                    if let Some((tape, _)) = &mut now {
                        tape.pause(t);
                    }
                }
                To::Resume(t) => {
                    from = t;
                    if let Some((tape, _)) = &mut now {
                        tape.resume(t);
                    }
                }
                To::Finish(t) => at = Some(t),
            }
            Ok(())
        })();
        if let Some(t) = at {
            let path = now.take().and_then(|(tape, part)| done(tape.finish(t), &part));
            return (job.made)(Made { path, why: Why::Asked, last: true });
        }
        if let Err(e) = went {
            let path = now.take().and_then(|(tape, part)| done(tape.save().map(Some), &part));
            return (job.made)(Made { path, why: if full(&e) { Why::Full } else { Why::Disk }, last: true });
        }
    }
    // Whoever recorded is gone without a word.
    if let Some((tape, part)) = now {
        done(tape.save().map(Some), &part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::tests::Small;
    use crate::read::tests::Folder;
    use std::io::Cursor;

    fn picture(t: i64, key: bool) -> Arc<Packet> {
        Arc::new(Packet { data: vec![(t / 10_000) as u8; 200], time: t, key })
    }
    /// 60 pictures in a second and the sound that belongs to it, which comes a quarter of a second later.
    fn feed(t: &mut Tape<Small>, from: i64, to: i64, key: bool) {
        if key {
            t.video(&picture(from, true)).unwrap();
        }
        for i in from * 60 / SECOND + key as i64..to * 60 / SECOND {
            t.video(&picture(i * SECOND / 60, i % 120 == 0)).unwrap();
        }
    }
    fn hear(t: &mut Tape<Small>, from: i64, to: i64) {
        for i in (place(from) as i64 + 1023) / 1024..(place(to) as i64 + 1023) / 1024 {
            t.sound(&(0, i, Arc::from(i.to_be_bytes().as_slice())));
        }
    }
    fn tape() -> Tape<Small> {
        Tape::new(Small::new(u64::MAX), tracks(64, 64, &[1, 2, 3], Hear { system: true, microphone: false }), 0).unwrap()
    }
    fn read(t: Tape<Small>, at: i64) -> (Movie, Vec<u8>) {
        let d = t.finish(at).unwrap().unwrap().data.into_inner();
        (Movie::read(&mut Cursor::new(&d)).unwrap(), d)
    }

    #[test]
    fn pauses_are_not_in_the_file_and_sound_stays_with_its_pictures() {
        let mut t = tape();
        // Every pause ends and begins at an awkward moment.
        let mut spoken = 0;
        let mut now = 0;
        for i in 0..40 {
            let (on, off) = (now + SECOND + i * 123_457, SECOND / 3 + i * 77_777);
            feed(&mut t, now, on, true);
            t.pause(on);
            hear(&mut t, now, on + SECOND / 4);
            spoken += on - now;
            now = on + off;
            t.resume(now);
        }
        feed(&mut t, now, now + SECOND, true);
        t.pause(now + SECOND);
        hear(&mut t, now, now + SECOND + SECOND / 4);
        let (m, d) = read(t, now + SECOND);
        spoken += SECOND;
        assert!((m.seconds() - spoken as f64 / SECOND as f64).abs() < 0.022, "a packet at most, no matter how many pauses");
        assert_eq!(m.len(0) * SOUND_RATE as u64 / VIDEO_RATE as u64, m.len(1), "both are equally long");
        // Each packet knows when it was heard, and each picture when it was seen.
        let (mut worst, mut seams) = (0.0f64, 0);
        let mut next = 0;
        for p in &m.samples[0] {
            let (seen, shown) = (d[p.at as usize], p.time as f64 / 90_000.0);
            while next + 1 < m.samples[1].len() && (m.samples[1][next + 1].time as f64) / 48_000.0 <= shown {
                next += 1;
            }
            let s = m.samples[1][next];
            let index = |i: usize| m.samples[1].get(i).map(|s| i64::from_be_bytes(d[s.at as usize..][..8].try_into().unwrap()));
            // Right where a pause was, a picture may still be seen for part of a packet.
            if next > 0 && index(next - 1) != Some(index(next).unwrap() - 1) || index(next + 1).is_some_and(|i| i != index(next).unwrap() + 1) {
                seams += 1;
                continue;
            }
            let heard = index(next).unwrap() as f64 * 1024.0 / 48_000.0 + (shown - s.time as f64 / 48_000.0);
            // Only the last bits of the time are in the picture: a quarter of a second in milliseconds.
            let off = (heard * 1000.0 - seen as f64 + 128.0).rem_euclid(256.0) - 128.0;
            worst = worst.max(off.abs());
        }
        assert!(worst < 1.5, "{worst} ms");
        assert!(seams <= 4 * 40, "{seams}");
    }
    #[test]
    fn sound_that_comes_before_its_picture_is_kept_and_holes_are_filled() {
        let mut t = tape();
        // The encoder takes its time: a second of sound is here already.
        hear(&mut t, 0, SECOND);
        feed(&mut t, 0, 2 * SECOND, true);
        // Half a second is missing.
        hear(&mut t, SECOND + SECOND / 2, 2 * SECOND);
        let (m, d) = read(t, 2 * SECOND);
        assert_eq!(m.samples[1].len(), 94);
        let which: Vec<i64> = m.samples[1].iter().map(|s| if s.size == 8 { i64::from_be_bytes(d[s.at as usize..][..8].try_into().unwrap()) } else { -1 }).collect();
        assert!(which.iter().enumerate().all(|(i, n)| *n == i as i64 || (*n == -1 && (47..71).contains(&i))), "{which:?}");
    }
    #[test]
    fn a_still_picture_lasts_until_the_next_one_or_the_end() {
        let mut t = tape();
        for s in [0, 1, 5] {
            t.video(&picture(s * SECOND, true)).unwrap();
        }
        let (m, _) = read(t, 8 * SECOND);
        assert_eq!(m.samples[0].iter().map(|s| (s.time as f64 / 90_000.0).round() as i64).collect::<Vec<_>>(), [0, 1, 5]);
        assert!((m.seconds() - 8.0).abs() < 0.022);
    }
    #[test]
    fn a_disk_that_is_nearly_full_ends_the_recording_with_a_whole_file() {
        let dir = Folder::new("nearly-full");
        let path = dir.0.join("a.mp4");
        let (say, hear) = channel();
        let name = path.clone();
        // No disk has this much room.
        let job = Job { name: Box::new(move || name.clone()), size: (64, 64), hear: Hear::default(), from: 0, made: Box::new(move |m| drop(say.send(m))), clip: false, least: u64::MAX };
        let k = Keeper::new(job);
        k.put(To::Config(vec![1, 2, 3]));
        for i in 0..5 {
            k.put(To::Video(picture(i * SECOND, true)));
        }
        let m = hear.recv_timeout(std::time::Duration::from_secs(10)).expect("it goes on without room");
        assert_eq!((m.why, m.last, m.path.as_deref()), (Why::Full, true, Some(path.as_path())));
        assert!(Movie::read(&mut File::open(&path).unwrap()).unwrap().whole);
        // The file itself is asked for here too, not only its folder.
        assert!(free(&path) < u64::MAX);
    }
    #[test]
    fn nothing_is_left_of_a_recording_without_pictures() {
        let mut t = tape();
        hear(&mut t, 0, SECOND);
        assert!(t.finish(SECOND).unwrap().is_none());
    }
}
