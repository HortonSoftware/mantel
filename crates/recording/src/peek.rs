//! Looks into the footage for the window with the timeline, on threads of its own: one large picture, and the small ones of the strip.
//! What is asked for replaces what was asked before, so nothing that nobody looks at any more holds up what comes next.
use crate::clips;
use crate::footage::{Footage, RATE};
use crate::gpu::Gpu;
use crate::live::lock;
use crate::read::{Form, From, Reader};
use crate::store::shrink_nv12;
use mantel_capture::shots::Picture;
use mantel_kit::compose::Bitmap;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

/// The graphics card for all who look at footage. It is made when somebody needs it first, and made anew if it is lost.
#[derive(Default)]
pub struct Card {
    /// None inside: there is none that could do it, or none is wanted.
    gpu: Mutex<Option<Option<Arc<OnCard>>>>,
}
pub struct OnCard(Gpu);
// SAFETY: the device is protected for use by many threads, and the rest of it is only read. Readers get no more than the manager.
unsafe impl Send for OnCard {}
unsafe impl Sync for OnCard {}
impl Card {
    /// Everything is done by the processor, for tests.
    pub fn none() -> Card {
        Card { gpu: Mutex::new(Some(None)) }
    }
    fn get(&self) -> Option<Arc<OnCard>> {
        let mut g = lock(&self.gpu);
        if g.as_ref().is_some_and(|g| g.as_ref().is_some_and(|g| g.0.lost())) {
            *g = None;
        }
        g.get_or_insert_with(|| Gpu::new(D3D_DRIVER_TYPE_HARDWARE).ok().map(|g| Arc::new(OnCard(g)))).clone()
    }
}

/// Reads a video in memory, and gives its pictures as small as they are shown.
pub struct Small {
    r: Reader,
    wide: u32,
    /// Goes after the reader.
    card: Option<Arc<OnCard>>,
}
// SAFETY: these objects of Media Foundation belong to no thread, and only one has it at a time.
unsafe impl Send for Small {}
type Held = (i64, windows::Win32::Media::MediaFoundation::IMFSample);
impl Small {
    pub fn new(card: &Card, bytes: &[u8], wide: u32) -> io::Result<Small> {
        let on = card.get().and_then(|c| Some((Reader::small(From::Bytes(bytes), &c.0, wide).ok()?, c)));
        match on {
            Some((r, c)) => Ok(Small { r, wide, card: Some(c) }),
            None => Ok(Small { r: Reader::of(From::Bytes(bytes), Form::Nv12).map_err(bad)?, wide, card: None }),
        }
    }
    pub fn seek(&mut self, time: i64) -> io::Result<()> {
        self.r.seek(time).map_err(bad)
    }
    /// The next one, which is only made a picture by [`Small::picture`], because that takes the most time.
    pub fn frame(&mut self) -> io::Result<Option<Held>> {
        self.r.sample().map_err(bad)
    }
    pub fn picture(&self, s: &Held) -> io::Result<Picture> {
        let px = self.r.pixels(&s.1).map_err(bad)?;
        let (w, h) = self.r.size();
        Ok(match self.card {
            Some(_) => Picture { w, h, bgra: px },
            None => shrink_nv12(&px, w, h, self.wide),
        })
    }
}
fn bad(e: windows::core::Error) -> io::Error {
    io::Error::other(e.message())
}
/// Places as the time in a video, and back.
pub fn time(places: u64) -> i64 {
    (places * 1000 / 9) as i64
}
pub fn places(time: i64) -> u64 {
    (time.max(0) as u64 * 9 + 500) / 1000
}

/// The part of the footage that was looked at last, still open.
struct Open {
    from: u64,
    to: u64,
    wide: u32,
    small: Small,
    /// The one that is seen now, and the one after it.
    now: Option<Held>,
    next: Option<Held>,
}
/// Finds single pictures. While it stays near the last one, it need not begin anew.
#[derive(Default)]
struct Looker {
    open: Option<Open>,
}
impl Looker {
    /// `give` gets a picture that is nearly right as soon as there is one, and then the right one, unless there is something `newer` to
    /// do by then.
    fn look(&mut self, card: &Card, f: &Footage, at: u64, wide: u32, newer: &dyn Fn() -> bool, give: &mut dyn FnMut(Picture)) -> io::Result<()> {
        if self.open.as_ref().is_none_or(|o| at < o.from || at >= o.to || o.wide != wide) {
            self.open = None;
            // A little more than is needed, for the steps that follow.
            let p = clips::piece(f, at, at + 2 * RATE)?;
            let small = Small::new(card, &p.bytes, wide)?;
            self.open = Some(Open { from: p.from.min(at), to: p.to.max(at + 1), wide, small, now: None, next: None });
        }
        let r = self.open.as_mut().map_or(Ok(()), |o| o.go(at, newer, give));
        if r.is_err() {
            self.open = None;
        }
        r
    }
}
impl Open {
    fn go(&mut self, at: u64, newer: &dyn Fn() -> bool, give: &mut dyn FnMut(Picture)) -> io::Result<()> {
        // Times are rounded on their way through the file.
        let t = time(at - self.from) + 2000;
        let on = self.now.as_ref().is_some_and(|n| n.0 <= t && t - n.0 < 5_000_000);
        if !on {
            (self.now, self.next) = (None, None);
            self.small.seek(t)?;
            self.now = self.small.frame()?;
            if self.now.is_none() {
                // The last picture can stand for long, and behind its beginning some readers find nothing.
                self.small.seek(0)?;
                self.now = self.small.frame()?;
            }
            if let Some(n) = self.now.as_ref().filter(|n| t - n.0 > 1_000_000) {
                give(self.small.picture(n)?);
            }
        }
        loop {
            if self.next.is_none() {
                self.next = self.small.frame()?;
            }
            match &self.next {
                Some(n) if n.0 <= t => self.now = self.next.take(),
                _ => break,
            }
            if newer() {
                return Ok(());
            }
        }
        let n = self.now.as_ref().ok_or(io::ErrorKind::NotFound)?;
        give(self.small.picture(n)?);
        Ok(())
    }
}

#[derive(Clone)]
struct Want {
    footage: Footage,
    at: u64,
    wide: u32,
}
#[derive(Default)]
struct Desk {
    large: Option<Want>,
    /// The next one is the last.
    film: Vec<Want>,
    /// Being read.
    busy: Option<u64>,
    got: Option<Option<Picture>>,
    small: Vec<(u64, Option<Picture>)>,
    /// Goes up when all of the footage is deleted. What was read before that is not given away.
    turn: u32,
    /// How many are being looked for.
    working: usize,
    over: bool,
}
struct Shared {
    desk: Mutex<Desk>,
    more: Condvar,
    tell: Arc<dyn Fn() + Send + Sync>,
    card: Arc<Card>,
}

struct Kept {
    /// None: it cannot be read, and is not tried again.
    picture: Option<Rc<Bitmap>>,
    turn: u64,
}
/// What all small pictures may take together, the copy on the card included.
const LIMIT: usize = 48 << 20;

pub struct Peek {
    shared: Arc<Shared>,
    /// By their place. All of them have the same height.
    film: BTreeMap<u64, Kept>,
    wide: u32,
    turn: u64,
    asked: Vec<u64>,
}
impl Peek {
    /// `tell` is called from other threads when there is something new.
    pub fn new(card: Arc<Card>, tell: Arc<dyn Fn() + Send + Sync>) -> Peek {
        let shared = Arc::new(Shared { desk: Mutex::default(), more: Condvar::new(), tell, card });
        let (a, b) = (shared.clone(), shared.clone());
        std::thread::spawn(move || large(&a));
        std::thread::spawn(move || film(&b));
        Peek { shared, film: BTreeMap::new(), wide: 0, turn: 0, asked: vec![] }
    }
    /// The large picture is to be this one now. Whatever was wanted before is not any more.
    pub fn large(&self, footage: &Footage, at: u64, wide: u32) {
        lock(&self.shared.desk).large = Some(Want { footage: footage.clone(), at, wide });
        self.shared.more.notify_all();
    }
    /// It is there. None inside: it cannot be shown.
    pub fn got(&self) -> Option<Option<Picture>> {
        lock(&self.shared.desk).got.take()
    }
    /// All small ones that are seen, the most important first, `wide` pixels each.
    pub fn film(&mut self, footage: &Footage, all: &[u64], wide: u32) {
        if self.wide != wide {
            // The old ones are shown until there are new ones.
            self.wide = wide;
            self.asked.clear();
        }
        self.turn += 1;
        for at in all {
            if let Some(k) = self.film.get_mut(at) {
                k.turn = self.turn;
            }
        }
        if self.asked == all {
            return;
        }
        self.asked = all.to_vec();
        let mut d = lock(&self.shared.desk);
        let old = |at: &u64| self.film.get(at).is_none_or(|k| k.picture.as_ref().is_some_and(|p| p.w < wide * 3 / 4));
        d.film = all.iter().rev().filter(|at| d.busy != Some(**at) && old(at)).map(|at| Want { footage: footage.clone(), at: *at, wide }).collect();
        self.shared.more.notify_all();
    }
    /// Takes in what has been read. Call it before drawing.
    pub fn fetch(&mut self) {
        let new = std::mem::take(&mut lock(&self.shared.desk).small);
        for (at, p) in new {
            self.film.insert(at, Kept { picture: p.map(|p| Bitmap::new(p.w, p.h, p.bgra)), turn: self.turn });
        }
        let cost = |k: &Kept| k.picture.as_ref().map_or(0, |b| b.bgra.len() * 2);
        let mut all: usize = self.film.values().map(cost).sum();
        while all > LIMIT {
            let Some(at) = self.film.iter().min_by_key(|(_, k)| k.turn).map(|(at, _)| *at) else { break };
            all -= self.film.remove(&at).map_or(0, |k| cost(&k));
        }
    }
    /// The one for this place, or for want of it the nearest before, but none from before `from`.
    pub fn at(&self, at: u64, from: u64) -> Option<Rc<Bitmap>> {
        self.film.range(from..=at).rev().find_map(|(_, k)| k.picture.clone())
    }
    /// All footage is deleted, and nothing of it is kept here either.
    pub fn forget(&mut self) {
        self.film.clear();
        self.asked.clear();
        let mut d = lock(&self.shared.desk);
        (d.large, d.got) = (None, None);
        d.film.clear();
        d.small.clear();
        d.turn += 1;
        self.shared.more.notify_all();
    }
    /// Nothing is being looked for.
    pub fn idle(&self) -> bool {
        let d = lock(&self.shared.desk);
        d.working == 0 && d.large.is_none() && d.film.is_empty()
    }
}
impl Drop for Peek {
    fn drop(&mut self) {
        let mut d = lock(&self.shared.desk);
        d.over = true;
        self.shared.more.notify_all();
    }
}

/// Waits for something to do. None: it is over.
fn next<T>(s: &Shared, mut take: impl FnMut(&mut Desk) -> Option<T>) -> Option<T> {
    let mut d = lock(&s.desk);
    loop {
        if d.over {
            return None;
        }
        if let Some(t) = take(&mut d) {
            d.working += 1;
            return Some(t);
        }
        d = s.more.wait(d).unwrap_or_else(|e| e.into_inner());
    }
}
fn large(s: &Shared) {
    let mut looker = Looker::default();
    let mut was = 0;
    while let Some((w, turn)) = next(s, |d| {
        // What is open is from footage that is not there any more.
        if d.turn != was {
            return Some((None, d.turn));
        }
        d.large.take().map(|w| (Some(w), d.turn))
    }) {
        if let Some(w) = w {
            let newer = || {
                let d = lock(&s.desk);
                d.over || d.large.is_some() || d.turn != turn
            };
            let give = |p: Option<Picture>| {
                let mut d = lock(&s.desk);
                if d.turn == turn {
                    d.got = Some(p);
                    drop(d);
                    (s.tell)();
                }
            };
            if looker.look(&s.card, &w.footage, w.at, w.wide, &newer, &mut |p| give(Some(p))).is_err() && !newer() {
                give(None);
            }
        } else {
            looker.open = None;
        }
        was = turn;
        lock(&s.desk).working -= 1;
    }
}
fn film(s: &Shared) {
    // SAFETY: only this thread, which is in no hurry.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    while let Some((w, turn)) = next(s, |d| {
        let w = d.film.pop()?;
        d.busy = Some(w.at);
        Some((w, d.turn))
    }) {
        let one = || -> io::Result<Picture> {
            let p = clips::piece(&w.footage, w.at, w.at + 1)?;
            let mut r = Small::new(&s.card, &p.bytes, w.wide)?;
            let f = r.frame()?.ok_or(io::ErrorKind::NotFound)?;
            r.picture(&f)
        };
        let p = one().ok();
        let mut d = lock(&s.desk);
        d.busy = None;
        d.working -= 1;
        if d.turn == turn && !d.over {
            d.small.push((w.at, p));
            drop(d);
            (s.tell)();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::footage::tests::ROOM;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Which of the made-up pictures it is, from where its bar begins.
    pub fn which(p: &Picture) -> u32 {
        let row = p.h as usize / 2 * p.w as usize;
        let x = (0..p.w as usize).find(|x| p.bgra[(row + x) * 4 + 1] > 160).unwrap();
        (x as f32 * 320.0 / p.w as f32 / 8.0).round() as u32
    }
    fn until(what: &str, mut is: impl FnMut() -> bool) {
        let t = Instant::now();
        while !is() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn steps_find_the_very_picture_and_what_is_stale_is_dropped() {
        let (f, _d) = made("peek", &[(12, 320), (3, 320)], ROOM);
        let (mut l, card, begun) = (Looker::default(), Card::none(), AtomicUsize::new(0));
        let see = |l: &mut Looker, tenth: u64| {
            let mut all = vec![];
            begun.fetch_add(1, Ordering::Relaxed);
            l.look(&card, &f, tenth * RATE / 10, 320, &|| false, &mut |p| all.push(which(&p))).unwrap();
            all
        };
        // The key of second two first, and then the right one. From there on in steps.
        assert_eq!(see(&mut l, 37), [20, 7]);
        for (at, is) in [(38, 8), (39, 9), (41, 11), (41, 11)] {
            assert_eq!(see(&mut l, at), [is], "{at}");
        }
        assert_eq!(see(&mut l, 36).last(), Some(&6), "back");
        assert_eq!(see(&mut l, 119).last(), Some(&29));
        assert_eq!(see(&mut l, f.list().sessions[1].from.div_ceil(RATE / 10) + 1).last(), Some(&1), "after a gap it begins anew");
        l.look(&card, &f, f.list().sessions[1].to - 1, 320, &|| false, &mut |p| assert!(which(&p) >= 20)).unwrap();
        assert!(l.look(&card, &f, 900 * RATE, 320, &|| false, &mut |_| {}).is_err());
        // Fast to and fro: only a few are really looked for, and the last one is right.
        let p = Peek::new(Arc::new(Card::none()), Arc::new(|| {}));
        for i in 0..300 {
            p.large(&f, (i * 7 % 110) * RATE / 10, 320);
        }
        p.large(&f, 55 * RATE / 10, 320);
        let mut seen = vec![];
        until("the last one comes", || {
            seen.extend(p.got().flatten().map(|p| which(&p)));
            p.idle() && seen.last() == Some(&25)
        });
        assert!(seen.len() < 30, "{}", seen.len());
        let mut p = p;
        p.large(&f, RATE, 320);
        p.forget();
        until("nothing is left to do", || p.idle());
        assert!(p.got().is_none(), "nothing of what was deleted comes later");
        p.large(&f, 900 * RATE, 320);
        until("it says that there is nothing", || p.got().is_some_and(|g| g.is_none()));
    }
    #[test]
    fn small_pictures_are_read_once_and_stay_within_their_limit() {
        let (f, _d) = made("film", &[(12, 320)], ROOM);
        let mut p = Peek::new(Arc::new(Card::none()), Arc::new(|| {}));
        let all: Vec<u64> = (0..6).map(|i| i * 2 * RATE).collect();
        p.film(&f, &all, 80);
        until("all are there", || {
            p.fetch();
            p.film.len() == 6
        });
        assert_eq!(p.at(4 * RATE, 0).map(|b| (b.w, b.h)), Some((80, 45)));
        assert!(p.at(5 * RATE, 0).is_some() && p.at(5 * RATE, 5 * RATE).is_none(), "another one for want of it, but not of another session");
        p.film(&f, &all, 80);
        assert!(p.idle(), "they are not read again");
        let big = |_| Kept { picture: Some(Bitmap::new(1000, 1000, vec![0; 4_000_000])), turn: 0 };
        p.film.extend((100..120).map(|i| (i, big(i))));
        p.fetch();
        let bytes: usize = p.film.values().filter_map(|k| k.picture.as_ref()).map(|b| b.bgra.len() * 2).sum();
        assert!(bytes <= LIMIT && all.iter().all(|a| p.film.contains_key(a)), "those that are seen stay");
    }
}
