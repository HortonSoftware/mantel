//! Icons and thumbnails, away from the drawing thread.
//!
//! Windows makes them with code of others: icon handlers, thumbnail handlers and codecs run inside of whoever asks. They can hang or crash,
//! and a thread that hangs cannot be ended, so all of it happens in a [`helper`] process: this program once more, with a word. It is ended
//! when something in it takes too long, and started again. That also keeps what those handlers load and leak out of the window.
//!
//! One thread here decides what is asked next. It and the helper go when nothing was wanted for a while.
pub mod helper;
mod shell;

use crate::lock;
use crate::seen::{Pictures, Pixels, Told, Want};
use helper::{Answer, Ask, What};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What is asked at the same time, and the threads of the helper.
pub(crate) const AT_ONCE: usize = 4;
/// The longest side anybody gets.
pub(crate) const LARGEST: u32 = 1024;
/// So many files of an ending may bring the helper down before no other one of them is tried.
const BAD: u32 = 3;
/// So often in a row it may be lost, without an answer in between, before it is left alone for a while.
const STRIKES: u32 = 6;
/// More than what is kept of a picture besides its pixels.
const AROUND: usize = 1024;
/// Files whose icon is in themselves.
const OWN: [&str; 7] = ["exe", "lnk", "ico", "url", "scr", "cur", "ani"];

/// How long things may take, and how much there may be.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// All pixels together.
    pub bytes: usize,
    /// One picture. A disk that has to start turning first is within it.
    pub answer: Duration,
    /// The first one of a new helper, which has everything still to load.
    pub first: Duration,
    /// Without a wish, until everything ends.
    pub idle: Duration,
    /// After too many losses.
    pub rest: Duration,
    /// Until something that was busy is tried again, if it is wanted then.
    pub again: Duration,
}
impl Default for Limits {
    fn default() -> Limits {
        let s = Duration::from_secs;
        Limits { bytes: 64 << 20, answer: s(8), first: s(20), idle: s(30), rest: s(60), again: s(10) }
    }
}

/// Hears the answers of one helper, by their number. `None` at its end.
pub(crate) type Hear = Box<dyn Fn(Option<(u32, Answer)>) + Send + Sync>;
pub(crate) trait Kid: Send {
    fn ask(&mut self, id: u32, ask: &Ask);
    /// At once, whatever it is at. One that is only dropped may finish that first.
    fn kill(&mut self);
}
type Start = dyn Fn(Hear) -> std::io::Result<Box<dyn Kid>> + Send + Sync;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Job {
    /// An icon that many files share. Folders have no ending.
    Kind { ending: String, folder: bool, size: u32 },
    /// What only this one has.
    File(Want),
}
impl Job {
    fn kind(w: &Want) -> Job {
        Job::Kind { ending: if w.folder { String::new() } else { ending(&w.path) }, folder: w.folder, size: w.size }
    }
    fn size(&self) -> u32 {
        let (Job::Kind { size, .. } | Job::File(Want { size, .. })) = self;
        (*size).clamp(1, LARGEST)
    }
    /// The most it can take.
    fn room(&self) -> usize {
        (self.size() as usize).pow(2) * 4 + AROUND
    }
    fn ask(&self) -> Ask {
        let what = match self {
            Job::Kind { ending, folder, .. } => What::Kind { ending: ending.clone(), folder: *folder },
            Job::File(w) if w.folder || has_own(&ending(&w.path)) => What::Own(w.path.clone()),
            Job::File(w) => What::Thumb(w.path.clone()),
        };
        Ask { what, size: self.size() }
    }
    /// Of a file that is no folder.
    fn ending(&self) -> Option<String> {
        match self {
            Job::File(w) if !w.folder => Some(ending(&w.path)),
            _ => None,
        }
    }
}
/// In small letters. What no program would register counts as none, so a folder full of odd names asks once, too.
fn ending(path: &Path) -> String {
    let e = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if e.len() > 32 || e.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return String::new();
    }
    e.to_lowercase()
}
fn has_own(ending: &str) -> bool {
    OWN.contains(&ending)
}

struct Kept {
    /// `None`: there is none, and the icon of its kind is right.
    pixels: Option<Arc<Pixels>>,
    /// When it may be tried again.
    again: Option<Instant>,
    /// The last wish it was in, or during which it was shown, and its place in that. The least used goes first.
    turn: u64,
    rank: usize,
    cost: usize,
}
struct Sent {
    id: u32,
    job: Job,
    since: Instant,
    /// The last wish it was in.
    turn: u64,
    rank: usize,
}
#[derive(Default)]
struct Desk {
    /// The next one is the last.
    todo: Vec<(Job, usize)>,
    /// The oldest first.
    sent: Vec<Sent>,
    kept: HashMap<Job, Kept>,
    bytes: usize,
    /// What of that is in the latest wish.
    near: usize,
    turn: u64,
    /// Endings nothing is asked for: without a thumbnail handler, or with one that is broken.
    without: HashSet<String>,
    bad: HashMap<String, u32>,
    /// They were with a helper when it crashed. Each is tried once more, alone.
    suspects: HashSet<Job>,
    /// What helpers said, by the number of the helper.
    heard: Vec<(u64, Option<(u32, Answer)>)>,
    /// There is a thread at it.
    running: bool,
    over: bool,
}
impl Desk {
    /// What is to be asked for this very file, if anything.
    fn own(&self, w: &Want) -> Option<Job> {
        if w.away {
            return None;
        }
        let e = ending(&w.path);
        (w.folder || (!self.without.contains(&e) && (w.thumb || has_own(&e)))).then(|| Job::File(w.clone()))
    }
    fn want(&mut self, all: &[Want], now: Instant) {
        self.turn += 1;
        self.near = 0;
        self.todo.clear();
        // Kinds first: they are few, and stand in for everything else.
        let jobs: Vec<Job> = all.iter().map(Job::kind).chain(all.iter().filter_map(|w| self.own(w))).collect();
        let mut seen = HashSet::new();
        for (rank, job) in jobs.into_iter().enumerate() {
            if !seen.insert(job.clone()) {
                continue;
            }
            if let Some(s) = self.sent.iter_mut().find(|s| s.job == job) {
                (s.turn, s.rank) = (self.turn, rank);
                continue;
            }
            if let Some(k) = self.kept.get_mut(&job) {
                (k.turn, k.rank) = (self.turn, rank);
                if k.again.is_none_or(|a| a > now) {
                    self.near += k.cost;
                    continue;
                }
            }
            self.todo.push((job, rank));
        }
        self.todo.reverse();
    }
    fn get(&mut self, w: &Want) -> Option<Arc<Pixels>> {
        let turn = self.turn;
        [self.own(w), Some(Job::kind(w))].into_iter().flatten().find_map(|j| {
            let k = self.kept.get_mut(&j)?;
            if k.turn != turn {
                (k.turn, k.rank) = (turn, usize::MAX);
            }
            k.pixels.clone()
        })
    }
    fn keep(&mut self, s: Sent, pixels: Option<Pixels>, again: Option<Instant>, limit: usize) {
        let name = if let Job::File(w) = &s.job { w.path.as_os_str().len() } else { 0 };
        let cost = size_of::<Job>() + size_of::<Kept>() + name + pixels.as_ref().map_or(0, |p| p.bytes.len());
        if s.turn == self.turn {
            self.near += cost;
        }
        self.bytes += cost;
        if let Some(old) = self.kept.insert(s.job, Kept { pixels: pixels.map(Arc::new), again, turn: s.turn, rank: s.rank, cost }) {
            self.bytes -= old.cost;
        }
        self.trim(limit);
    }
    fn trim(&mut self, limit: usize) {
        if self.bytes <= limit {
            return;
        }
        let mut all: Vec<_> = self.kept.iter().map(|(j, k)| (k.turn, std::cmp::Reverse(k.rank), j.clone())).collect();
        all.sort_unstable_by_key(|(t, r, _)| (*t, *r));
        for (turn, _, job) in all {
            // A little more than needed, so that this is not done for every single one. But nothing that is wanted now goes for that.
            if self.bytes <= limit / 8 * 7 || (turn == self.turn && self.bytes <= limit) {
                break;
            }
            self.bytes -= self.kept.remove(&job).map_or(0, |k| k.cost);
        }
    }
    /// The next one to ask, if it is its time.
    fn next(&mut self, ready: bool, limit: usize) -> Option<(Job, usize)> {
        let most = if ready { AT_ONCE } else { 1 };
        if self.sent.len() >= most || self.sent.iter().any(|s| self.suspects.contains(&s.job)) {
            return None;
        }
        // Its handler may have shown itself as missing or broken since.
        while self.todo.last()?.0.ending().is_some_and(|e| self.without.contains(&e)) {
            self.todo.pop();
        }
        let (job, _) = self.todo.last()?;
        if self.suspects.contains(job) && !self.sent.is_empty() {
            return None;
        }
        // More than there is room for would only push out what is more important. It waits for another wish.
        if self.near + job.room() + self.sent.iter().map(|s| s.job.room()).sum::<usize>() > limit {
            self.todo.clear();
            return None;
        }
        self.todo.pop()
    }
    /// True if there is something new to see.
    fn answered(&mut self, id: u32, answer: Answer, now: Instant, limits: &Limits) -> bool {
        let Some(i) = self.sent.iter().position(|s| s.id == id) else { return false };
        let s = self.sent.remove(i);
        self.suspects.remove(&s.job);
        let again = Some(now + limits.again);
        match answer {
            Answer::Got(mut p) => {
                p.thumb = matches!(s.job.ask().what, What::Thumb(_));
                self.keep(s, Some(p), None, limits.bytes);
                return true;
            }
            // Everything has an icon, so that is only for now.
            Answer::Nothing if matches!(s.job, Job::Kind { .. }) => self.keep(s, None, again, limits.bytes),
            Answer::Nothing => self.keep(s, None, None, limits.bytes),
            Answer::Later => self.keep(s, None, again, limits.bytes),
            Answer::Never => self.without.extend(s.job.ending()),
        }
        false
    }
    /// The helper is gone: by itself, or because what was asked until then took too long.
    fn lost(&mut self, hung: Option<Instant>, limits: &Limits) {
        // A disk that was asleep holds up all of them, and that says nothing about their kind. So only one counts.
        let mut blamed = false;
        let mut back = vec![];
        for s in std::mem::take(&mut self.sent) {
            let suspect = self.suspects.remove(&s.job);
            if hung.map_or(suspect, |until| s.since <= until) {
                if let Some(e) = s.job.ending().filter(|_| !std::mem::replace(&mut blamed, true)) {
                    let n = self.bad.entry(e.clone()).or_default();
                    *n += 1;
                    if *n >= BAD {
                        self.without.insert(e);
                    }
                }
                self.keep(s, None, None, limits.bytes);
                continue;
            }
            if hung.is_none() {
                self.suspects.insert(s.job.clone());
            }
            if s.turn == self.turn {
                back.push((s.job, s.rank));
            }
        }
        self.todo.extend(back.into_iter().rev());
    }
}

struct Shared {
    desk: Mutex<Desk>,
    more: Condvar,
    start: Box<Start>,
    told: Told,
    limits: Limits,
}

/// The icons and thumbnails of Windows.
pub struct Real(Arc<Shared>);
impl Real {
    pub fn new(told: Told) -> Real {
        // Without a path there is no helper, and so no picture.
        Real::with(std::env::current_exe().unwrap_or_default(), vec![], Limits::default(), told)
    }
    /// With another program as the helper, and what it finds in its environment.
    pub fn with(program: PathBuf, env: Vec<(String, String)>, limits: Limits, told: Told) -> Real {
        Real::made(Box::new(move |hear| helper::start(&program, &env, hear)), limits, told)
    }
    fn made(start: Box<Start>, limits: Limits, told: Told) -> Real {
        Real(Arc::new(Shared { desk: Default::default(), more: Condvar::new(), start, told, limits }))
    }
    /// All that is kept, in bytes.
    pub fn bytes(&self) -> usize {
        lock(&self.0.desk).bytes
    }
    /// Nothing is asked or waits for that.
    pub fn quiet(&self) -> bool {
        let d = lock(&self.0.desk);
        d.todo.is_empty() && d.sent.is_empty() && d.heard.is_empty()
    }
    /// Its thread is there, and with it the helper.
    pub fn running(&self) -> bool {
        lock(&self.0.desk).running
    }
}
impl Pictures for Real {
    fn want(&self, all: Vec<Want>) {
        let mut d = lock(&self.0.desk);
        d.want(&all, Instant::now());
        if d.todo.is_empty() {
            return;
        }
        if !d.running {
            let s = self.0.clone();
            d.running = std::thread::Builder::new().name("pictures".into()).spawn(move || work(&s)).is_ok();
        }
        self.0.more.notify_all();
    }
    fn get(&self, want: &Want) -> Option<Arc<Pixels>> {
        lock(&self.0.desk).get(want)
    }
}
impl Drop for Real {
    fn drop(&mut self) {
        let mut d = lock(&self.0.desk);
        d.over = true;
        d.todo.clear();
        self.0.more.notify_all();
    }
}

fn work(s: &Arc<Shared>) {
    let limits = &s.limits;
    let mut kid: Option<Box<dyn Kid>> = None;
    // Whether this one has answered. Until then it gets one question only: what all need is loaded once, instead of by all at once.
    let (mut number, mut ready) = (0, false);
    let (mut last, mut strikes) = (0u32, 0);
    let mut rest: Option<Instant> = None;
    let mut idle = Instant::now();
    let mut d = lock(&s.desk);
    loop {
        let now = Instant::now();
        let (mut new, mut lost) = (false, false);
        for (from, what) in std::mem::take(&mut d.heard) {
            match what {
                _ if from != number || kid.is_none() => {}
                Some((id, answer)) => {
                    (ready, strikes) = (true, 0);
                    new |= d.answered(id, answer, now, limits);
                }
                None => {
                    d.lost(None, limits);
                    lost = true;
                }
            }
        }
        if d.over {
            return;
        }
        let limit = if ready { limits.answer } else { limits.first };
        if let Some(oldest) = d.sent.first().map(|x| x.since).filter(|o| now >= *o + limit) {
            // Those that are nearly as old hang with it.
            d.lost(Some(oldest + Duration::from_millis(50)), limits);
            lost = true;
        }
        if lost {
            if let Some(mut k) = kid.take() {
                k.kill();
            }
            strikes += 1;
            if strikes >= STRIKES {
                (strikes, rest) = (0, Some(now + limits.rest));
            }
        }
        rest = rest.filter(|r| now < *r);
        if !d.todo.is_empty() || !d.sent.is_empty() {
            idle = now;
        } else if now >= idle + limits.idle && !new {
            // Under the same lock as the next wish, which starts another thread.
            d.running = false;
            return;
        }
        if kid.is_none() && rest.is_none() && !d.todo.is_empty() {
            drop(d);
            number += 1;
            ready = false;
            let (to, n) = (Arc::downgrade(s), number);
            let hear = move |what| {
                if let Some(s) = to.upgrade() {
                    lock(&s.desk).heard.push((n, what));
                    s.more.notify_all();
                }
            };
            kid = (s.start)(Box::new(hear)).ok();
            if kid.is_none() {
                rest = Some(Instant::now() + limits.rest);
            }
            if new {
                (s.told)();
            }
            d = lock(&s.desk);
            continue;
        }
        let mut asks = vec![];
        if kid.is_some() {
            while let Some((job, rank)) = d.next(ready, limits.bytes) {
                last = last.wrapping_add(1);
                asks.push((last, job.ask()));
                let turn = d.turn;
                d.sent.push(Sent { id: last, job, since: now, turn, rank });
            }
        }
        if new || !asks.is_empty() {
            drop(d);
            for (id, a) in &asks {
                if let Some(k) = &mut kid {
                    k.ask(*id, a);
                }
            }
            if new {
                (s.told)();
            }
            d = lock(&s.desk);
            continue;
        }
        let limit = if ready { limits.answer } else { limits.first };
        // The oldest one, or the end of a rest, or the time to go.
        let until = match (d.sent.first(), rest) {
            (Some(x), _) => x.since + limit,
            (None, Some(r)) if !d.todo.is_empty() => r,
            _ => idle + limits.idle,
        };
        d = s.more.wait_timeout(d, until.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn soon() -> Limits {
        let ms = Duration::from_millis;
        Limits { bytes: 1 << 20, answer: ms(300), first: ms(300), idle: ms(100), rest: ms(300), again: ms(50) }
    }
    fn file(name: &str) -> Want {
        Want { path: format!(r"C:\a\{name}").into(), folder: false, away: false, changed: 1, size: 32, thumb: true }
    }
    fn picture(size: u32, v: u8) -> Pixels {
        Pixels { width: size, height: size, bytes: vec![v; (size * size * 4) as usize], thumb: false }
    }
    fn is(p: Option<Arc<Pixels>>) -> Option<u8> {
        p.map(|p| p.bytes[0])
    }
    /// What was asked, over all helpers. Icons of a kind are 1 and the rest is 2.
    #[derive(Default)]
    struct Log {
        asked: Mutex<Vec<String>>,
        starts: AtomicUsize,
        alive: AtomicUsize,
        held: Mutex<Vec<(Arc<Hear>, u32, u32)>>,
    }
    impl Log {
        fn asked(&self) -> Vec<String> {
            lock(&self.asked).clone()
        }
        fn times(&self, name: &str) -> usize {
            lock(&self.asked).iter().filter(|n| *n == name).count()
        }
        fn starts(&self) -> usize {
            self.starts.load(Ordering::SeqCst)
        }
        /// Answers what is held back.
        fn release(&self) {
            let all = std::mem::take(&mut *lock(&self.held));
            all.into_iter().for_each(|(h, id, size)| h(Some((id, Answer::Got(picture(size, 2))))));
        }
    }
    struct Fake {
        log: Arc<Log>,
        hear: Arc<Hear>,
        dead: bool,
    }
    impl Kid for Fake {
        fn ask(&mut self, id: u32, ask: &Ask) {
            let (name, value) = match &ask.what {
                What::Kind { ending, folder } => (format!("kind {}", if *folder { "/" } else { ending }), 1),
                What::Own(p) | What::Thumb(p) => (p.file_name().unwrap().to_string_lossy().into_owned(), 2),
            };
            lock(&self.log.asked).push(name.clone());
            let say = |a| (self.hear)(Some((id, a)));
            match ending(Path::new(&name)).as_str() {
                _ if self.dead => {}
                "crash" => {
                    self.dead = true;
                    (self.hear)(None);
                }
                "hang" => {}
                "held" => lock(&self.log.held).push((self.hear.clone(), id, ask.size)),
                "txt" => say(Answer::Never),
                "busy" => say(Answer::Later),
                _ => say(Answer::Got(picture(ask.size, value))),
            }
        }
        fn kill(&mut self) {
            self.dead = true;
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            self.log.alive.fetch_sub(1, Ordering::SeqCst);
        }
    }
    fn fake(limits: Limits) -> (Real, Arc<Log>) {
        let log = Arc::new(Log::default());
        let l = log.clone();
        let start = move |hear: Hear| -> std::io::Result<Box<dyn Kid>> {
            l.starts.fetch_add(1, Ordering::SeqCst);
            l.alive.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Fake { log: l.clone(), hear: Arc::new(hear), dead: false }))
        };
        (Real::made(Box::new(start), limits, Arc::new(|| {})), log)
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn ten_thousand_files_of_a_kind_ask_once() {
        let (r, log) = fake(soon());
        let all: Vec<_> = (0..10_000).map(|i| file(&format!("{i}.{}", if i % 2 == 0 { "txt" } else { "TXT" }))).collect();
        r.want(all.clone());
        until("quiet", || r.quiet());
        assert_eq!(log.times("kind txt"), 1);
        assert!(log.asked().len() <= 1 + AT_ONCE, "the first one says that such files have no thumbnails: {:?}", log.asked());
        assert!(all.iter().all(|w| is(r.get(w)) == Some(1)));
    }
    #[test]
    fn a_thumbnail_is_its_icon_until_it_is_there() {
        let (r, log) = fake(Limits { answer: Duration::from_secs(9), ..soon() });
        let w = file("a.held");
        assert_eq!(r.get(&w), None);
        r.want(vec![w.clone()]);
        until("asked", || log.asked().len() == 2);
        assert_eq!(is(r.get(&w)), Some(1));
        until("there", || {
            log.release();
            is(r.get(&w)) == Some(2)
        });
        // Changed since: that is another picture.
        assert_eq!(is(r.get(&Want { changed: 2, ..w })), Some(1));
    }
    #[test]
    fn what_scrolled_away_is_not_begun_and_the_first_comes_first() {
        let (r, log) = fake(Limits { answer: Duration::from_secs(9), ..soon() });
        let some = |r: std::ops::Range<u32>| r.map(|i| file(&format!("{i}.held"))).collect::<Vec<_>>();
        r.want(some(0..100));
        until("the first ones", || lock(&log.held).len() == AT_ONCE);
        r.want(some(500..503));
        log.release();
        until("the next ones", || lock(&log.held).len() == 3);
        log.release();
        until("quiet", || r.quiet());
        assert_eq!(log.asked(), ["kind held", "0.held", "1.held", "2.held", "3.held", "500.held", "501.held", "502.held"]);
    }
    #[test]
    fn away_files_only_get_the_icon_of_their_kind() {
        let (r, log) = fake(soon());
        let all = ["a.jpg", "b.exe", "c"].map(|n| Want { away: true, folder: n == "c", ..file(n) });
        r.want(all.to_vec());
        until("quiet", || r.quiet());
        assert_eq!(log.asked(), ["kind jpg", "kind exe", "kind /"]);
        assert!(all.iter().all(|w| is(r.get(w)) == Some(1)));
        // Without thumbnails, programs and folders still have icons of their own.
        r.want(["a.jpg", "b.exe", "c"].map(|n| Want { thumb: false, folder: n == "c", ..file(n) }).to_vec());
        until("quiet", || r.quiet());
        assert_eq!(log.asked()[3..], ["b.exe", "c"]);
    }
    #[test]
    fn one_that_hangs_is_given_up_and_the_rest_goes_on() {
        let (r, log) = fake(soon());
        let all: Vec<_> = ["a.hang", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg"].map(file).to_vec();
        r.want(all.clone());
        until("quiet", || r.quiet());
        assert_eq!(all.iter().map(|w| is(r.get(w))).collect::<Vec<_>>(), [1, 2, 2, 2, 2, 2].map(Some));
        assert_eq!(log.starts(), 1, "nothing was left to ask");
        // It is not tried again, and the next one gets a new helper.
        r.want([all.clone(), vec![file("g.jpg")]].concat());
        until("quiet", || r.quiet());
        assert_eq!((log.times("a.hang"), is(r.get(&file("g.jpg"))), log.starts()), (1, Some(2), 2));
    }
    #[test]
    fn a_crash_costs_the_one_that_did_it_and_a_bad_kind_is_left_alone() {
        let (r, log) = fake(Limits { answer: Duration::from_secs(9), first: Duration::from_secs(9), ..soon() });
        let mut all: Vec<_> = (0..40).map(|i| file(&format!("{i}.crash"))).collect();
        all.extend((0..40).map(|i| file(&format!("{i}.jpg"))));
        all.insert(1, file("held.held"));
        r.want(all.clone());
        // It was with the first one that crashed, and comes again.
        until("quiet", || {
            log.release();
            r.quiet()
        });
        assert_eq!(log.times("held.held"), 2);
        assert!(all.iter().all(|w| is(r.get(w)) == Some(if ending(&w.path) == "crash" { 1 } else { 2 })));
        assert!(log.starts() <= 1 + 2 * BAD as usize, "{}", log.starts());
    }
    #[test]
    fn pixels_stay_within_the_limit_and_what_does_not_fit_is_not_begun() {
        let one = 32 * 32 * 4 + AROUND;
        let (r, log) = fake(Limits { bytes: one * 40, ..soon() });
        for from in (0..300).step_by(10) {
            let all: Vec<_> = (from..from + 20).map(|i| file(&format!("{i}.jpg"))).collect();
            r.want(all.clone());
            until("quiet", || r.quiet());
            assert!(r.bytes() <= one * 40);
            assert!(all.iter().all(|w| is(r.get(w)) == Some(2)));
        }
        let before = log.asked().len();
        let all: Vec<_> = (1000..2000).map(|i| file(&format!("{i}.jpg"))).collect();
        for _ in 0..5 {
            r.want(all.clone());
            until("quiet", || r.quiet());
        }
        assert!(log.asked().len() - before < 60, "no going round in circles: {}", log.asked().len() - before);
        assert_eq!((is(r.get(&all[0])), is(r.get(&all[999]))), (Some(2), Some(1)));
        assert!(r.bytes() <= one * 40);
    }
    #[test]
    fn a_busy_file_is_tried_again_later() {
        let (r, log) = fake(Limits { again: Duration::from_millis(400), ..soon() });
        r.want(vec![file("a.busy")]);
        until("quiet", || r.quiet());
        r.want(vec![file("a.busy")]);
        assert!(r.quiet() && log.times("a.busy") == 1);
        std::thread::sleep(Duration::from_millis(450));
        r.want(vec![file("a.busy")]);
        until("again", || log.times("a.busy") == 2);
    }
    #[test]
    fn everything_ends_when_nothing_is_wanted_and_begins_again() {
        let (r, log) = fake(soon());
        r.want(vec![file("a.jpg")]);
        until("ended", || !r.running() && log.alive.load(Ordering::SeqCst) == 0);
        assert_eq!(is(r.get(&file("a.jpg"))), Some(2), "what there is stays");
        r.want(vec![file("b.jpg")]);
        until("again", || is(r.get(&file("b.jpg"))) == Some(2));
        r.want(vec![file("c.hang")]);
        until("asked", || log.times("c.hang") == 1);
        let start = Instant::now();
        drop(r);
        assert!(start.elapsed() < Duration::from_millis(100));
        until("ended", || log.alive.load(Ordering::SeqCst) == 0);
    }
    #[test]
    fn without_any_helper_it_says_nothing_and_does_not_try_all_the_time() {
        let n = Arc::new(AtomicUsize::new(0));
        let m = n.clone();
        let start = move |_: Hear| -> std::io::Result<Box<dyn Kid>> {
            m.fetch_add(1, Ordering::SeqCst);
            Err(std::io::ErrorKind::NotFound.into())
        };
        let r = Real::made(Box::new(start), Limits { rest: Duration::from_secs(9), ..soon() }, Arc::new(|| {}));
        for _ in 0..20 {
            r.want(vec![file("a.jpg")]);
            assert_eq!(r.get(&file("a.jpg")), None);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn endings_are_those_a_program_could_have_registered() {
        for (name, want) in [("a.JPG", "jpg"), ("a.tar.gz", "gz"), ("a", ""), ("1. my notes", ""), (".x", "")] {
            assert_eq!(ending(Path::new(name)), want, "{name}");
        }
    }
}
