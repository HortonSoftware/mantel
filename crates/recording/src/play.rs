//! Plays footage from a place on, over gaps as if they were not there. The sound says how late it is and the pictures follow it, so they
//! stay together however slow the pictures are. It plays from the moment it is made, stops at the end of what there is, and is silent at
//! once and lets go of everything when it is dropped.
use crate::aac::RATE as SOUND;
use crate::clips;
use crate::footage::{Footage, RATE};
use crate::live::lock;
use crate::peek::{places, time, Card, Small};
use mantel_capture::shots::Picture;
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Something that can be heard. It belongs to the thread that asked for it, and is silent when it is dropped.
pub trait Speaker {
    /// Takes left and right in turn, no more than it has room for. Says how many of both it took, or None if it is not there any more.
    fn put(&mut self, v: &[f32]) -> Option<usize>;
    /// How many have been heard. It begins to count with the first one.
    fn heard(&mut self) -> Option<u64>;
}
/// Finds one, if there is any.
pub type Speakers = Arc<dyn Fn() -> Option<Box<dyn Speaker>> + Send + Sync>;

/// Nobody hears it, but time goes by.
struct Mute {
    since: Option<Instant>,
    put: u64,
}
impl Mute {
    fn gone(&self) -> u64 {
        self.since.map_or(0, |s| s.elapsed().as_micros() as u64 * SOUND as u64 / 1_000_000)
    }
}
impl Speaker for Mute {
    fn put(&mut self, v: &[f32]) -> Option<usize> {
        self.since.get_or_insert_with(Instant::now);
        let n = (v.len() / 2).min((self.gone() + SOUND as u64 / 5).saturating_sub(self.put) as usize);
        self.put += n as u64;
        Some(n)
    }
    fn heard(&mut self) -> Option<u64> {
        Some(self.gone().min(self.put))
    }
}

/// One video of the footage in what is played. All times are counted in beats, which are the samples of the sound.
#[derive(Clone, Copy, Debug)]
struct Leg {
    beat: u64,
    from: u64,
    to: u64,
}
impl Leg {
    fn end(&self) -> u64 {
        self.beat + beats(self.to - self.from)
    }
}
fn beats(places: u64) -> u64 {
    places * SOUND as u64 / RATE
}
#[derive(Default)]
struct Desk {
    legs: Vec<Leg>,
    /// What has been heard, and when that was so.
    now: Option<(u64, Instant)>,
    /// Pictures and when they are due.
    pictures: VecDeque<(u64, Picture)>,
    /// The first picture is there, or none will come.
    ready: bool,
    ended: bool,
    over: bool,
}
struct Shared {
    footage: Footage,
    at: u64,
    desk: Mutex<Desk>,
    more: Condvar,
}
impl Shared {
    /// Sound and pictures take the same way, whoever comes first.
    fn leg(&self, i: usize) -> Option<Leg> {
        let mut d = lock(&self.desk);
        while d.legs.len() <= i {
            let last = d.legs.last().copied();
            let (from, to) = self.footage.next(last.map_or(self.at, |l| l.to))?;
            d.legs.push(Leg { beat: last.map_or(0, |l| l.end()), from, to });
        }
        d.legs.get(i).copied()
    }
    /// Until it is so, or it is over, or this time has gone by. False if it is over.
    fn wait(&self, at_most: Duration, mut is: impl FnMut(&Desk) -> bool) -> bool {
        let d = lock(&self.desk);
        let (d, _) = self.more.wait_timeout_while(d, at_most, |d| !d.over && !is(d)).unwrap_or_else(|e| e.into_inner());
        !d.over
    }
}
/// How far the sound is. It says so only now and then, and goes on in between.
fn beat(d: &Desk) -> u64 {
    d.now.map_or(0, |(b, t)| if d.ended { b } else { b + (t.elapsed().as_micros() as u64).min(60_000) * SOUND as u64 / 1_000_000 })
}

pub struct Player {
    shared: Arc<Shared>,
}
impl Player {
    /// Begins at once. Pictures are not wider than `wide`. `tell` is called from another thread when it has ended.
    pub fn new(footage: &Footage, at: u64, wide: u32, card: Arc<Card>, speakers: Speakers, tell: Arc<dyn Fn() + Send + Sync>) -> Player {
        // A whole number of beats.
        let at = at / 15 * 15;
        let shared = Arc::new(Shared { footage: footage.clone(), at, desk: Mutex::default(), more: Condvar::new() });
        let (a, b) = (shared.clone(), shared.clone());
        std::thread::spawn(move || {
            pictures(&a, card, wide);
            lock(&a.desk).ready = true;
            a.more.notify_all();
        });
        std::thread::spawn(move || {
            sound(&b, &speakers);
            lock(&b.desk).ended = true;
            tell();
        });
        Player { shared }
    }
    /// The place that is heard now.
    pub fn at(&self) -> u64 {
        let d = lock(&self.shared.desk);
        let b = beat(&d);
        let leg = d.legs.iter().rev().find(|l| l.beat <= b);
        leg.map_or(self.shared.at, |l| (l.from + (b - l.beat) * RATE / SOUND as u64).min(l.to))
    }
    /// The picture that is due, if it is another one than before.
    pub fn picture(&self) -> Option<Picture> {
        let mut d = lock(&self.shared.desk);
        let now = beat(&d);
        let n = d.pictures.iter().take_while(|p| p.0 <= now).count();
        let p = d.pictures.drain(..n).next_back();
        if p.is_some() {
            self.shared.more.notify_all();
        }
        p.map(|p| p.1)
    }
    pub fn ended(&self) -> bool {
        lock(&self.shared.desk).ended
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let mut d = lock(&self.shared.desk);
        d.over = true;
        d.pictures.clear();
        self.shared.more.notify_all();
    }
}

fn sound(s: &Shared, speakers: &Speakers) {
    // SAFETY: this thread is only for this.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // Nothing is heard before it can be seen.
    if !s.wait(Duration::from_secs(4), |d| d.ready) {
        return;
    }
    let mute = || Box::new(Mute { since: None, put: 0 });
    // Without one it is looked for again after a while.
    let later = || Some(Instant::now() + Duration::from_secs(1));
    let (mut out, mut look): (Box<dyn Speaker>, _) = speakers().map_or_else(|| (mute() as _, later()), |o| (o, None));
    // What there is to hear, and up to where it was given away. `base` is where the present speaker began.
    let mut pcm: VecDeque<(u64, Vec<f32>)> = VecDeque::new();
    let (mut put, mut base, mut have, mut legs, mut more) = (0, 0, 0, 0, true);
    let mut moved = (0, Instant::now());
    let mut lost = 0;
    loop {
        while more && have < put + SOUND as u64 {
            match s.leg(legs) {
                Some(l) => {
                    // What cannot be read is as long as it would have been.
                    let v = clips::sound(&s.footage, l.from, l.to).unwrap_or_else(|_| vec![0.0; beats(l.to - l.from) as usize * 2]);
                    pcm.push_back((l.beat, v));
                    (have, legs) = (l.end(), legs + 1);
                }
                None => more = false,
            }
            if lock(&s.desk).over {
                return;
            }
        }
        let mut there = true;
        while let Some(v) = pcm.iter().find_map(|(b, v)| v.get((put.checked_sub(*b)? * 2) as usize..).filter(|v| !v.is_empty())) {
            match out.put(v) {
                Some(0) => break,
                Some(n) => put += n as u64,
                None => {
                    there = false;
                    break;
                }
            }
        }
        let heard = out.heard().filter(|_| there).map(|h| (base + h).min(put));
        let Some(heard) = heard else {
            // Headphones were plugged in or taken off. It goes on from what was heard last.
            base = moved.0;
            put = base;
            lost += 1;
            (out, look) = (mute(), None);
            // One that is lost again and again without a sound is not asked any more.
            if lost < 5 {
                if !s.wait(Duration::from_millis(50), |_| false) {
                    return;
                }
                match speakers() {
                    Some(o) => out = o,
                    None => look = later(),
                }
            }
            continue;
        };
        if heard > moved.0 {
            moved = (heard, Instant::now());
            if look.is_none() {
                lost = 0;
            }
        }
        if look.is_some_and(|t| t <= Instant::now()) {
            look = later();
            if let Some(o) = speakers() {
                (out, look, base, put) = (o, None, moved.0, moved.0);
                continue;
            }
        }
        while pcm.front().is_some_and(|(b, v)| b + (v.len() as u64 / 2) <= heard) {
            pcm.pop_front();
        }
        lock(&s.desk).now = Some(moved);
        // Some devices keep the last bit for themselves.
        if !more && put >= have && (heard >= have || moved.1.elapsed() > Duration::from_millis(400)) {
            lock(&s.desk).now = Some((have, Instant::now()));
            return;
        }
        if !s.wait(Duration::from_millis(10), |_| false) {
            return;
        }
    }
}

/// So many wait to be seen. They are large.
const WAITING: usize = 10;
/// More of them in a second are not shown.
const SHOWN: u64 = 60;
type Opened = io::Result<(Small, u64)>;

fn pictures(s: &Arc<Shared>, card: Arc<Card>, wide: u32) {
    fn open(s: &Shared, l: Leg, card: &Card, wide: u32) -> Opened {
        let p = clips::piece(&s.footage, l.from, l.to)?;
        Ok((Small::new(card, &p.bytes, wide)?, p.from))
    }
    let mut ahead: Option<JoinHandle<Opened>> = None;
    for i in 0.. {
        let Some(leg) = s.leg(i) else { return };
        let small = ahead.take().and_then(|a| a.join().ok()).unwrap_or_else(|| open(s, leg, &card, wide));
        // The next one is ready when this one ends.
        ahead = s.leg(i + 1).map(|l| {
            let (s, card) = (s.clone(), card.clone());
            std::thread::spawn(move || open(&s, l, &card, wide))
        });
        // Without its pictures it can still be heard.
        let on = small.and_then(|(small, from)| walk(s, leg, small, from));
        if on.is_ok_and(|on| !on) || lock(&s.desk).over {
            return;
        }
    }
}
/// Gives the pictures of one leg away. False if it is over.
fn walk(s: &Shared, leg: Leg, mut small: Small, from: u64) -> io::Result<bool> {
    let mut held = None;
    let mut shown = Instant::now();
    let mut jumped = 0;
    loop {
        let next = small.frame()?;
        // Where the video begins is a bit before the first beat, and then it is the first.
        let due = next.as_ref().map(|n| leg.beat + beats((from + places(n.0)).saturating_sub(leg.from)));
        let tick = |b: u64| b * SHOWN / SOUND as u64;
        if let Some((b, h)) = held.take().filter(|(b, _): &(u64, _)| due.is_none_or(|d| tick(d) > tick(*b))) {
            // One that comes too late is not worth the time, but something has to move.
            while !s.wait(Duration::from_secs(60), |d| d.pictures.len() < WAITING) || lock(&s.desk).pictures.len() >= WAITING {
                if lock(&s.desk).over {
                    return Ok(false);
                }
            }
            let now = beat(&lock(&s.desk));
            if b + SOUND as u64 / 4 > now || shown.elapsed() > Duration::from_millis(250) {
                let p = small.picture(&h)?;
                shown = Instant::now();
                let mut d = lock(&s.desk);
                d.pictures.push_back((b, p));
                d.ready = true;
                drop(d);
                s.more.notify_all();
            }
            // Far behind: on to where it is by then.
            let to = now + SOUND as u64 / 2;
            if now > b + SOUND as u64 && to > jumped + 3 * SOUND as u64 {
                if to >= leg.end() {
                    return Ok(true);
                }
                jumped = to;
                small.seek(time(leg.from + (to - leg.beat) * RATE / SOUND as u64 - from))?;
                continue;
            }
        }
        match (next, due) {
            (Some(n), Some(d)) if d < leg.end() => held = Some((d, n)),
            _ => return Ok(true),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::footage::tests::ROOM;
    use crate::peek::tests::which;

    /// Keeps what it is given, and lets time go by.
    pub struct Ear {
        mute: Mute,
        got: Arc<Mutex<Vec<f32>>>,
        /// It is taken away after so many.
        until: u64,
    }
    impl Speaker for Ear {
        fn put(&mut self, v: &[f32]) -> Option<usize> {
            let n = self.mute.put(v).filter(|_| self.mute.gone() < self.until)?;
            lock(&self.got).extend(&v[..n * 2]);
            Some(n)
        }
        fn heard(&mut self) -> Option<u64> {
            self.mute.heard()
        }
    }
    impl Drop for Ear {
        fn drop(&mut self) {
            // What was not heard yet is not heard any more.
            let gone = self.mute.gone().min(self.mute.put);
            let mut g = lock(&self.got);
            let n = g.len() - (self.mute.put - gone) as usize * 2;
            g.truncate(n);
        }
    }
    /// All that is heard from now on. The first speaker is there for so many samples.
    pub fn ear(first: u64) -> (Speakers, Arc<Mutex<Vec<f32>>>) {
        let got: Arc<Mutex<Vec<f32>>> = Arc::default();
        let (g, first) = (got.clone(), Mutex::new(Some(first)));
        let find = move || Some(Box::new(Ear { mute: Mute { since: None, put: 0 }, got: g.clone(), until: lock(&first).take().unwrap_or(u64::MAX) }) as Box<dyn Speaker>);
        (Arc::new(find), got)
    }
    /// Where clicks begin, in seconds.
    fn clicks(v: &[f32]) -> Vec<f64> {
        let loud: Vec<usize> = v.chunks(2).enumerate().filter(|(_, p)| p[0].abs() > 0.3).map(|p| p.0).collect();
        loud.iter().enumerate().filter(|(i, n)| *i == 0 || **n > loud[i - 1] + 4000).map(|(_, n)| *n as f64 / 48_000.0).collect()
    }

    #[test]
    fn sound_and_pictures_stay_together_over_seams_and_gaps() {
        // The second run begins with a click of its own, in the place of what would come after five seconds.
        let (f, _d) = made("play", &[(5, 320), (4, 640)], ROOM);
        let (speakers, got) = ear(60_000);
        let from = 3 * RATE / 2;
        let p = Player::new(&f, from, 320, Arc::new(Card::none()), speakers, Arc::new(|| {}));
        let (begun, mut seen) = (Instant::now(), vec![]);
        while !p.ended() {
            assert!(begun.elapsed() < Duration::from_secs(20));
            // The place first: it goes on.
            let at = p.at();
            if let Some(q) = p.picture() {
                seen.push((at, which(&q)));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(p.at(), f.list().sessions[1].to);
        // Seven seconds and a half in tenths. What was seen is what belongs to the place, or the one after or before.
        assert!(seen.len() > 60, "{}", seen.len());
        assert_eq!(seen[0].1, 15);
        let second = f.list().sessions[1].from;
        for (at, n) in &seen {
            // The second is twice as wide, so its bar has gone half as far.
            let (begun, n) = if *at >= second { (second, n * 2) } else { (0, *n) };
            let off = (n as i64 - ((*at - begun) * 10 / RATE) as i64).rem_euclid(30);
            assert!([0, 1, 29].contains(&off), "at {at} there is {n}");
        }
        let c = clicks(&lock(&got));
        assert_eq!(c.len(), 3, "{c:?}");
        // At three seconds, where the second begins, and three seconds later. The speaker was changed before the first.
        for (is, should) in c.iter().zip([1.5, 3.5, 6.5]) {
            assert!((is - should).abs() < 0.08, "{c:?}");
        }
    }
    #[test]
    fn a_speaker_that_comes_back_late_is_heard_again() {
        let (f, _d) = made("play-late", &[(7, 320)], ROOM);
        let (ears, got) = ear(30_000);
        let asked = Arc::new(Mutex::new(0));
        let n = asked.clone();
        // None is there when the first one has just gone.
        let speakers: Speakers = Arc::new(move || {
            *lock(&n) += 1;
            if *lock(&n) == 2 {
                None
            } else {
                ears()
            }
        });
        let p = Player::new(&f, 3 * RATE / 2, 320, Arc::new(Card::none()), speakers, Arc::new(|| {}));
        let t = Instant::now();
        while !p.ended() {
            assert!(t.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((p.at(), *lock(&asked)), (f.list().sessions[0].to, 3));
        // The click at six seconds is a second before the end. About one second was heard by nobody.
        let got = lock(&got);
        let end = got.len() as f64 / 96_000.0;
        let c = clicks(&got);
        assert!((3.9..4.8).contains(&end) && c.last().is_some_and(|c| (end - c - 1.0).abs() < 0.1), "{c:?} of {end}");
    }
    #[test]
    fn it_is_silent_at_once_when_it_is_dropped() {
        let (f, _d) = made("stop", &[(12, 320)], ROOM);
        let (speakers, got) = ear(u64::MAX);
        let p = Player::new(&f, 0, 320, Arc::new(Card::none()), speakers, Arc::new(|| {}));
        let t = Instant::now();
        while p.at() < RATE / 2 {
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        let shared = Arc::downgrade(&p.shared);
        drop(p);
        let t = Instant::now();
        while shared.strong_count() > 0 {
            assert!(t.elapsed() < Duration::from_secs(2), "somebody still holds it");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(lock(&got).len() / 2 < 48_000, "{}", lock(&got).len());
    }
    #[test]
    fn sound_goes_on_over_a_seam_without_a_click() {
        let (f, _d) = made("seam", &[(12, 320)], ROOM);
        let all = clips::sound(&f, 0, 11 * RATE).unwrap();
        assert_eq!(all.len(), 11 * 96_000);
        // In parts that begin anywhere, it is the same.
        let mut parts = vec![];
        for w in [0, 100_005, 340_020, 341_010, 700_005, 11 * RATE].windows(2) {
            parts.extend(clips::sound(&f, w[0], w[1]).unwrap());
        }
        assert_eq!(parts.len(), all.len());
        let most = all.iter().zip(&parts).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(most < 0.02, "{most}");
        assert_eq!(clicks(&all).len(), 4);
    }
}
