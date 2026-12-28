//! Files on their way, in both directions: one at a time each way, the others wait in line, and what the person gets to see of it. Here
//! nothing is read, written or sent. The lanes do that and say how it went.

use crate::desk::At;
use crate::talk::{Say, Why, LINE_UP, MAX_FILE};
use crate::when::SECOND;
use std::collections::VecDeque;
use std::path::PathBuf;

/// What takes no longer than this is not shown while it goes on.
const SOON: u64 = 600;
/// What comes so soon after the last one still belongs to it.
const TOGETHER: u64 = 5 * SECOND;
/// How many that are over can still be opened.
const PAST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// From the phone.
    In,
    Out,
}
impl Way {
    pub fn word(self) -> &'static str {
        match self {
            Way::In => "in",
            Way::Out => "out",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parcel {
    /// 24 hex digits. Of a file for the phone it is that of its lane.
    pub id: String,
    /// As the other side calls it, or as it is called here.
    pub name: String,
    pub mime: String,
    pub size: Option<u64>,
    /// Where one for the phone lies.
    pub path: PathBuf,
    /// The phone has asked for it with this number. Then the PC shows nothing.
    pub n: Option<u64>,
}

/// How one ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Here is where it lies, if it came from the phone.
    Done(PathBuf),
    /// `known`: the phone has heard it in the lane.
    Not { why: Why, known: bool },
}
pub fn not(why: Why) -> End {
    End::Not { why, known: false }
}

/// Files that went together, as the person sees them.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub id: String,
    pub way: Way,
    begun: u64,
    /// It has taken long enough to be shown while it goes on.
    pub shown: bool,
    /// When it was over. A file that comes right after it opens it again: it can be seen and stopped like the first one.
    pub over: Option<u64>,
    last: u64,
    /// Those that did not get there, by their ids. The phone may offer them again.
    lost: Vec<String>,
    /// The name of the first, and how many there are.
    pub name: String,
    pub count: usize,
    pub done: usize,
    /// Of those that are done, and of the one that is under way.
    pub bytes: u64,
    pub moved: u64,
    /// None: nobody knows how many.
    pub all: Option<u64>,
    /// Where the last ones lie that came.
    pub path: Option<PathBuf>,
    pub trouble: Option<Why>,
}
impl Batch {
    /// This one does not get there, and is not to be waited for any more.
    fn lose(&mut self, p: Parcel, why: Why) {
        self.trouble = Some(why);
        self.all = self.all.zip(p.size).map(|(a, s)| a.saturating_sub(s));
        self.lost.push(p.id);
    }
    pub fn share(&self) -> Option<f64> {
        self.all.filter(|a| *a > 0).map(|a| ((self.bytes + self.moved) as f64 / a as f64).clamp(0.0, 1.0))
    }
}

#[derive(Default)]
struct Lines {
    now: Option<Parcel>,
    /// Somebody has stopped the one that is under way. Its lane still has to say so.
    stopped: Option<Why>,
    wait: VecDeque<Parcel>,
    batch: Option<Batch>,
}
impl Lines {
    fn next(&mut self) -> Option<Parcel> {
        if self.now.is_none() {
            self.now = self.wait.pop_front();
            self.stopped = None;
            return self.now.clone();
        }
        None
    }
    fn busy(&self) -> bool {
        self.now.iter().chain(&self.wait).any(|p| p.n.is_none())
    }
}

/// What follows from something.
#[derive(Debug, PartialEq)]
pub enum Go {
    /// Begin with this one.
    Begin(Way, Parcel),
    /// Close the lane with this id.
    Close(String),
    Say(Say),
}

#[derive(Default)]
pub struct Parcels {
    lines: [Lines; 2],
    past: VecDeque<Batch>,
    count: u64,
}

fn good(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Parcels {
    fn of(&mut self, way: Way) -> &mut Lines {
        &mut self.lines[way as usize]
    }
    /// How many more may stand in line.
    pub fn room(&self, way: Way) -> usize {
        LINE_UP.saturating_sub(self.lines[way as usize].wait.len())
    }

    /// The phone has a file for us.
    pub fn offer(&mut self, p: Parcel, at: At) -> Vec<Go> {
        let l = &self.lines[Way::In as usize];
        if l.now.iter().chain(&l.wait).any(|o| o.id == p.id) {
            return Vec::new();
        }
        let why = match () {
            _ if !good(&p.id) => Why::Failed,
            _ if p.size.is_some_and(|s| s > MAX_FILE) => Why::Large,
            _ if self.room(Way::In) == 0 => Why::Busy,
            _ => return self.add(Way::In, p, at),
        };
        vec![Go::Say(Say::No { id: Some(p.id), why })]
    }
    /// Whoever calls has asked for [`Parcels::room`].
    pub fn add(&mut self, way: Way, p: Parcel, at: At) -> Vec<Go> {
        if p.n.is_none() {
            self.count += 1;
            let id = format!("{}-{}-{}", way.word(), at.clock, self.count);
            let l = &mut self.lines[way as usize];
            let old = l.batch.take_if(|b| b.over.is_some() && at.clock.saturating_sub(b.last) > TOGETHER);
            let b = l.batch.get_or_insert_with(|| Batch {
                id,
                way,
                begun: at.clock,
                shown: false,
                over: None,
                last: at.clock,
                lost: Vec::new(),
                name: p.name.clone(),
                count: 0,
                done: 0,
                bytes: 0,
                moved: 0,
                all: Some(0),
                path: None,
                trouble: None,
            });
            if b.over.take().is_some() {
                (b.begun, b.shown) = (at.clock, false);
            }
            match b.lost.iter().position(|id| *id == p.id) {
                Some(i) => {
                    b.lost.remove(i);
                    b.trouble.take_if(|_| b.lost.is_empty());
                }
                None => b.count += 1,
            }
            b.all = b.all.zip(p.size).map(|(a, s)| a.saturating_add(s));
            old.into_iter().for_each(|b| self.put_away(b));
        }
        let l = self.of(way);
        l.wait.push_back(p);
        l.next().map(|p| Go::Begin(way, p)).into_iter().collect()
    }
    fn put_away(&mut self, b: Batch) {
        self.past.push_front(b);
        self.past.truncate(PAST);
    }

    pub fn moved(&mut self, way: Way, id: &str, bytes: u64) {
        let l = self.of(way);
        if l.now.as_ref().is_some_and(|p| p.id == id && p.n.is_none()) {
            l.batch.iter_mut().for_each(|b| b.moved = bytes);
        }
    }
    /// Whether the one with this id is still to be done.
    pub fn wanted(&self, way: Way, id: &str) -> bool {
        let l = &self.lines[way as usize];
        l.stopped.is_none() && l.now.as_ref().is_some_and(|p| p.id == id)
    }

    /// The lane has ended.
    pub fn ended(&mut self, way: Way, id: &str, end: End, at: At) -> Vec<Go> {
        let l = self.of(way);
        let Some(p) = l.now.take_if(|p| p.id == id) else { return Vec::new() };
        let mut out = Vec::new();
        // Whoever stopped it knows better than the lane why it broke.
        let end = match (l.stopped.take(), end) {
            (Some(why), End::Not { .. }) => End::Not { why, known: true },
            (_, end) => end,
        };
        if let End::Not { why, known: false } = end {
            match (way, p.n) {
                (Way::In, _) => out.push(Go::Say(Say::No { id: Some(p.id.clone()), why })),
                (Way::Out, Some(n)) => out.push(Go::Say(Say::Did { n, ok: false, why: Some(why) })),
                (Way::Out, None) => {}
            }
        }
        if let (None, Some(b)) = (p.n, &mut l.batch) {
            match end {
                End::Done(path) => {
                    b.done += 1;
                    b.bytes += b.moved.max(p.size.unwrap_or(0));
                    if b.done == 1 {
                        b.name = p.name;
                    }
                    b.path = Some(path);
                }
                End::Not { why, .. } => {
                    b.lose(p, why);
                }
            }
            b.moved = 0;
        }
        out.extend(self.settle(way, at));
        out
    }
    fn settle(&mut self, way: Way, at: At) -> Option<Go> {
        let l = self.of(way);
        let next = l.next().map(|p| Go::Begin(way, p));
        if !l.busy() {
            if let Some(b) = &mut l.batch {
                b.over = Some(at.clock);
                b.last = at.clock;
            }
        }
        next
    }

    /// The phone does not want one any more, or does not have it any more.
    pub fn withdrawn(&mut self, id: &str, at: At) -> Vec<Go> {
        for way in [Way::In, Way::Out] {
            let l = self.of(way);
            if l.now.as_ref().is_some_and(|p| p.id == id) {
                l.stopped = Some(Why::Stopped);
                return vec![Go::Close(id.into())];
            }
            if let Some(i) = l.wait.iter().position(|p| p.id == id) {
                if let (Some(p), Some(b)) = (l.wait.remove(i), &mut l.batch) {
                    b.lose(p, Why::Stopped);
                }
                return self.settle(way, at).into_iter().collect();
            }
        }
        Vec::new()
    }
    /// The person stops all that is on its way and that the PC shows.
    pub fn stop(&mut self, way: Way, at: At) -> Vec<Go> {
        let l = self.of(way);
        let mut out = Vec::new();
        let gone = |id: &String| Go::Say(Say::Withdraw { id: id.clone() });
        let (keep, drop): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut l.wait).into_iter().partition(|p| p.n.is_some());
        l.wait = keep;
        if let Some(b) = l.batch.as_mut().filter(|b| b.over.is_none()) {
            b.trouble = Some(Why::Stopped);
        }
        if let Some(p) = l.now.as_ref().filter(|p| p.n.is_none()) {
            l.stopped = Some(Why::Stopped);
            out.extend([gone(&p.id), Go::Close(p.id.clone())]);
        }
        if way == Way::In {
            out.extend(drop.iter().map(|p| gone(&p.id)));
        }
        if let Some(b) = &mut l.batch {
            drop.into_iter().for_each(|p| b.lose(p, Why::Stopped));
        }
        if !self.of(way).busy() {
            self.settle(way, at);
        }
        out
    }
    /// The line has ended. What waited is forgotten: the phone offers its files anew, and the person sees what did not go.
    pub fn down(&mut self, at: At) -> Vec<Go> {
        let mut out = Vec::new();
        for l in &mut self.lines {
            for p in l.wait.drain(..).filter(|p| p.n.is_none()) {
                if let Some(b) = &mut l.batch {
                    b.lose(p, Why::Away);
                }
            }
            if let Some(p) = &l.now {
                l.stopped.get_or_insert(Why::Away);
                out.push(Go::Close(p.id.clone()));
            }
        }
        for way in [Way::In, Way::Out] {
            if self.of(way).now.is_none() && self.of(way).batch.as_ref().is_some_and(|b| b.over.is_none()) {
                self.settle(way, at);
            }
        }
        out
    }

    /// What has gone on for a while is shown.
    pub fn tick(&mut self, at: At) {
        for b in self.lines.iter_mut().filter_map(|l| l.batch.as_mut()).filter(|b| b.over.is_none()) {
            b.shown |= b.begun + SOON <= at.clock;
        }
    }
    pub fn due(&self) -> Option<u64> {
        self.lines.iter().filter_map(|l| l.batch.as_ref()).filter(|b| !b.shown && b.over.is_none()).map(|b| b.begun + SOON).min()
    }

    /// What goes on, and what is over, the newest first.
    pub fn batches(&self) -> impl Iterator<Item = (bool, &Batch)> {
        let now = self.lines.iter().filter_map(|l| l.batch.as_ref().map(|b| (l.busy(), b)));
        now.chain(self.past.iter().map(|b| (false, b)))
    }
    pub fn batch(&self, id: &str) -> Option<&Batch> {
        self.batches().map(|(_, b)| b).find(|b| b.id == id)
    }
    /// The person has dismissed what is over.
    pub fn hide(&mut self, id: &str) -> bool {
        for l in &mut self.lines {
            if !l.busy() && l.batch.take_if(|b| b.id == id).is_some() {
                return true;
            }
        }
        let before = self.past.len();
        self.past.retain(|b| b.id != id);
        self.past.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(clock: u64) -> At {
        At { clock, run: clock }
    }
    fn parcel(i: u64, size: Option<u64>) -> Parcel {
        Parcel { id: format!("{i:024x}"), name: format!("{i}.jpg"), size, ..Parcel::default() }
    }
    fn id(i: u64) -> String {
        format!("{i:024x}")
    }
    fn begins(go: &[Go]) -> Option<&str> {
        go.iter().find_map(|g| if let Go::Begin(_, p) = g { Some(p.name.as_str()) } else { None })
    }
    fn done(name: &str) -> End {
        End::Done(PathBuf::from("C:\\d").join(name))
    }

    #[test]
    fn one_after_the_other_and_one_card_for_all() {
        let mut p = Parcels::default();
        assert_eq!(begins(&p.offer(parcel(1, Some(100)), at(0))), Some("1.jpg"));
        assert!(p.offer(parcel(2, Some(300)), at(1)).is_empty() && p.offer(parcel(2, Some(300)), at(1)).is_empty());
        assert_eq!(p.due(), Some(600));
        p.tick(at(600));
        p.moved(Way::In, &id(1), 50);
        let (busy, b) = p.batches().next().unwrap();
        assert_eq!((busy, b.shown, b.count, b.share()), (true, true, 2, Some(0.125)));
        assert_eq!(begins(&p.ended(Way::In, &id(1), done("1.jpg"), at(700))), Some("2.jpg"));
        assert!(p.ended(Way::In, &id(2), done("2 (2).jpg"), at(800)).is_empty());
        // One that comes right after belongs to them. If it takes its time it is shown like the first one, and so is how it ended.
        assert_eq!(begins(&p.offer(parcel(3, None), at(900))), Some("3.jpg"));
        assert_eq!((p.due(), p.batches().next().map(|(busy, b)| (busy, b.shown, b.over))), (Some(1500), Some((true, false, None))));
        p.tick(at(1500));
        assert!(p.batches().next().unwrap().1.shown);
        p.moved(Way::In, &id(3), 7);
        p.ended(Way::In, &id(3), done("3.jpg"), at(2000));
        let first = p.batches().next().unwrap().1.clone();
        assert_eq!((first.over, first.done, first.bytes, first.path), (Some(2000), 3, 407, Some("C:\\d\\3.jpg".into())));
        // Much later it is another one.
        p.offer(parcel(4, None), at(60_000));
        assert_eq!(p.batches().count(), 2);
        assert!(p.hide(&first.id) && !p.hide(&first.id));
    }

    #[test]
    fn strange_offers_are_refused() {
        let mut p = Parcels::default();
        let no = |go: Vec<Go>| if let [Go::Say(Say::No { why, .. })] = go[..] { Some(why) } else { None };
        assert_eq!(no(p.offer(Parcel { id: "../../x".into(), ..Parcel::default() }, at(0))), Some(Why::Failed));
        assert_eq!(no(p.offer(parcel(1, Some(MAX_FILE + 1)), at(0))), Some(Why::Large));
        assert_eq!(p.batches().count(), 0);
        for i in 0..=LINE_UP as u64 {
            assert_eq!(no(p.offer(parcel(i, None), at(0))), None);
        }
        assert_eq!(no(p.offer(parcel(999, None), at(0))), Some(Why::Busy));
    }

    #[test]
    fn stopped_from_either_side_or_by_the_line() {
        let mut p = Parcels::default();
        (1..=3).for_each(|i| drop(p.offer(parcel(i, Some(10)), at(0))));
        // The phone takes back one that waits, and then the one under way, whose lane says so later.
        assert!(p.withdrawn(&id(2), at(1)).is_empty());
        assert_eq!(p.withdrawn(&id(1), at(1)), [Go::Close(id(1))]);
        assert!(!p.wanted(Way::In, &id(1)));
        let go = p.ended(Way::In, &id(1), not(Why::Failed), at(2));
        assert_eq!((begins(&go), go.len()), (Some("3.jpg"), 1), "the phone knows it");
        p.ended(Way::In, &id(3), done("3.jpg"), at(3));
        let b = p.batches().next().unwrap().1;
        assert_eq!((b.done, b.count, b.trouble, b.name.as_str()), (1, 3, Some(Why::Stopped), "3.jpg"));

        // The person stops it here. What the phone has asked for goes on.
        let mut p = Parcels::default();
        (1..=2).for_each(|i| drop(p.add(Way::Out, parcel(i, Some(10)), at(0))));
        p.add(Way::Out, Parcel { n: Some(5), ..parcel(3, None) }, at(0));
        assert_eq!(p.stop(Way::Out, at(0)), [Go::Say(Say::Withdraw { id: id(1) }), Go::Close(id(1))]);
        assert_eq!(begins(&p.ended(Way::Out, &id(1), not(Why::Failed), at(1))), Some("3.jpg"));
        assert!(!p.batches().next().unwrap().0);
        assert_eq!(p.ended(Way::Out, &id(3), not(Why::Gone), at(1)), [Go::Say(Say::Did { n: 5, ok: false, why: Some(Why::Gone) })]);

        let mut p = Parcels::default();
        (1..=2).for_each(|i| drop(p.offer(parcel(i, None), at(0))));
        assert_eq!(p.down(at(5)), [Go::Close(id(1))]);
        assert!(p.ended(Way::In, &id(1), not(Why::Failed), at(6)).is_empty());
        let b = p.batches().next().unwrap();
        assert_eq!((b.0, b.1.trouble, b.1.over), (false, Some(Why::Away), Some(6)));
        // The phone is back at once and offers both again.
        (1..=2).for_each(|i| drop(p.offer(parcel(i, None), at(900))));
        (1..=2).for_each(|i| drop(p.ended(Way::In, &id(i), done("x.jpg"), at(1000))));
        let b = p.batches().next().unwrap().1;
        assert_eq!((b.done, b.count, b.trouble), (2, 2, None));
    }
}
