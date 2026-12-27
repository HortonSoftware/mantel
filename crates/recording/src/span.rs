//! Where everything lies on the timeline: footage from left to right without the time in between, times as people say them, and signs
//! that do not lie on each other. Only numbers, so all of it can be tested without a picture.
use crate::footage::{Kind, Listing, Mark, RATE};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

const DAY: u64 = 86_400;

/// Milliseconds since 1970 by the clock of this place, so that days begin at midnight.
pub fn local(ms: u64) -> u64 {
    const FROM_1601: u64 = 11_644_473_600_000;
    let ticks = (ms + FROM_1601).saturating_mul(10_000);
    let file = |t: u64| FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut here, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: plain numbers in and out.
    let ok = unsafe { FileTimeToSystemTime(&file(ticks), &mut utc).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)).and_then(|()| SystemTimeToFileTime(&here, &mut out)) };
    match ok {
        Ok(()) => (((out.dwHighDateTime as u64) << 32 | out.dwLowDateTime as u64) / 10_000).saturating_sub(FROM_1601),
        Err(_) => ms,
    }
}
/// "4:00 PM", or with seconds.
fn clock(second: u64, seconds: bool) -> String {
    let (h, m, s) = (second / 3600 % 24, second / 60 % 60, second % 60);
    let (twelve, half) = ((h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" });
    match seconds {
        true => format!("{twelve}:{m:02}:{s:02} {half}"),
        false => format!("{twelve}:{m:02} {half}"),
    }
}
/// "Today", "Yesterday" or "Mar 9". Both are local.
fn day(at: u64, now: u64) -> String {
    let (d, today) = (at / 1000 / DAY, now / 1000 / DAY);
    match today.checked_sub(d) {
        Some(0) => return "Today".into(),
        Some(1) => return "Yesterday".into(),
        _ => {}
    }
    // The usual way with years that begin in March, so that the odd day comes last.
    let z = d + 719_468;
    let of = z % 146_097;
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let of = of - (365 * year + year / 4 - year / 100);
    let m = (5 * of + 2) / 153;
    let names = ["Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan", "Feb"];
    format!("{} {}", names[m as usize % 12], of - (153 * m + 2) / 5 + 1)
}
/// A moment in full: "4:00:05 PM", with the day in front unless it is today or `short`.
pub fn moment(wall: u64, now: u64, short: bool) -> String {
    let (at, now) = (local(wall), local(now));
    let time = clock(at / 1000 % DAY, true);
    if short || at / 1000 / DAY == now / 1000 / DAY {
        time
    } else {
        format!("{}, {time}", day(at, now))
    }
}
/// "5.8 seconds", "1 min 5 s", "1 hr 2 min".
pub fn length(places: u64) -> String {
    let tenths = (places * 10 + RATE / 2) / RATE;
    let s = (tenths + 5) / 10;
    match s {
        _ if tenths == 10 => "1 second".into(),
        _ if tenths < 600 => format!("{} seconds", tenths as f64 / 10.0),
        s if s < 3600 && s % 60 == 0 => format!("{} min", s / 60),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} hr {} min", s / 3600, s / 60 % 60),
    }
}

/// What there is, put end to end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub list: Listing,
    /// How much footage there is before each session.
    before: Vec<u64>,
    pub long: u64,
}
impl Span {
    pub fn new(mut list: Listing) -> Span {
        // A mark that was set just now waits for its footage. Until then it would stand at a wrong place.
        let last = list.sessions.last().map_or(0, |s| s.to);
        list.marks.retain(|m| m.at <= last);
        let mut long = 0;
        let before = list
            .sessions
            .iter()
            .map(|s| {
                long += s.to - s.from;
                long - (s.to - s.from)
            })
            .collect();
        Span { list, before, long }
    }
    pub fn is_empty(&self) -> bool {
        self.long == 0
    }
    pub fn first(&self) -> u64 {
        self.list.sessions.first().map_or(0, |s| s.from)
    }
    pub fn last(&self) -> u64 {
        self.list.sessions.last().map_or(0, |s| s.to)
    }
    /// The session a place is in, or the next one after a gap.
    pub fn session(&self, at: u64) -> Option<usize> {
        let i = self.list.sessions.partition_point(|s| s.to <= at);
        (!self.list.sessions.is_empty()).then(|| i.min(self.list.sessions.len() - 1))
    }
    /// The nearest place there is, forwards over a gap.
    pub fn near(&self, at: u64) -> u64 {
        self.session(at).map_or(0, |i| at.clamp(self.list.sessions[i].from, self.list.sessions[i].to))
    }
    /// How much footage lies before a place.
    pub fn flat(&self, at: u64) -> u64 {
        self.session(at).map_or(0, |i| {
            let s = &self.list.sessions[i];
            self.before[i] + at.clamp(s.from, s.to) - s.from
        })
    }
    /// The place with so much footage before it.
    pub fn place(&self, flat: u64) -> u64 {
        let i = self.before.partition_point(|b| *b <= flat).saturating_sub(1);
        self.list.sessions.get(i).map_or(0, |s| (s.from + flat - self.before[i]).min(s.to))
    }
    /// So much footage further, or back. Gaps do not count.
    pub fn step(&self, at: u64, by: i64) -> u64 {
        self.place(self.flat(at).saturating_add_signed(by).min(self.long))
    }
    pub fn wall(&self, at: u64) -> u64 {
        // Where one ends and the next begins it is the beginning that counts.
        let s = self.session(at).map(|i| &self.list.sessions[i]);
        s.map_or(0, |s| s.start + (at.clamp(s.from, s.to) - s.from) * 1000 / RATE)
    }
    /// The mark before or after a place.
    pub fn mark(&self, at: u64, on: bool) -> Option<&Mark> {
        let near = RATE / 50;
        let m = &self.list.marks;
        if on {
            m.iter().find(|m| m.at > at + near)
        } else {
            m.iter().rev().find(|m| m.at + near < at)
        }
    }
}

/// Which part of it is seen. Units of the window are `x`, from the left end of what is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Units for each place.
    pub per: f64,
    /// How much is scrolled away on the left.
    pub left: f64,
    pub gap: f64,
    pub w: f64,
}
/// How wide a gap is, unless there are very many.
const GAP: f64 = 8.0;
/// A second is never wider than this, unless there is hardly any footage.
pub const MOST: f64 = 100.0;

impl View {
    /// All of it.
    pub fn all(s: &Span, w: f64) -> View {
        let gaps = s.list.sessions.len().saturating_sub(1) as f64;
        let gap = if gaps > 0.0 { GAP.min(w * 0.25 / gaps) } else { 0.0 };
        View { per: (w - gap * gaps).max(1.0) / s.long.max(1) as f64, left: 0.0, gap, w }
    }
    /// Seen as large as this, or all of it.
    pub fn of(s: &Span, w: f64, zoom: Option<(f64, f64)>) -> View {
        let all = View::all(s, w);
        zoom.map_or(all, |(per, left)| View { per, left, ..all })
    }
    pub fn total(&self, s: &Span) -> f64 {
        s.long as f64 * self.per + s.list.sessions.len().saturating_sub(1) as f64 * self.gap
    }
    /// How far it can be scrolled.
    pub fn most(&self, s: &Span) -> f64 {
        (self.total(s) - self.w).max(0.0)
    }
    /// From where to where a session reaches.
    pub fn session(&self, s: &Span, i: usize) -> (f64, f64) {
        let from = s.before[i] as f64 * self.per + i as f64 * self.gap - self.left;
        (from, from + (s.list.sessions[i].to - s.list.sessions[i].from) as f64 * self.per)
    }
    pub fn x(&self, s: &Span, at: u64) -> f64 {
        s.session(at).map_or(0.0, |i| self.session(s, i).0 + (s.near(at) - s.list.sessions[i].from) as f64 * self.per)
    }
    /// The same for where something ends, which is before a gap and not after it.
    pub fn end(&self, s: &Span, at: u64) -> f64 {
        self.x(s, at.saturating_sub(1).max(s.first())) + self.per
    }
    /// The place at an x.
    pub fn at(&self, s: &Span, x: f64) -> u64 {
        let n = s.list.sessions.len();
        // The last one that begins before it.
        let (mut lo, mut hi) = (0, n);
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if self.session(s, mid).0 <= x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let Some(of) = s.list.sessions.get(lo) else { return 0 };
        let (from, to) = self.session(s, lo);
        if x > to + self.gap / 2.0 && lo + 1 < n {
            return s.list.sessions[lo + 1].from;
        }
        // The very end of one is where the next one begins, so it is the last bit of it.
        let most = if lo + 1 < n { of.to - of.from - 1 } else { of.to - of.from };
        of.from + (((x - from) / self.per).max(0.0) as u64).min(most)
    }
    /// The sessions of which something is seen.
    pub fn seen(&self, s: &Span) -> std::ops::Range<usize> {
        let n = s.list.sessions.len();
        let (a, b) = (s.session(self.at(s, 0.0)).unwrap_or(0), s.session(self.at(s, self.w)).map_or(0, |i| i + 1));
        a.min(n)..b.min(n)
    }
    /// Larger or smaller by a factor, with what is at `x` staying there. None is all of it.
    pub fn zoom(&self, s: &Span, x: f64, by: f64) -> Option<(f64, f64)> {
        let all = View::all(s, self.w);
        let most = (MOST / RATE as f64).max(all.per);
        let per = (self.per * by).clamp(all.per, most);
        if per <= all.per * 1.0001 {
            return None;
        }
        let at = self.at(s, x);
        let new = View { per, left: 0.0, ..*self };
        Some((per, (new.x(s, at) - x).clamp(0.0, new.most(s))))
    }
}

/// A word under the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// Where its line is, and where the text begins.
    pub x: f64,
    pub text_x: f64,
    pub w: f64,
    pub text: String,
    /// Another day begins here.
    pub day: bool,
}
const STEPS: [u64; 17] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10_800, 21_600, 43_200];
/// Between two words.
const APART: f64 = 14.0;

/// The times that fit under what is seen. `wide` measures a text.
pub fn labels(s: &Span, v: &View, now: u64, wide: &dyn Fn(&str) -> f32) -> Vec<Label> {
    let now = local(now);
    let room = |seconds: bool| wide(if seconds { "10:00:00 PM" } else { "10:00 PM" }) as f64 + 2.0 * APART;
    let second = v.per * RATE as f64;
    let every = STEPS.iter().copied().find(|n| *n as f64 * second >= room(*n < 60)).unwrap_or(DAY);
    let fine = every < 60;
    // What comes first in line gets its room first: days, then where something begins, then the times between.
    let mut all: Vec<(u8, f64, u64, bool)> = vec![];
    let mut days = local(s.list.sessions.first().map_or(0, |f| f.start)) / 1000 / DAY;
    let seen = v.seen(s);
    for (i, of) in s.list.sessions.iter().enumerate() {
        let (from, to) = (local(of.start), local(of.end));
        let new = from / 1000 / DAY != days || i == 0 && days != now / 1000 / DAY;
        days = to / 1000 / DAY;
        if !seen.contains(&i) {
            continue;
        }
        let x0 = v.session(s, i).0;
        let x = |t: u64| x0 + (t - from) as f64 * RATE as f64 / 1000.0 * v.per;
        all.push((if new { 0 } else { 1 }, x0, from, new));
        let first = from + ((-x0).max(0.0) / v.per * 1000.0 / RATE as f64) as u64;
        let mut t = first.div_ceil(every * 1000) * every * 1000;
        while t < to && x(t) < v.w {
            let midnight = (t / 1000).is_multiple_of(DAY);
            if t > from {
                all.push((if midnight { 0 } else { 2 }, x(t), t, midnight));
            }
            t += every * 1000;
        }
    }
    all.sort_by_key(|a| a.0);
    let mut out: Vec<Label> = vec![];
    for (rank, x, t, new) in all {
        let time = clock(t / 1000 % DAY, fine);
        let text = if new { format!("{}, {time}", day(t, now)) } else { time };
        let w = wide(&text) as f64;
        // A day is worth moving for, as long as its line is seen.
        let text_x = if rank == 0 && x >= 0.0 { x.min(v.w - w) } else { x };
        let free = x >= -0.5 && text_x + w <= v.w + 0.5 && out.iter().all(|l| text_x >= l.text_x + l.w + APART || text_x + w + APART <= l.text_x);
        if free {
            out.push(Label { x, text_x, w, text, day: new });
        }
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

/// Marks that are so close that they share one sign.
#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub x: f64,
    pub marks: Vec<Mark>,
}
impl Sign {
    /// The person's own ones count most.
    pub fn kind(&self) -> Kind {
        let has = |k| self.marks.iter().any(|m| m.kind == k);
        [Kind::Marker, Kind::Clip].into_iter().find(|k| has(*k)).unwrap_or(Kind::Picture)
    }
}
/// The signs that are seen, each `wide`.
pub fn signs(s: &Span, v: &View, wide: f64) -> Vec<Sign> {
    let mut out: Vec<Sign> = vec![];
    for m in &s.list.marks {
        let x = v.x(s, m.at);
        if x < -wide / 2.0 || x > v.w + wide / 2.0 {
            continue;
        }
        match out.last_mut() {
            Some(l) if x - l.x < wide => l.marks.push(m.clone()),
            _ => out.push(Sign { x, marks: vec![m.clone()] }),
        }
    }
    out
}

/// Which small pictures are shown: from place to place, and which picture stands there. They lie on places that do not depend on what else
/// there is, so that they stay when footage comes and goes. Each is about `wide` units wide.
pub fn film(s: &Span, v: &View, i: usize, wide: f64) -> Vec<(u64, u64)> {
    let of = &s.list.sessions[i];
    // Doubled until it is wide enough.
    let mut every = RATE;
    while (every as f64) * v.per < wide * 0.75 {
        every *= 2;
    }
    let (x0, x1) = v.session(s, i);
    if x1 - x0 < wide {
        return vec![(of.from, of.to)];
    }
    let from = of.from + ((-x0).max(0.0) / v.per) as u64;
    let to = of.to.min(of.from.saturating_add(((v.w - x0).max(0.0) / v.per).ceil() as u64));
    let mut at = from / every * every;
    let mut out = vec![];
    while at < to {
        out.push((at.max(of.from), (at + every).min(of.to)));
        at += every;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footage::Session;

    const HOUR: u64 = 3600 * RATE;
    /// Sessions of so many seconds each, with so many seconds of nothing before each. The first begins at this time of a local day.
    fn made(start: u64, all: &[(u64, u64)]) -> Span {
        let (mut at, mut wall) = (500, start);
        let sessions = all
            .iter()
            .enumerate()
            .map(|(i, (gap, long))| {
                wall += gap * 1000;
                // Places can be missing between two of them.
                at += 7;
                let s = Session { from: at, to: at + long * RATE, start: wall, end: wall + long * 1000, gap: (i > 0).then_some(gap * 1000), w: 1920, h: 1080, fps: 60 };
                (at, wall) = (s.to, s.end);
                s
            })
            .collect();
        Span::new(Listing { sessions, marks: vec![], bytes: 1 })
    }
    /// A moment that is 4:00 PM here.
    fn four() -> u64 {
        let t = 1_773_000_000_000;
        t - local(t) % 86_400_000 + 16 * 3_600_000
    }
    fn wide(s: &str) -> f32 {
        s.len() as f32 * 6.5
    }

    #[test]
    fn places_and_the_timeline_agree() {
        let s = made(four(), &[(0, 100), (9000, 3), (5, 50)]);
        assert_eq!((s.long, s.flat(s.last()), s.place(s.long)), (153 * RATE, 153 * RATE, s.last()));
        for zoom in [None, Some((40.0 / RATE as f64, 900.0))] {
            let v = View::of(&s, 1000.0, zoom);
            for flat in (0..s.long).step_by(RATE as usize / 3) {
                let at = s.place(flat);
                assert_eq!(s.flat(at), flat);
                assert!(v.at(&s, v.x(&s, at)).abs_diff(at) <= 2, "{flat}");
            }
            // In the middle of a gap it is one side or the other, and never a place that is not there.
            let end = v.session(&s, 0).1;
            assert!(v.at(&s, end + 1.0) < s.list.sessions[0].to && v.at(&s, end + v.gap - 1.0) == s.list.sessions[1].from);
        }
        let v = View::all(&s, 1000.0);
        assert!((v.x(&s, s.last()) - 1000.0).abs() < 0.01 && v.most(&s) < 0.01);
        assert!(v.end(&s, s.list.sessions[0].to) < v.x(&s, s.list.sessions[1].from) - 7.0, "an end is before the gap");
        // Steps go over gaps as if they were not there.
        let a = s.list.sessions[0].to - RATE;
        assert_eq!(s.step(a, 2 * RATE as i64), s.list.sessions[1].from + RATE);
        assert_eq!((s.step(a, -999 * RATE as i64), s.step(a, 999 * RATE as i64)), (s.first(), s.last()));
        assert_eq!(s.near(s.list.sessions[0].to + 3), s.list.sessions[1].from);
        let none = Span::default();
        assert_eq!((none.near(9), none.step(9, 5), View::all(&none, 100.0).at(&none, 50.0)), (0, 0, 0));
    }
    #[test]
    fn it_grows_around_the_pointer_and_ends_at_all_of_it() {
        let s = made(four(), &[(0, 7200), (9000, 3600)]);
        let mut v = View::all(&s, 1000.0);
        let (x, mut zoom) = (300.0, None);
        let at = v.at(&s, x);
        for _ in 0..60 {
            zoom = v.zoom(&s, x, 1.25);
            v = View::of(&s, 1000.0, zoom);
            assert!((v.x(&s, at) - x).abs() < 1.0 + v.per);
        }
        assert!((v.per * RATE as f64 - MOST).abs() < 0.01, "there is an end to it");
        for _ in 0..80 {
            zoom = v.zoom(&s, 900.0, 0.8);
            v = View::of(&s, 1000.0, zoom);
            assert!(v.left >= 0.0 && v.left <= v.most(&s) + 0.01);
        }
        assert_eq!(zoom, None);
    }
    #[test]
    fn times_are_said_where_they_fit() {
        let texts = |s: &Span, v: &View, now| labels(s, v, now, &wide).iter().map(|l| l.text.clone()).collect::<Vec<_>>();
        let s = made(four(), &[(0, 7200)]);
        let v = View::all(&s, 1000.0);
        let all = texts(&s, &v, four() + 7_200_000);
        assert_eq!(all[..3], ["4:00 PM", "4:10 PM", "4:20 PM"], "today needs no day");
        // The next morning the evening before is yesterday, and the morning is today.
        let morning = made(four() + 5 * 3_600_000, &[(0, 3600), (11 * 3600, 3600)]);
        let now = four() + 18 * 3_600_000;
        let all = texts(&morning, &View::all(&morning, 1000.0), now);
        assert_eq!(all[0], "Yesterday, 9:00 PM");
        assert!(all.contains(&"Today, 9:00 AM".to_string()), "{all:?}");
        // Over midnight, and days ago.
        let night = made(four() + 7 * 3_600_000, &[(0, 7200)]);
        let all = texts(&night, &View::all(&night, 1000.0), now + 86_400_000 * 40);
        assert!(all[0].ends_with(", 11:00 PM") && !all[0].starts_with("Yes") && all.iter().any(|t| t.ends_with(", 12:00 AM")), "{all:?}");
        // Near enough for seconds, and nothing lies on anything in any size of text.
        for (k, per) in [(1.0, 50.0), (2.25, 50.0), (2.25, 0.05), (1.0, 3.0)] {
            let v = View { per: per / RATE as f64, left: 0.0, gap: 8.0, w: 1000.0 };
            let l = labels(&morning, &v, now, &|t| wide(t) * k);
            assert!(l.windows(2).all(|w| w[0].text_x + w[0].w + APART <= w[1].text_x + 0.01) && !l.is_empty());
            assert!(l.iter().all(|l| l.text_x + l.w <= 1000.5));
        }
        let v = View { per: 50.0 / RATE as f64, left: 0.0, gap: 0.0, w: 1000.0 };
        assert_eq!(texts(&s, &v, four())[..2], ["4:00:00 PM", "4:00:02 PM"]);
        assert_eq!(moment(four() + 5000, four(), false), "4:00:05 PM");
        assert_eq!(moment(four(), four() + 86_400_000, false), "Yesterday, 4:00:00 PM");
        assert_eq!([58 * RATE / 10, RATE, 65 * RATE, 120 * RATE, 2 * HOUR].map(length), ["5.8 seconds", "1 second", "1 min 5 s", "2 min", "2 hr 0 min"]);
    }
    #[test]
    fn very_many_gaps_still_leave_room_for_footage() {
        let s = made(four(), &[(60, 1); 400]);
        let v = View::all(&s, 800.0);
        assert!((v.total(&s) - 800.0).abs() < 0.01 && v.session(&s, 7).1 - v.session(&s, 7).0 > 1.4);
        assert_eq!(v.seen(&s), 0..400);
        assert!(labels(&s, &v, four(), &wide).len() < 15);
    }
    #[test]
    fn small_pictures_stay_when_old_footage_goes() {
        let s = made(four(), &[(0, 3600)]);
        let v = View::of(&s, 1000.0, Some((2.0 / RATE as f64, 0.0)));
        let one: Vec<u64> = film(&s, &v, 0, 100.0).iter().map(|f| f.0).collect();
        let mut later = s.list.clone();
        later.sessions[0].from += 100 * RATE;
        let later = Span::new(later);
        let two: Vec<u64> = film(&later, &v, 0, 100.0).iter().map(|f| f.0).collect();
        assert!(one.len() <= 13 && two[1..].iter().filter(|p| one.contains(p)).count() >= one.len() - 3, "{one:?} {two:?}");
        assert!(film(&s, &View { left: 5000.0, ..v }, 0, 100.0).len() <= 13, "only what is seen");
    }
    #[test]
    fn marks_that_lie_close_share_a_sign() {
        let mut s = made(four(), &[(0, 7200)]);
        let first = s.first();
        s.list.marks = [(10, Kind::Picture), (20, Kind::Marker), (3000, Kind::Clip)].iter().map(|(t, k)| Mark { at: first + t * RATE, ..Mark::new(*k, 0, None) }).collect();
        let v = View::all(&s, 1000.0);
        let all = signs(&s, &v, 22.0);
        assert_eq!(all.iter().map(|g| (g.marks.len(), g.kind())).collect::<Vec<_>>(), [(2, Kind::Marker), (1, Kind::Clip)]);
        let near = View::of(&s, 1000.0, Some((5.0 / RATE as f64, 0.0)));
        assert_eq!(signs(&s, &near, 22.0).len(), 2, "both of them, and not the far one");
        let on = |at, on| s.mark(at, on).map(|m| (m.at - first) / RATE);
        assert_eq!((on(first, true), on(first + 10 * RATE, true), on(first + 3000 * RATE, true), on(first + 10 * RATE, false)), (Some(10), Some(20), None, None));
    }
}
