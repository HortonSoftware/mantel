//! Opening a set, step by step. It is told what windows there are and says what to do; it touches nothing itself and has no clock.
//!
//! First what is open already gets its place. What is missing is started, and its windows are given their places as they come: a window
//! has to stay for a moment first, because it may only be the picture that some programs show while they start. For a few seconds a
//! window is put back if the program places itself. After a minute it is over in any case.
use crate::geom::Screen;
use crate::matching::*;
use crate::set::*;
use crate::tiles::Placed;
use std::collections::HashMap;

/// In milliseconds, like all times here.
pub const LIMIT: u64 = 60_000;
/// Between two starts, so that the computer is not asked for everything at once.
const APART: u64 = 300;
/// So long a new window has to be there before it counts.
const SETTLE: u64 = 700;
/// The same for one without a frame that is not like any that is waited for. Many programs show such a picture while they start.
const BARE: u64 = 12_000;
/// So long a new window may show something else than what it was opened for.
const LOADING: u64 = 5_000;
/// So long a window that has just come is watched, in case it places itself.
const WATCH: u64 = 4_000;
/// The same for one that was there before.
const GLANCE: u64 = 600;
/// Between putting a window into place and looking whether it stayed there.
const AGAIN: u64 = 450;
const TRIES: u32 = 4;
/// If no further window of a program has come for so long, no more will come by themselves. Those that bring theirs back take longer.
const QUIET: u64 = 3_000;
const QUIET_OWN: u64 = 6_000;
/// So long pages wait for the browser that belongs to the set.
const BROWSER: u64 = 12_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No window of it has come.
    Late,
    /// It could not be started: it is not there any more, or Windows refused.
    Failed,
    /// We do not know how to start it.
    Unknown,
    /// It runs as administrator.
    Lofty,
    /// The program opened fewer windows than it had.
    Fewer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Wait,
    Put { window: isize, last: u64, until: u64, tries: u32 },
    Done(Option<isize>),
    Gone(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// The place of the item in the set.
    Start(usize),
    Put(isize, Target),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub orders: Vec<Order>,
    /// When to look again if nothing happens until then.
    pub next: u64,
    pub over: bool,
}

/// Items that are started in the same way.
#[derive(Default)]
struct Group {
    items: Vec<usize>,
    started: u64,
    starts: u32,
    /// When the last window of it came.
    came: Option<u64>,
    /// How many had come before the last start.
    before: usize,
    /// It was started shortly before this opening began, and until then its window may still come.
    hold: u64,
}

pub struct Opening {
    pub set: Set,
    targets: Vec<Option<Target>>,
    phases: Vec<Phase>,
    groups: Vec<Group>,
    begun: u64,
    /// The first time each window was seen. Zero for what was there at the beginning.
    first: HashMap<isize, u64>,
    started: Option<u64>,
    looked: bool,
}

impl Opening {
    pub fn new(set: Set, screens: &[Screen], now: u64) -> Opening {
        let mut groups: Vec<(&What, Group)> = vec![];
        for (i, item) in set.items.iter().enumerate() {
            match groups.iter_mut().find(|g| *g.0 == item.what) {
                Some(g) => g.1.items.push(i),
                None => groups.push((&item.what, Group { items: vec![i], ..Group::default() })),
            }
        }
        let groups = groups.into_iter().map(|g| g.1).collect();
        Opening { targets: targets(&set, screens), phases: vec![Phase::Wait; set.items.len()], groups, begun: now, first: HashMap::new(), started: None, looked: false, set }
    }

    /// The same was started a moment ago, by an opening that was ended. It is not started again before `until`.
    pub fn wait_for(&mut self, what: &What, until: u64) {
        for g in &mut self.groups {
            if self.set.items[g.items[0]].what == *what {
                g.hold = until;
            }
        }
    }
    /// What has been started without a window so far.
    pub fn pending(&self) -> Vec<(What, u64)> {
        let none = |g: &&Group| g.starts > 0 && g.items.iter().any(|i| self.phases[*i] == Phase::Wait);
        self.groups.iter().filter(none).map(|g| (self.set.items[g.items[0]].what.clone(), g.started)).collect()
    }

    /// It could not be started.
    pub fn failed(&mut self, item: usize, why: Why) {
        let what = self.set.items[item].what.clone();
        for (i, p) in self.phases.iter_mut().enumerate() {
            if self.set.items[i].what == what && matches!(p, Phase::Wait | Phase::Done(None)) {
                *p = Phase::Gone(why);
            }
        }
    }
    /// Windows does not let us move it.
    pub fn denied(&mut self, window: isize) {
        for p in &mut self.phases {
            if matches!(p, Phase::Put { window: w, .. } if *w == window) {
                *p = Phase::Gone(Why::Lofty);
            }
        }
    }

    fn claimed(&self, window: isize) -> bool {
        self.phases.iter().any(|p| matches!(p, Phase::Put { window: w, .. } | Phase::Done(Some(w)) if *w == window))
    }

    pub fn step(&mut self, now: u64, seen: &[Seen]) -> Step {
        let mut orders = vec![];
        let old = self.looked;
        for s in seen {
            self.first.entry(s.window).or_insert(if old { now } else { 0 });
        }
        self.looked = true;
        // A window that has gone was not the one, or it is being made anew. That also goes for one that stayed long enough to be done
        // with, if it came because we started it.
        for (i, p) in self.phases.iter_mut().enumerate() {
            let (window, done) = match p {
                Phase::Put { window, .. } => (*window, false),
                Phase::Done(Some(window)) => (*window, true),
                _ => continue,
            };
            let Some(g) = self.groups.iter_mut().find(|g| g.items.contains(&i)) else { continue };
            if seen.iter().any(|s| s.window == window) || (done && (g.starts == 0 || self.first.get(&window) == Some(&0))) {
                continue;
            }
            *p = Phase::Wait;
            g.came = Some(now);
        }
        let mut next = self.begun + LIMIT;
        self.match_up(now, seen, &mut orders, &mut next);
        self.watch(now, seen, &mut orders, &mut next);
        self.start(now, seen, &mut orders, &mut next);
        if now >= self.begun + LIMIT {
            self.end();
        }
        let over = self.phases.iter().all(|p| matches!(p, Phase::Done(_) | Phase::Gone(_)));
        Step { orders, next: next.max(now + 1), over }
    }

    fn match_up(&mut self, now: u64, seen: &[Seen], orders: &mut Vec<Order>, next: &mut u64) {
        let mut free = vec![];
        for (j, s) in seen.iter().enumerate().filter(|(_, s)| !self.claimed(s.window)) {
            let since = self.first[&s.window];
            let like = |i: usize| self.phases[i] == Phase::Wait && self.set.items[i].class == s.class && same_program(&self.set.items[i].program, &s.program);
            let settle = if s.bare && !(0..self.phases.len()).any(like) { BARE } else { SETTLE };
            if since > 0 && now < since + settle {
                *next = (*next).min(since + settle);
                continue;
            }
            if since > 0 && now < since + LOADING {
                *next = (*next).min(since + LOADING);
            }
            free.push((j, s));
        }
        let items: Vec<_> = (0..self.phases.len()).filter(|i| self.phases[*i] == Phase::Wait).map(|i| (i, &self.set.items[i], self.targets[i].map(|t| t.area))).collect();
        let loading = |j: usize| {
            let since = self.first[&seen[j].window];
            since == 0 || now < since + LOADING
        };
        for (i, j) in pairs(&items, &free, &loading) {
            let (s, new) = (&seen[j], self.first[&seen[j].window] > 0);
            self.phases[i] = match self.targets[i] {
                None => Phase::Done(Some(s.window)),
                Some(t) if t.met(s) && !new => Phase::Done(Some(s.window)),
                Some(_) if s.lofty => Phase::Gone(Why::Lofty),
                Some(t) => {
                    if !t.met(s) {
                        orders.push(Order::Put(s.window, t));
                    }
                    Phase::Put { window: s.window, last: now, until: now + if new { WATCH } else { GLANCE }, tries: 1 }
                }
            };
            if let Some(g) = self.groups.iter_mut().find(|g| g.items.contains(&i)) {
                g.came = Some(now);
            }
        }
    }

    fn watch(&mut self, now: u64, seen: &[Seen], orders: &mut Vec<Order>, next: &mut u64) {
        for (i, p) in self.phases.iter_mut().enumerate() {
            let Phase::Put { window, last, until, tries } = p else { continue };
            let (Some(s), Some(t)) = (seen.iter().find(|s| s.window == *window), self.targets[i]) else { continue };
            let there = t.met(s) || t.stubborn(s);
            // Whoever takes it in the hand decides.
            if s.held || (there && now >= *until) || (!there && *tries >= TRIES && now >= *last + AGAIN) {
                *p = Phase::Done(Some(*window));
                continue;
            }
            if !there && now >= *last + AGAIN {
                orders.push(Order::Put(*window, t));
                (*last, *tries, *until) = (now, *tries + 1, (*until).max(now + GLANCE));
            }
            *next = (*next).min(if there { *until } else { *last + AGAIN });
        }
    }

    fn start(&mut self, now: u64, seen: &[Seen], orders: &mut Vec<Order>, next: &mut u64) {
        let browsing = (0..self.phases.len()).any(|i| self.phases[i] == Phase::Wait && self.set.items[i].kind() == Kind::Browser);
        for g in 0..self.groups.len() {
            let missing: Vec<usize> = self.groups[g].items.iter().copied().filter(|i| self.phases[*i] == Phase::Wait).collect();
            if missing.is_empty() {
                continue;
            }
            // Another start brings another window like the first. One of another kind, such as a dialog, only the program itself opens.
            let class = |i: usize| self.set.items[i].class.split('[').next().unwrap_or_default();
            let here: Vec<&str> = self.groups[g].items.iter().filter(|i| !missing.contains(i)).map(|i| class(*i)).collect();
            let like = missing.iter().copied().find(|i| here.is_empty() || here.contains(&class(*i)));
            let first = like.unwrap_or(missing[0]);
            let item = &self.set.items[first];
            let gone = |all: &mut Vec<Phase>, why| missing.iter().for_each(|i| all[*i] = Phase::Gone(why));
            let web = matches!(item.what, What::Web { .. });
            let group = &self.groups[g];
            let have = group.items.len() - missing.len();
            if group.starts == 0 {
                if !item.can_start() {
                    let why = if item.lofty { Why::Lofty } else { Why::Unknown };
                    gone(&mut self.phases, why);
                    continue;
                }
                if like.is_none() {
                    gone(&mut self.phases, Why::Fewer);
                    continue;
                }
                // It is running and has fewer windows than then. Another start would only bring an empty one.
                if matches!(item.kind(), Kind::Browser | Kind::Restores) && item.wants().is_none() {
                    // Another item may just have started it. Then it is given the time to bring back the rest.
                    let started = self.groups.iter().filter(|o| o.starts > 0 && running(item, &owner(&self.set.items[o.items[0]]))).map(|o| o.started).max();
                    let newest = seen.iter().filter(|s| running(item, &s.program)).map(|s| self.first[&s.window]).max();
                    match (started, newest) {
                        (None, None) => {}
                        (Some(_), None) => continue,
                        (Some(a), Some(b)) if now < a.max(b) + QUIET_OWN => {
                            *next = (*next).min(a.max(b) + QUIET_OWN);
                            continue;
                        }
                        _ => {
                            gone(&mut self.phases, Why::Fewer);
                            continue;
                        }
                    }
                }
                if now < group.hold {
                    *next = (*next).min(group.hold);
                    continue;
                }
                if web && browsing && now < self.begun + BROWSER {
                    *next = (*next).min(self.begun + BROWSER);
                    continue;
                }
            } else {
                let again = matches!(item.kind(), Kind::Plain | Kind::Terminal);
                let quiet = group.came.unwrap_or(0).max(group.started) + if again { QUIET } else { QUIET_OWN };
                // The first window may take long. After that the others come soon, or not at all.
                let some = have > group.before;
                if !some && group.starts == 1 {
                    continue;
                }
                if now < quiet {
                    *next = (*next).min(quiet);
                    continue;
                }
                if !some || !again || like.is_none() {
                    gone(&mut self.phases, Why::Fewer);
                    continue;
                }
            }
            if self.started.is_some_and(|t| now < t + APART) {
                *next = (*next).min(self.started.unwrap_or(0) + APART);
                continue;
            }
            self.started = Some(now);
            let group = &mut self.groups[g];
            (group.started, group.starts, group.before) = (now, group.starts + 1, have);
            orders.push(Order::Start(first));
            // What has no place is only opened. Whether its window shows it cannot always be told, so nobody waits for it, except pages
            // for their browser.
            if web || (self.targets[first].is_none() && self.set.items[first].kind() != Kind::Browser) {
                self.phases[first] = Phase::Done(None);
            }
            *next = (*next).min(now + APART);
        }
    }

    /// Whoever has not come by now is not waited for.
    pub fn end(&mut self) {
        for p in &mut self.phases {
            match *p {
                Phase::Wait => *p = Phase::Gone(Why::Late),
                Phase::Put { window, .. } => *p = Phase::Done(Some(window)),
                _ => {}
            }
        }
    }

    /// From 0 to 1.
    pub fn share(&self) -> f64 {
        let done = self.phases.iter().filter(|p| !matches!(p, Phase::Wait)).count();
        done as f64 / self.phases.len().max(1) as f64
    }
    /// The windows that are in their places and can be seen, the front one first.
    pub fn shown(&self) -> Vec<isize> {
        (0..self.phases.len()).filter(|i| self.targets[*i].is_some_and(|t| !t.hidden)).filter_map(|i| if let Phase::Done(w) = self.phases[i] { w } else { None }).collect()
    }
    /// The items that have a window, with it.
    pub fn windows(&self) -> Vec<Placed> {
        let one = |(i, p): (usize, &Phase)| {
            let (item, Phase::Done(Some(window))) = (&self.set.items[i], *p) else { return None };
            let place = item.place?;
            Some(Placed { tile: item.tile, window, screen: place.screen, hidden: place.hidden })
        };
        self.phases.iter().enumerate().filter_map(one).collect()
    }
    pub fn gone(&self) -> Vec<(&Item, Why)> {
        self.phases.iter().enumerate().filter_map(|(i, p)| if let Phase::Gone(w) = p { Some((&self.set.items[i], *w)) } else { None }).collect()
    }
}

/// The program of an item, also of one that was added by hand.
fn owner(i: &Item) -> Program {
    match &i.what {
        What::Program { path, .. } if i.program == Program::default() => Program { path: path.clone(), ..Program::default() },
        _ => i.program.clone(),
    }
}
/// Whether this is the program of the item. Each profile of a browser is one of its own.
fn running(i: &Item, p: &Program) -> bool {
    let own = owner(i);
    let profile = matches!(&i.what, What::Program { args, .. } if args.iter().any(|a| a.starts_with("--profile-directory=")));
    same_program(&own, p) && !(profile && own.group.is_some() && p.group.is_some() && own.group != p.group)
}

/// What is said once it is over, or nothing if all went well.
pub fn words(gone: &[(&Item, Why)]) -> Option<String> {
    let names = |of: &dyn Fn(Why) -> bool| {
        let mut all: Vec<&str> = vec![];
        for (i, _) in gone.iter().filter(|g| of(g.1)) {
            if !all.contains(&i.name.as_str()) {
                all.push(&i.name);
            }
        }
        let more = all.len().saturating_sub(4);
        all.truncate(4);
        (!all.is_empty()).then(|| if more > 0 { format!("{} and {more} more", all.join(", ")) } else { all.join(", ") })
    };
    let mut out = vec![];
    out.extend(names(&|w| matches!(w, Why::Late | Why::Failed)).map(|n| format!("Did not come: {n}.")));
    out.extend(names(&|w| w == Why::Fewer).map(|n| format!("Fewer windows than before: {n}.")));
    out.extend(names(&|w| w == Why::Unknown).map(|n| format!("Has to be started by hand: {n}.")));
    out.extend(names(&|w| w == Why::Lofty).map(|n| format!("Runs as administrator: {n}.")));
    (!out.is_empty()).then(|| out.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::tests::three;
    use crate::geom::{area, Area};
    use crate::matching::tests::{item, seen, set};

    /// A made-up desktop. A window comes some time after a start, and each program does as `make` says.
    struct Lab {
        now: u64,
        o: Opening,
        windows: Vec<Seen>,
        /// What comes when, and which window goes when.
        coming: Vec<(u64, Seen)>,
        going: Vec<(u64, isize)>,
        starts: Vec<(u64, usize)>,
        puts: Vec<(isize, Area)>,
    }
    impl Lab {
        fn new(items: Vec<Item>, windows: Vec<Seen>) -> Lab {
            let o = Opening::new(set(items), &three(), 1000);
            Lab { now: 1000, o, windows, coming: vec![], going: vec![], starts: vec![], puts: vec![] }
        }
        /// Until it is over. Returns when that was, from the beginning.
        fn run(&mut self, make: impl Fn(&mut Lab, usize, u64)) -> u64 {
            loop {
                for _ in 0..50 {
                    let s = self.o.step(self.now, &self.windows);
                    for o in s.orders {
                        match o {
                            Order::Start(i) => {
                                self.starts.push((self.now, i));
                                let n = self.now;
                                make(self, i, n);
                            }
                            Order::Put(w, t) => {
                                self.puts.push((w, t.area));
                                let s = self.windows.iter_mut().find(|s| s.window == w).expect("only what is there is moved");
                                (s.area, s.state, s.hidden) = (t.area, t.state, t.hidden);
                            }
                        }
                    }
                    if s.over {
                        return self.now - 1000;
                    }
                    assert!(s.next > self.now && s.next <= 1000 + LIMIT + 1);
                    // The next thing that happens, or when it wants to look again.
                    let at = self.coming.iter().map(|c| c.0).chain(self.going.iter().map(|g| g.0)).chain([s.next]).min().unwrap().max(self.now + 1);
                    self.now = at;
                    let (come, later) = std::mem::take(&mut self.coming).into_iter().partition(|c| c.0 <= at);
                    self.coming = later;
                    // One with a handle that is there already is the same window, which has changed.
                    for (_, c) in Vec::<(u64, Seen)>::from_iter(come) {
                        self.windows.retain(|w| w.window != c.window);
                        self.windows.push(c);
                    }
                    let gone: Vec<isize> = self.going.iter().filter(|g| g.0 <= at).map(|g| g.1).collect();
                    self.going.retain(|g| g.0 > at);
                    self.windows.retain(|w| !gone.contains(&w.window));
                }
            }
        }
        fn at(&self, w: isize) -> Area {
            self.windows.iter().find(|s| s.window == w).unwrap().area
        }
        fn why(&self) -> Vec<Why> {
            self.o.gone().iter().map(|g| g.1).collect()
        }
    }
    const L: Area = area(0, 100, 900, 600);
    const R: Area = area(1000, 100, 900, 600);

    #[test]
    fn what_is_there_is_used_and_only_the_rest_is_started() {
        let mut l = Lab::new(vec![item("a.exe", "A", L), item("b.exe", "B", R)], vec![seen(1, "a.exe", "A"), seen(9, "z.exe", "Z")]);
        let t = l.run(|l, i, now| {
            assert_eq!(i, 1);
            l.coming.push((now + 2000, seen(2, "b.exe", "B")));
        });
        assert_eq!((l.starts.len(), l.at(1), l.at(2), l.at(9)), (1, L, R, area(100, 100, 800, 600)));
        assert!(t < 10_000 && l.o.gone().is_empty() && words(&l.o.gone()).is_none());
        assert_eq!(l.o.shown(), [1, 2]);
        // A second time there is nothing to do, and nothing is touched.
        let mut l = Lab::new(l.o.set.items.clone(), l.windows.clone());
        assert_eq!((l.run(|_, _, _| panic!()), l.puts.len()), (0, 0));
    }
    #[test]
    fn the_picture_while_it_starts_is_not_the_window() {
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        l.run(|l, _, now| {
            // One that is shown only for a moment, and one that is there long enough to be taken for the window.
            l.coming.extend([(now + 100, seen(1, "a.exe", "Loading")), (now + 900, seen(2, "a.exe", "Signing in")), (now + 4000, seen(3, "a.exe", "A"))]);
            l.going.extend([(now + 600, 1), (now + 3500, 2)]);
        });
        assert!(l.puts.iter().all(|p| p.0 != 1), "it is not even touched");
        assert_eq!((l.at(3), l.starts.len(), l.why()), (L, 1, vec![]));
    }
    #[test]
    fn a_long_picture_while_it_starts_does_not_end_it() {
        // Without a frame and unlike the window: not touched at all.
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        l.run(|l, _, now| {
            l.coming.extend([(now + 100, Seen { bare: true, class: "Picture".into(), ..seen(1, "a.exe", "Loading") }), (now + 9000, seen(2, "a.exe", "A"))]);
            l.going.push((now + 9000, 1));
        });
        assert_eq!((l.puts.iter().filter(|p| p.0 == 1).count(), l.at(2), l.why()), (0, L, vec![]));
        // One that looks like a window, and goes after it was done with. Something else is still being waited for.
        let mut l = Lab::new(vec![item("a.exe", "A", L), item("b.exe", "B", R)], vec![]);
        l.run(|l, i, now| match i {
            0 => {
                l.coming.extend([(now + 100, seen(1, "a.exe", "Signing in")), (now + 9000, seen(2, "a.exe", "A"))]);
                l.going.push((now + 8000, 1));
            }
            _ => l.coming.push((now + 9000, seen(3, "b.exe", "B"))),
        });
        assert_eq!((l.at(2), l.starts.len(), l.why()), (L, 2, vec![]));
    }
    #[test]
    fn a_dialog_does_not_start_its_program_a_second_time() {
        let both = || vec![item("a.exe", "A", L), Item { class: "Dialog".into(), ..item("a.exe", "Find", R) }];
        let mut l = Lab::new(both(), vec![]);
        l.run(|l, _, now| l.coming.push((now + 300, seen(1, "a.exe", "A"))));
        assert_eq!((l.starts.len(), l.at(1), l.why()), (1, L, vec![Why::Fewer]));
        let mut l = Lab::new(both(), vec![seen(1, "a.exe", "A")]);
        l.run(|_, _, _| panic!("it is there"));
        assert_eq!(l.why(), [Why::Fewer]);
    }
    #[test]
    fn an_editor_that_was_started_with_a_project_brings_the_rest_itself() {
        let mut p = item("code.exe", "a - Harbour - Code", L);
        p.what = What::Program { path: "code.exe".into(), args: vec![r"C:\Work\Harbour".into()], folder: None };
        let mut l = Lab::new(vec![p, item("code.exe", "b - Boat - Code", R)], vec![]);
        l.run(|l, i, now| {
            assert_eq!(i, 0);
            l.coming.extend([(now + 2000, seen(1, "code.exe", "a - Harbour - Code")), (now + 4000, seen(2, "code.exe", "b - Boat - Code"))]);
        });
        assert_eq!((l.starts.len(), l.at(1), l.at(2), l.why()), (1, L, R, vec![]));
        // Another profile of a browser is not there because the first one is.
        let of = |n: &str, a| {
            let mut i = item("chrome.exe", n, a);
            i.what = What::Program { path: "chrome.exe".into(), args: vec![format!("--profile-directory={n}")], folder: None };
            i.program.group = Some(format!("Chrome.{n}"));
            i
        };
        let window = |w, n: &str| Seen { program: of(n, L).program, ..seen(w, "chrome.exe", n) };
        let mut l = Lab::new(vec![of("One", L), of("Two", R)], vec![window(1, "One")]);
        l.run(|l, _, now| l.coming.push((now + 500, window(2, "Two"))));
        assert_eq!((l.starts.len(), l.at(2), l.why()), (1, R, vec![]));
    }
    #[test]
    fn what_has_no_place_is_opened_and_not_waited_for() {
        let mut file = item("", "", L);
        (file.name, file.what, file.program, file.place, file.hand) = ("Song.mp3".into(), What::File { path: r"C:\Work\Song.mp3".into() }, Program::default(), None, true);
        let mut l = Lab::new(vec![file.clone()], vec![]);
        // The player does not say what it plays.
        let t = l.run(|l, _, now| l.coming.push((now + 500, seen(1, "play.exe", "Player"))));
        assert!(t < 1000 && l.starts.len() == 1 && l.why().is_empty());
        let mut o = Opening::new(set(vec![file]), &three(), 0);
        assert_eq!(o.step(1, &[]).orders, [Order::Start(0)]);
        o.failed(0, Why::Failed);
        assert_eq!(o.gone().len(), 1, "but if it is not there any more, that is said");
    }
    #[test]
    fn one_that_places_itself_is_put_back_but_not_for_ever() {
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        l.run(|l, _, now| {
            l.coming.push((now + 500, seen(1, "a.exe", "A")));
            l.coming.push((now + 2500, seen(1, "a.exe", "A")));
        });
        assert_eq!((l.at(1), l.puts.len()), (L, 2));
        // This one does so all the time.
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        let t = l.run(|l, _, now| l.coming.extend((0..200).map(|n| (now + 500 + n * 100, seen(1, "a.exe", "A")))));
        assert!(l.puts.len() == TRIES as usize && t < 10_000);
        // And this one is in the hand of the person.
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        l.run(|l, _, now| l.coming.extend([(now + 500, seen(1, "a.exe", "A")), (now + 1500, Seen { held: true, ..seen(1, "a.exe", "A") })]));
        assert_eq!(l.puts.len(), 1);
    }
    #[test]
    fn a_window_that_is_never_small_enough_is_left_alone() {
        let mut l = Lab::new(vec![item("a.exe", "A", L)], vec![]);
        let wide = Seen { area: area(L.x, L.y, 1400, 900), ..seen(1, "a.exe", "A") };
        l.run(|l, _, now| l.coming.extend((0..90).map(|n| (now + 500 + n * 50, wide.clone()))));
        assert!(l.puts.len() <= 1);
    }
    #[test]
    fn a_program_with_several_windows_is_started_as_often_as_it_takes() {
        let three = || vec![item("a.exe", "A", L), item("a.exe", "A", R), item("a.exe", "A", area(-1900, 100, 900, 600))];
        let mut l = Lab::new(three(), vec![]);
        l.run(|l, _, now| {
            let n = l.starts.len() as isize;
            l.coming.push((now + 300, seen(n, "a.exe", "A")));
        });
        assert_eq!((l.starts.len(), l.why()), (3, vec![]));
        // It brings all back by itself, one after the other.
        let mut l = Lab::new(three(), vec![]);
        l.run(|l, _, now| l.coming.extend((1..4).map(|n| (now + n * 2000, seen(n as isize, "a.exe", "A")))));
        assert_eq!((l.starts.len(), l.why()), (1, vec![]));
        // There is only ever one of it.
        let mut l = Lab::new(three(), vec![]);
        l.run(|l, _, now| l.coming.push((now + 300, seen(1, "a.exe", "A"))));
        assert_eq!((l.starts.len(), l.why()), (2, vec![Why::Fewer; 2]));
        assert_eq!(words(&l.o.gone()).as_deref(), Some("Fewer windows than before: a."));
    }
    #[test]
    fn browsers_are_started_once_and_not_at_all_if_they_run() {
        let two = || vec![item("chrome.exe", "Boats", L), item("chrome.exe", "Tides", R)];
        let mut l = Lab::new(two(), vec![]);
        l.run(|l, _, now| l.coming.push((now + 300, seen(1, "chrome.exe", "New tab"))));
        assert_eq!((l.starts.len(), l.why()), (1, vec![Why::Fewer]));
        let mut l = Lab::new(two(), vec![seen(1, "chrome.exe", "Tides")]);
        l.run(|_, _, _| panic!("not a second time"));
        assert_eq!((l.at(1), l.why()), (R, vec![Why::Fewer]));
        // It takes its time with the second window.
        let mut l = Lab::new(two(), vec![]);
        l.run(|l, _, now| l.coming.extend([(now + 300, seen(1, "chrome.exe", "Tides")), (now + 4800, seen(2, "chrome.exe", "Boats"))]));
        assert_eq!((l.starts.len(), l.at(1), l.at(2)), (1, R, L));
    }
    #[test]
    fn pages_wait_for_the_browser_of_the_set() {
        let mut page = item("", "", L);
        (page.what, page.program, page.place, page.hand) = (What::Web { address: "https://example.com".into() }, Program::default(), None, true);
        let mut l = Lab::new(vec![page.clone(), item("chrome.exe", "Boats", L)], vec![]);
        l.run(|l, i, now| {
            if i == 1 {
                l.coming.push((now + 3000, seen(1, "chrome.exe", "Boats")));
            }
        });
        assert_eq!(l.starts.iter().map(|s| s.1).collect::<Vec<_>>(), [1, 0]);
        assert!(l.starts[1].0 > l.starts[0].0 + 3000);
        let mut l = Lab::new(vec![page], vec![]);
        assert_eq!((l.run(|_, _, _| {}), l.starts.len()), (0, 1), "alone it does not");
    }
    #[test]
    fn it_ends_even_if_nothing_comes() {
        let mut host = item("java.exe", "Boat", L);
        let lofty = Item { lofty: true, ..item("disk.exe", "Disk", L) };
        host.name = "Boat".into();
        let mut l = Lab::new(vec![item("a.exe", "A", L), host, lofty.clone(), item("c.exe", "C", L)], vec![Seen { lofty: true, ..seen(7, "c.exe", "C") }]);
        assert_eq!(l.run(|_, i, _| assert_eq!(i, 0)), LIMIT);
        assert_eq!(l.why(), [Why::Late, Why::Unknown, Why::Lofty, Why::Lofty]);
        assert!(l.puts.is_empty());
        assert_eq!(words(&l.o.gone()).as_deref(), Some("Did not come: a. Has to be started by hand: Boat. Runs as administrator: disk, c."));
        let mut o = Opening::new(set(vec![item("a.exe", "A", L)]), &three(), 0);
        assert_eq!(o.step(1, &[]).orders, [Order::Start(0)]);
        o.failed(0, Why::Failed);
        assert!(o.step(2, &[]).over && o.share() == 1.0);
        assert!(Opening::new(set(vec![]), &three(), 0).step(1, &[]).over);
    }
    #[test]
    fn a_project_does_not_take_the_window_of_another_one() {
        let mut p = item("code.exe", "", L);
        p.what = What::Program { path: "code.exe".into(), args: vec![r"C:\Work\Harbour".into()], folder: None };
        let mut l = Lab::new(vec![p], vec![seen(1, "code.exe", "a - Boat - Code")]);
        l.run(|l, _, now| l.coming.extend([(now + 300, seen(2, "code.exe", "Code")), (now + 2000, seen(2, "code.exe", "a - Harbour - Code"))]));
        assert_eq!((l.at(1), l.at(2), l.starts.len()), (area(100, 100, 800, 600), L, 1));
    }
}
