//! What is decided: which window is where, and what has to be done so that it gets there. It knows the desktop only as a [`View`], and
//! answers with [`Step`]s. Nothing in here talks to Windows, and it never reads a clock.
use crate::geom::{gesture, neighbour, Gesture, Rect, Way};
use crate::kind::Kind;
use crate::layout::{path, Layout, Room, Sizes};
use crate::scene::{Arrival, On, Out, Role, Scene, Spot};
use crate::tree::Tree;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The handle of a window.
pub type Id = isize;

/// So long a program has to go where it was asked to, in milliseconds.
pub const PATIENCE: u64 = 400;
/// After this it is a new matter, and not the same one that is tried again.
const CALM: u64 = 5_000;
const TRIES: u32 = 3;
/// How much wider or higher one press makes a window, of the screen.
const STEP: f32 = 0.04;
/// A window that somebody has put elsewhere is left there. So long it may still turn out that it was Windows, because a screen has gone.
const ASTRAY: u64 = 700;
/// After this, what Windows does to a window is not the end of what we have done.
const DONE: u64 = 1_000;
/// A window in hand gets no further before we hear of it, in pixels, unless the PC is busy.
const LATE: i32 = 40;
/// So quickly only a program puts one window in the place of another.
const SWAP: u64 = 400;
/// So near to its left or right edge a drop goes beside a window, before scaling, and never over more than a quarter of the width.
const BESIDE: f32 = 240.0;
/// The same for the upper edge and a quarter of the height, and for the lower edge and a third of it. A window hangs from the pointer by
/// its title, so below there has to be more room than above.
const ABOVE: f32 = 120.0;
const BELOW: f32 = 320.0;
/// Where an arranged window is dropped so that it floats, and how far that is above the lower edge, before scaling.
const OUT: (f32, f32, f32) = (220.0, 48.0, 24.0);
/// The same for the sides of a screen, where a drop goes beside all that is there.
const RIM: f32 = 32.0;
/// So far over the border to another zone the last one still counts, or a hand that shakes would make the preview flicker.
const FIRM: f32 = 12.0;
/// A window that opens smaller than this floats, before scaling. The same is comfortable enough for one that is arranged.
const SMALL: (i32, i32) = (480, 320);
/// So long a new window waits for the name of its program. An app of the Store comes into its frame a little later.
const NAMELESS: u64 = 700;
/// So much is remembered of what the person does with programs.
const HABITS: usize = 200;
/// Two windows of a program are of one sort if one is not larger than the other by more than this. A page to sign in is not the browser.
const SORT: f64 = 2.0;
/// A window that floated, was dropped into a place and does not stay there for so long was not meant to be there.
const TRIAL: u64 = 10_000;
/// How far a window without room lies from the one before it, before scaling. That is about the height of a title.
const CASCADE: f32 = 32.0;
/// So many windows are shown on their way to their places at once.
const ARRIVALS: usize = 4;
/// Nobody may hold everything still for longer, in seconds.
pub const LONGEST_HOLD: u64 = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Stays the same when the screen is taken away and comes back.
    pub key: String,
    /// What Windows calls it now, such as DISPLAY1.
    pub name: String,
    pub area: Rect,
    /// Without what the bar takes.
    pub work: Rect,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Normal,
    Large,
    /// Over everything. It is never touched, and nor is anything else on its screen meanwhile.
    Full,
    /// Minimised or hidden.
    Away,
}

/// How a window was before we had anything to do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// With its invisible borders. Of a maximised one: what it goes back to.
    pub outer: Rect,
    pub large: bool,
}

#[derive(Clone, Debug)]
pub struct Seen {
    pub id: Id,
    pub pid: u32,
    pub kind: Kind,
    pub shape: Shape,
    /// Not on another virtual desktop.
    pub here: bool,
    /// Which of the screens.
    pub screen: usize,
    /// What one sees of it.
    pub place: Rect,
    /// Windows has put it beside others: by its keys, at an edge of the screen, or with the button for that.
    pub snapped: bool,
    /// The least size it says it has, on its present screen.
    pub least: (i32, i32),
    /// It has not yet done what it was asked, because its program does not answer.
    pub busy: bool,
    pub before: Before,
}

/// What a window belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// As it stands on the list of the person. Empty: it is not known, or not yet.
    pub name: String,
    /// Such a window is better not arranged by itself.
    pub shy: bool,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub screens: Vec<Screen>,
    /// The ones in front first.
    pub seen: Vec<Seen>,
    /// Of those that are seen.
    pub programs: HashMap<Id, Program>,
    /// Whoever has the keyboard.
    pub active: Option<Id>,
    pub pointer: (i32, i32),
    /// Held down.
    pub shift: bool,
}

/// A window that the person is dragging, as it is just now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    pub place: Rect,
    pub large: bool,
    pub pointer: (i32, i32),
    /// Held down: the other way round.
    pub shift: bool,
}
/// What comes of it if it is let go of here.
#[derive(Clone, Debug, PartialEq)]
enum Land {
    /// It was only clicked on, or is back where it was.
    Nothing,
    /// How far each edge was dragged.
    Sized([i32; 4]),
    /// The same with one that floats.
    Pulled,
    /// It lies there, and nobody arranges it. True: it was arranged, and the person wants it to float from now on.
    Lies(bool),
    /// It floats in the middle of this screen, as large as it was before it was arranged. `place`: what one sees of it then.
    Out { key: String, outer: Rect, place: Rect },
    /// It is arranged on this screen, which is like this then.
    Takes { key: String, plan: Plan },
    /// It changes places with this one of another screen.
    Swaps { with: Id },
}
/// How a screen is arranged. `made` is there with [`Layout::Hand`] only.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    layout: Layout,
    sizes: Sizes,
    order: Vec<Id>,
    made: Option<Tree>,
}
/// Where the pointer is. Without a window it is at that side of the whole screen, without a side in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Zone {
    by: Option<Id>,
    side: Option<Way>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// So that one sees it just there. One that is maximised or snapped is not any more.
    Place(Id, Rect),
    Back(Id, Before),
    /// As round as the person wants windows to be, or as it was by itself.
    Round(Id, bool),
    Focus(Id),
    Large(Id),
    Small(Id),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    on: bool,
    #[serde(default)]
    layout: String,
    #[serde(default)]
    sizes: Sizes,
    /// Survives a crash of ours, because the windows do.
    #[serde(default)]
    order: Vec<Id>,
    /// Stays while another layout is chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<Made>,
}
/// What the person has put together by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Made {
    tree: Tree,
    /// The screen was higher than wide. If it is turned, so is this.
    #[serde(default)]
    tall: bool,
    /// The layout that it was before, and is again once nothing is left of this.
    #[serde(default)]
    from: String,
}
impl Kept {
    /// Without the windows for which this is not so.
    fn thin(&mut self, stays: &dyn Fn(Id) -> bool) {
        if let Some(m) = &mut self.made {
            match m.tree.clone().keep(stays).filter(|t| t.ids().len() > 1) {
                Some(t) => m.tree = t,
                None => {
                    if self.layout == Layout::Hand.id() {
                        self.layout = std::mem::take(&mut m.from);
                    }
                    self.made = None;
                }
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct KeptWindow {
    id: Id,
    pid: u32,
    before: Before,
    /// Of the screen that it was on then. 0: it is not known.
    #[serde(default)]
    scale: f32,
}
/// One that could take part where windows are arranged. So one that was opened while we were away can be told from the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct KeptKnown {
    id: Id,
    pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floats: Option<bool>,
    /// It was not to be seen yet, so nobody has decided whether it joins. An older version does not know this, and lets it float.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    waits: bool,
    #[serde(default)]
    size: (i32, i32),
}
/// What the person did last with a window of this program and of this sort, which is so for the next one too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Habit {
    program: String,
    floats: bool,
    /// When it was seen first, before scaling.
    #[serde(default)]
    size: (i32, i32),
    /// Such a window is better not arranged by itself, and the person did it all the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shy: bool,
}
impl Habit {
    /// How many times larger than its window this one is. 1: just as large, or nobody knows.
    fn times(&self, size: (i32, i32)) -> f64 {
        let area = |s: (i32, i32)| f64::from(s.0.max(1)) * f64::from(s.1.max(1));
        if self.size == (0, 0) {
            1.0
        } else {
            area(size) / area(self.size)
        }
    }
    /// The same whichever of the two is the larger one.
    fn far(&self, size: (i32, i32)) -> f64 {
        let k = self.times(size);
        k.max(1.0 / k)
    }
    /// Whether it says something about such a window. That a small one floats does not mean the large ones, and that a large one is
    /// arranged does not mean the small ones.
    fn counts(&self, size: (i32, i32), shy: bool) -> bool {
        let small = |s: (i32, i32)| s.0 < SMALL.0 || s.1 < SMALL.1;
        if self.floats {
            self.times(size) <= SORT
        } else {
            self.size == (0, 0) || (self.shy || !shy) && (small(self.size) || !small(size))
        }
    }
}
/// A window that floated was dropped into a place: when, its program, and what was known of that before.
struct Trial {
    at: u64,
    program: String,
    was: Vec<Habit>,
}
/// What is written down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    screens: BTreeMap<String, Kept>,
    #[serde(default)]
    windows: Vec<KeptWindow>,
    #[serde(default)]
    known: Vec<KeptKnown>,
    /// The oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    habits: Vec<Habit>,
}

/// One that may join by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// It has just been opened.
    New,
    /// It was there already.
    There,
}
struct Win {
    pid: u32,
    home: String,
    /// Its screen is gone. It is on this one until it is back.
    guest: Option<String>,
    /// While it is a guest where nobody arranges anything it has this already, and still keeps it for its return.
    before: Option<Before>,
    /// Of the screen that it was on then. 0: it is not known.
    scale: f32,
    asked: Option<Rect>,
    asked_at: u64,
    tries: u32,
    /// It was maximised when it was asked, and that was not yet undone. Otherwise it is the person who has made it large.
    was_large: bool,
    /// It does not go there. That is how it is until it should go somewhere else.
    wont: Option<Rect>,
    /// What it turned out to need, and at which scale.
    learnt: (i32, i32, f32),
    /// What is so for this very window. None: what goes without saying.
    floats: Option<bool>,
    /// Whether it joins by itself is decided once it is to be seen where windows are arranged. Until then it floats.
    waits: Option<Wait>,
    /// It is new, and somebody may want to see where it goes.
    arrives: bool,
    /// When it was seen first.
    since: u64,
    /// How large it was when it was seen first, before scaling. Dropped with Shift it stays as large as its place, and is of the same sort.
    size: (i32, i32),
    /// It has joined before anybody knew its program.
    nameless: bool,
    trial: Option<Trial>,
    /// It could take part, and its program is on the list.
    able: bool,
    listed: bool,
    /// It was seen in its place since it was asked. If it is elsewhere after that, somebody has put it there.
    arrived: bool,
    /// Since when it is elsewhere, although it had arrived.
    astray: Option<u64>,
    /// When it was last sent back although somebody had moved it.
    sent_back: Option<u64>,
    /// It was asked to go somewhere and was not yet seen there. As long as that may still come, where it is says nothing.
    due: bool,
    /// Windows had it beside others already when it was asked, and it was not seen without that since.
    was_snapped: bool,
    /// It should be arranged, and there is no room for it. So it floats for now.
    crowded: bool,
    /// Somebody else has said that it belongs in here. If it is maximised, it stays so and only gets its place.
    named: bool,
    /// The one it changed places with last.
    partner: Option<Id>,
    /// Windows that were to be seen together have the same number here, so each virtual desktop has its own. 0: it was not seen yet.
    desk: u64,
}
impl Win {
    fn new(pid: u32, home: String) -> Win {
        Win {
            pid,
            home,
            guest: None,
            before: None,
            scale: 0.0,
            asked: None,
            asked_at: 0,
            tries: 0,
            was_large: false,
            wont: None,
            learnt: (0, 0, 1.0),
            floats: None,
            waits: None,
            arrives: false,
            since: 0,
            size: (0, 0),
            nameless: false,
            trial: None,
            able: false,
            listed: false,
            arrived: false,
            astray: None,
            sent_back: None,
            due: false,
            was_snapped: false,
            crowded: false,
            named: false,
            partner: None,
            desk: 0,
        }
    }
    /// It is asked again as if for the first time.
    fn anew(&mut self, now: u64) {
        (self.asked_at, self.tries, self.wont, self.arrived, self.astray) = (now, 0, None, false, None);
        // Somebody has done something with it, and that counts.
        self.nameless = false;
    }
    /// It is not arranged any more. True if it was.
    fn free(&mut self) -> bool {
        self.anew(0);
        (self.before, self.due) = (None, false);
        self.asked.take().is_some()
    }
    fn spot(&self) -> &str {
        self.guest.as_deref().unwrap_or(&self.home)
    }
}

/// How the person wants it, from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wants {
    /// Before scaling.
    pub gap: i32,
    /// For a screen that has not had any yet.
    pub layout: Layout,
    /// A new window is arranged at once, unless it is one that rather floats.
    pub join: bool,
    /// So much every window has to have for one more to join by itself, before scaling.
    pub comfort: (i32, i32),
}
impl Default for Wants {
    fn default() -> Self {
        Wants { gap: 8, layout: Layout::Main, join: true, comfort: SMALL }
    }
}

#[derive(Default)]
pub struct Engine {
    pub wants: Wants,
    kept: BTreeMap<String, Kept>,
    wins: HashMap<Id, Win>,
    view: View,
    now: u64,
    dragging: Option<Grip>,
    holds: Vec<(u64, u64)>,
    next_hold: u64,
    /// The ordinary window that was active last. The bar may be active now.
    last: Option<Id>,
    /// Done at the next chance, whatever else happens.
    more: Vec<Step>,
    /// When to look again without being told, if at all.
    again: Option<u64>,
    /// From before a restart, until the windows are seen.
    old: Vec<KeptWindow>,
    old_known: Vec<KeptKnown>,
    /// The windows have been seen once. Whoever comes now is new.
    begun: bool,
    gone: Vec<Gone>,
    habits: Vec<Habit>,
    /// When a window was let go of last.
    dropped: Option<u64>,
    /// New ones that got a place with the last steps.
    arrivals: Vec<Arrival>,
    /// Those of the virtual desktop that was there at the last look, and the last number that was given to one.
    here: Vec<Id>,
    desks: u64,
    /// Windows has put an arranged one beside others, which the keys should have kept it from.
    pub missed: bool,
    /// Screens have come, gone or changed since the last look. Whoever is on another one now was put there by Windows, and not by the person.
    pub shaken: bool,
}
#[derive(Clone, Copy)]
struct Grip {
    id: Id,
    /// Where it should be, or else where it is.
    was: Rect,
    /// If it is in one of these in the end, the person has only clicked on its title, or has pressed Esc. Between the grip and the news of
    /// it, it may have moved a little already.
    still: [Rect; 3],
    /// As it was when the place was shown last. That counts, and not where the pointer and Shift are by the time that we hear of the end.
    hand: Option<Hand>,
    /// Nobody had looked at this window before. Until its place could be shown, it gets none.
    blind: bool,
    /// Where the pointer was when the place was shown last.
    zone: Option<Zone>,
}
/// A window that was arranged and is not there any more.
struct Gone {
    id: Id,
    pid: u32,
    at: u64,
    /// For each screen where in the order it was.
    order: Vec<(String, usize)>,
}

/// The names that people give to screens that stand beside each other.
pub fn names(screens: &[Screen]) -> Vec<String> {
    let mut by: Vec<usize> = (0..screens.len()).collect();
    by.sort_by_key(|i| screens[*i].area.centre());
    let mut out = vec![String::new(); screens.len()];
    let beside = by.windows(2).all(|p| screens[p[1]].area.x >= screens[p[0]].area.right());
    for (n, i) in by.iter().enumerate() {
        out[*i] = match (screens.len(), n, beside) {
            (1, ..) => "Screen".into(),
            (2 | 3, 0, true) => "Left screen".into(),
            (3, 1, true) => "Middle screen".into(),
            (2, 1, true) | (3, 2, true) => "Right screen".into(),
            _ => format!("Screen {}", n + 1),
        };
    }
    out
}

/// The order with this window before or after another one, or last.
fn with(order: &[Id], id: Id, at: Option<(Id, bool)>) -> Vec<Id> {
    let mut out: Vec<Id> = order.iter().copied().filter(|i| *i != id).collect();
    let i = at.and_then(|(o, after)| Some(out.iter().position(|i| *i == o)? + usize::from(after)));
    out.insert(i.unwrap_or(out.len()), id);
    out
}

/// The windows of a layout in a new order, and those that are not to be seen each before the one that it was before.
fn woven(old: &[Id], new: &[Id], id: Id) -> Vec<Id> {
    let (old, mut out): (Vec<Id>, _) = (old.iter().copied().filter(|i| *i != id).collect(), new.to_vec());
    for (n, h) in old.iter().enumerate().rev().filter(|(_, h)| !new.contains(h)) {
        let at = old.get(n + 1).and_then(|next| out.iter().position(|i| i == next));
        out.insert(at.unwrap_or(out.len()), *h);
    }
    out
}
/// The order as one reads what was made by hand. Those that are not in it go last.
fn read(order: &[Id], t: &Tree) -> Vec<Id> {
    let mut out: Vec<Id> = t.ids().into_iter().filter(|i| order.contains(i)).collect();
    out.extend(order.iter().filter(|i| !t.has(**i)));
    out
}

/// Where on this screen an arranged window is dropped so that it floats.
fn out(on: &Screen) -> Rect {
    let [w, h, up] = [OUT.0, OUT.1, OUT.2].map(|v| (v * on.scale).round() as i32);
    Rect { x: on.work.x + (on.work.w - w) / 2, y: on.work.bottom() - up - h, w, h }
}

/// As large on a screen of another scale.
fn sized(r: Rect, from: f32, to: f32) -> Rect {
    let k = if from > 0.0 { to / from } else { 1.0 };
    Rect { w: (r.w as f32 * k).round() as i32, h: (r.h as f32 * k).round() as i32, ..r }
}

/// It is where it should be. Terminals take only whole lines and stay a little smaller.
fn settled(is: Rect, should: Rect, scale: f32) -> bool {
    let room = (28.0 * scale) as i32;
    let size = |is: i32, should: i32| is <= should + 2 && is >= should - room;
    (is.x - should.x).abs() <= 2 && (is.y - should.y).abs() <= 2 && size(is.w, should.w) && size(is.h, should.h)
}

impl Engine {
    pub fn new(mut saved: Saved) -> Engine {
        for k in saved.screens.values_mut() {
            k.made = k.made.take().and_then(|m| Some(Made { tree: m.tree.sound()?, ..m }));
        }
        let mut habits = saved.habits;
        habits.drain(..habits.len().saturating_sub(HABITS));
        Engine { kept: saved.screens, old: saved.windows, old_known: saved.known, habits, ..Engine::default() }
    }
    pub fn saved(&self) -> Saved {
        let mut windows: Vec<_> = self.old.clone();
        // Not those that are seen: without any screen, as during sleep, nobody is.
        windows.extend(self.wins.iter().filter_map(|(id, w)| Some(KeptWindow { id: *id, pid: w.pid, before: w.before?, scale: w.scale })));
        windows.sort_by_key(|w| w.id);
        let mut known = self.old_known.clone();
        let kept = |(id, w): (&Id, &Win)| KeptKnown { id: *id, pid: w.pid, floats: w.floats.or(w.waits.map(|_| true)), waits: w.waits.is_some(), size: w.size };
        known.extend(self.wins.iter().filter(|(_, w)| w.able && self.on(w.spot())).map(kept));
        known.sort_by_key(|w| w.id);
        let order = |k: &Kept| if k.on { k.order.clone() } else { vec![] };
        let mut screens: BTreeMap<_, _> = self.kept.iter().map(|(key, k)| (key.clone(), Kept { order: order(k), ..k.clone() })).collect();
        screens.retain(|_, k| *k != Kept::default());
        Saved { screens, windows, known, habits: self.habits.clone() }
    }

    // --- what is so ---

    /// So many float on a screen where one cannot see them, because those that are arranged are in front of them.
    pub fn hidden(&self, key: &str) -> usize {
        let there = |s: &&Seen| self.shows(s.id) && self.wins.get(&s.id).is_some_and(|w| w.spot() == key);
        let (mut front, mut n) = (vec![], 0);
        for s in self.view.seen.iter().filter(there) {
            if self.is_arranged(s.id) {
                front.push(s.place);
            } else if self.floats(s.id) == Some(true) && self.on(key) {
                let all = i64::from(s.place.w) * i64::from(s.place.h);
                // Something of it is always to be seen in the gaps.
                n += usize::from(front.iter().map(|r| r.common(&s.place)).sum::<i64>() * 10 >= all * 9);
            }
        }
        n
    }
    /// Whether anything has to be watched.
    pub fn any_on(&self) -> bool {
        self.kept.values().any(|k| k.on)
    }
    pub fn on(&self, key: &str) -> bool {
        self.kept.get(key).is_some_and(|k| k.on)
    }
    pub fn layout(&self, key: &str) -> Layout {
        self.kept.get(key).map_or(self.wants.layout, |k| self.layout_of(k))
    }
    fn layout_of(&self, k: &Kept) -> Layout {
        Layout::read(&k.layout).filter(|l| *l != Layout::Hand || k.made.is_some()).unwrap_or(self.wants.layout)
    }
    /// What was made by hand there, also while there is another layout.
    pub fn made(&self, key: &str) -> Option<&Tree> {
        self.kept.get(key)?.made.as_ref().map(|m| &m.tree)
    }
    pub fn sizes(&self, key: &str) -> Sizes {
        self.kept.get(key).map(|k| k.sizes.clone()).unwrap_or_default()
    }
    pub fn screens(&self) -> &[Screen] {
        &self.view.screens
    }
    pub fn screen(&self, name: &str) -> Option<String> {
        self.view.screens.iter().find(|s| s.name == name || s.key == name).map(|s| s.key.clone())
    }
    /// Those that are arranged, whose movements matter.
    pub fn arranged(&self) -> Vec<Id> {
        let mut all: Vec<Id> = self.wins.iter().filter(|(_, w)| w.asked.is_some()).map(|(id, _)| *id).collect();
        all.sort_unstable();
        all
    }
    /// The windows on a screen in the order of the layout.
    pub fn windows(&self, key: &str) -> Vec<Id> {
        let Some(k) = self.kept.get(key).filter(|k| k.on) else { return vec![] };
        k.order.iter().copied().filter(|id| self.wins.get(id).is_some_and(|w| w.asked.is_some() && w.spot() == key) && self.present(*id)).collect()
    }
    pub fn known(&self) -> impl Iterator<Item = Id> + '_ {
        self.wins.keys().copied()
    }
    pub fn full(&self, key: &str) -> bool {
        let at = self.view.screens.iter().position(|s| s.key == key);
        self.view.seen.iter().any(|s| s.here && s.shape == Shape::Full && Some(s.screen) == at)
    }
    /// The screen that a key means: that of the active window, or the one with the pointer.
    pub fn current(&self) -> Option<String> {
        let of = |id: Id| self.seen(id).filter(|s| s.here && s.shape != Shape::Away).map(|s| s.screen);
        let under = || self.view.screens.iter().position(|s| s.area.has(self.view.pointer));
        let at = self.view.active.and_then(of).or_else(under).or_else(|| self.last.and_then(of))?;
        self.view.screens.get(at).map(|s| s.key.clone())
    }
    /// The window that a key or the bar means, whether it floats or not.
    pub fn active(&self) -> Option<Id> {
        self.view.active.filter(|id| self.could(*id)).or(self.last.filter(|id| self.could(*id) && self.shows(*id)))
    }
    /// Those that float where windows are arranged, the ones in front first.
    pub fn floating(&self) -> Vec<Id> {
        self.view.seen.iter().map(|s| s.id).filter(|id| self.floats(*id) == Some(true) && self.shows(*id) && self.on_here(*id)).collect()
    }
    /// Whether windows are arranged on its screen.
    pub fn on_here(&self, id: Id) -> bool {
        self.wins.get(&id).is_some_and(|w| self.on(w.spot()))
    }
    /// Those for which the keys of Windows mean something else.
    pub fn keyed(&self) -> Vec<Id> {
        if self.held() {
            return vec![];
        }
        self.arranged().into_iter().filter(|id| self.wins.get(id).is_some_and(|w| !self.full(w.spot()))).collect()
    }
    /// Whether it floats, because the person wants it or because there is no room. None: it is not one that could be arranged.
    pub fn floats(&self, id: Id) -> Option<bool> {
        self.could(id).then(|| !self.tiles(id) || self.crowded(id))
    }
    /// Whether it could be arranged where it is without another one having to go.
    pub fn has_room(&self, id: Id) -> bool {
        let Some(to) = self.wins.get(&id).and_then(|w| self.view.screens.iter().find(|s| s.key == w.spot())) else { return true };
        if self.layout(&to.key) == Layout::Hand && self.made(&to.key).is_some_and(|t| !t.has(id)) {
            return self.entry(to, id, false).is_some();
        }
        let order = self.kept.get(&to.key).map(|k| &k.order[..]).unwrap_or_default();
        let ids: Vec<Id> = order.iter().copied().filter(|i| *i == id || self.is_arranged(*i) && self.shows(*i)).collect();
        self.places(to, &self.plan(&to.key), &ids).iter().all(Option::is_some)
    }
    /// It should be arranged, and there is no room for it.
    fn crowded(&self, id: Id) -> bool {
        self.wins.get(&id).is_some_and(|w| w.crowded)
    }
    /// Whether its program is on the list.
    pub fn listed(&self, id: Id) -> bool {
        self.seen(id).is_some_and(|s| s.kind == Kind::Listed)
    }
    pub fn held(&self) -> bool {
        !self.holds.is_empty()
    }
    /// When to look again although nothing has happened.
    pub fn again(&self) -> Option<u64> {
        self.holds.iter().map(|h| h.1).chain(self.again.filter(|_| !self.held() && self.dragging.is_none())).min()
    }

    fn seen(&self, id: Id) -> Option<&Seen> {
        self.view.seen.iter().find(|s| s.id == id)
    }
    fn could(&self, id: Id) -> bool {
        self.seen(id).is_some_and(|s| s.kind != Kind::Never)
    }
    fn tiles(&self, id: Id) -> bool {
        let w = self.wins.get(&id);
        if w.is_some_and(|w| w.waits.is_some()) {
            return false;
        }
        let floats = w.and_then(|w| w.floats);
        self.seen(id).is_some_and(|s| match s.kind {
            Kind::Tile => floats != Some(true),
            Kind::Listed => floats == Some(false),
            Kind::Never => false,
        })
    }
    fn shows(&self, id: Id) -> bool {
        self.seen(id).is_some_and(|s| s.here && s.shape != Shape::Away)
    }
    /// It takes up room now.
    fn present(&self, id: Id) -> bool {
        self.tiles(id) && self.shows(id)
    }
    fn present_on(&self, key: &str) -> Vec<Id> {
        let order = self.kept.get(key).map(|k| &k.order[..]).unwrap_or_default();
        order.iter().copied().filter(|id| self.present(*id) && self.wins.get(id).is_some_and(|w| w.spot() == key)).collect()
    }
    fn least(&self, id: Id, to: &Screen) -> (i32, i32) {
        let (Some(s), Some(w)) = (self.seen(id), self.wins.get(&id)) else { return (0, 0) };
        let k = to.scale / self.view.screens.get(s.screen).map_or(to.scale, |s| s.scale);
        let l = to.scale / w.learnt.2;
        let of = |said: i32, learnt: i32| ((said as f32 * k).round() as i32).max((learnt as f32 * l).round() as i32);
        (of(s.least.0, w.learnt.0), of(s.least.1, w.learnt.1))
    }
    fn room<'a>(&self, s: &Screen, layout: Layout, sizes: &'a Sizes, made: Option<(&'a Tree, &'a [Id])>) -> Room<'a> {
        Room { layout, sizes, work: s.work, gap: (self.wants.gap as f32 * s.scale).round() as i32, scale: s.scale, comfort: self.comfort(s), made }
    }
    fn comfort(&self, s: &Screen) -> (i32, i32) {
        ((self.wants.comfort.0 as f32 * s.scale) as i32, (self.wants.comfort.1 as f32 * s.scale) as i32)
    }
    fn tall(&self, s: &Screen) -> bool {
        self.room(s, Layout::Columns, &Sizes::new(), None).tall()
    }
    /// How a screen is arranged now.
    fn plan(&self, key: &str) -> Plan {
        self.plan_from(self.kept.get(key).unwrap_or(&Kept::default()))
    }
    fn plan_from(&self, k: &Kept) -> Plan {
        let layout = self.layout_of(k);
        Plan { layout, sizes: k.sizes.clone(), order: k.order.clone(), made: k.made.as_ref().filter(|_| layout == Layout::Hand).map(|m| m.tree.clone()) }
    }
    /// The same once a window has gone to another screen.
    fn left(&self, key: &str, id: Id) -> Plan {
        let mut k = self.kept.get(key).cloned().unwrap_or_default();
        k.order.retain(|i| *i != id);
        k.thin(&|i| i != id);
        self.plan_from(&k)
    }
    /// These windows are in it too. Those that nobody has put anywhere stand behind the others.
    fn whole(&self, to: &Screen, t: Tree, ids: &[Id]) -> Tree {
        let last = if self.tall(to) { Way::Down } else { Way::Right };
        ids.iter().fold(t, |t, id| if t.has(*id) { t } else { t.outer(*id, last, &|i| ids.contains(&i)) })
    }
    /// Where these windows are if the screen is arranged like this.
    fn places(&self, to: &Screen, plan: &Plan, ids: &[Id]) -> Vec<Option<Rect>> {
        let least: Vec<_> = ids.iter().map(|i| self.least(*i, to)).collect();
        let made = plan.made.clone().map(|t| self.whole(to, t, ids));
        self.room(to, plan.layout, &plan.sizes, made.as_ref().map(|t| (t, ids))).arrange(&least).places
    }

    // --- what has happened ---

    /// Only which screens there are, while nobody looks at the windows. What is known about those stays.
    pub fn see_screens(&mut self, now: u64, screens: Vec<Screen>) {
        self.holds.retain(|h| h.1 > now);
        self.view.screens = screens;
    }
    /// How the desktop is now.
    pub fn see(&mut self, now: u64, view: View) {
        self.see_but(now, view, None);
    }
    /// `dropped`: whoever calls says where this one belongs.
    fn see_but(&mut self, now: u64, view: View, dropped: Option<Id>) {
        self.now = now;
        self.holds.retain(|h| h.1 > now);
        let same = self.view.screens == view.screens;
        self.view = view;
        if self.view.screens.is_empty() {
            return;
        }
        self.forget();
        for s in self.view.seen.iter_mut().filter(|s| s.shape == Shape::Full && s.kind != Kind::Never) {
            // Alone, without a gap and without a bar it covers everything because we wanted that.
            let asked = self.wins.get(&s.id).and_then(|w| w.asked);
            if asked.zip(self.view.screens.get(s.screen)).is_some_and(|(a, on)| a.covers(&on.area)) {
                s.shape = Shape::Normal;
            }
        }
        if let Some(a) = self.view.active.filter(|a| self.could(*a)) {
            self.last = Some(a);
        }
        // Somebody else is placing windows, or the person is. Where they are now means nothing yet.
        let still = self.held() || self.dragging.is_some();
        if still || self.shaken || !same {
            self.wins.values_mut().for_each(|w| (w.arrived, w.astray) = (false, None));
        }
        let keys: Vec<String> = self.view.screens.iter().map(|s| s.key.clone()).collect();
        if !self.held() {
            // Also during a drag: the one in hand may have been made a moment ago, such as a tab that was pulled out.
            self.welcome(&keys);
        }
        self.know_desk();
        if still {
            return;
        }
        let on: HashSet<String> = self.kept.iter().filter(|(_, k)| k.on).map(|(key, _)| key.clone()).collect();
        let (mut snapped, mut stray) = (vec![], vec![]);
        for s in &self.view.seen {
            let at = &keys[s.screen.min(keys.len() - 1)];
            let Some(w) = self.wins.get_mut(&s.id) else { continue };
            if s.kind == Kind::Tile && w.listed {
                // Off the list, it stays as it is until the person arranges it.
                (w.floats, w.waits) = (w.floats.or(Some(true)), None);
            }
            w.able = s.kind != Kind::Never;
            w.listed = if w.able { s.kind == Kind::Listed } else { w.listed };
            if s.shape != Shape::Normal || !s.here {
                (w.arrived, w.astray) = (false, None);
            }
            w.was_snapped &= s.snapped;
            // The person has made it large since.
            w.due &= s.shape != Shape::Large || w.was_large;
            if !s.here || matches!(s.shape, Shape::Away | Shape::Full) || dropped == Some(s.id) {
                continue;
            }
            if !keys.contains(&w.home) {
                w.guest = Some(at.clone());
            } else if w.guest.take().is_some() {
                // Its screen is back, and so is it.
            } else if w.home != *at && !(w.asked.is_some() && (self.shaken || w.due || now < w.asked_at + PATIENCE)) {
                let was = std::mem::replace(&mut w.home, at.clone());
                (w.arrived, w.astray) = (false, None);
                if w.asked.is_some() && !on.contains(at) {
                    // Somebody has put it where nobody arranges anything, and there it stays.
                    w.free();
                    self.more.push(Step::Round(s.id, false));
                } else if w.asked.is_none() && on.contains(at) && !on.contains(&was) && w.floats.is_none() && w.waits.is_none() {
                    // It comes from where nobody arranges anything, and is as new here.
                    if self.wants.join {
                        w.waits = Some(Wait::There);
                    } else {
                        w.floats = Some(true);
                    }
                }
            }
            let Some(a) = w.asked.filter(|_| s.shape == Shape::Normal) else { continue };
            let moved = (s.place.x - a.x).abs() > 2 || (s.place.y - a.y).abs() > 2;
            if settled(s.place, a, self.view.screens[s.screen.min(keys.len() - 1)].scale) {
                (w.arrived, w.astray, w.due, w.was_snapped) = (true, None, false, false);
            } else if s.snapped && moved && !self.shaken && !s.busy && !w.was_snapped && (w.arrived || now > w.asked_at + DONE) {
                snapped.push(s.id);
            } else if w.arrived && moved && now >= *w.astray.get_or_insert(now) + ASTRAY {
                stray.push(s.id);
            }
        }
        self.old.clear();
        self.old_known.clear();
        for s in &self.view.seen {
            let Some(w) = self.wins.get(&s.id) else { continue };
            let of = [Some(&w.home), w.guest.as_ref()];
            for (key, k) in &mut self.kept {
                if !of.contains(&Some(key)) {
                    k.order.retain(|id| *id != s.id);
                }
            }
            if s.kind != Kind::Never {
                for key in of.into_iter().flatten() {
                    let order = &mut self.kept.entry(key.clone()).or_default().order;
                    if !order.contains(&s.id) {
                        order.push(s.id);
                    }
                }
            }
        }
        self.tidy();
        for id in snapped {
            self.understand(id);
        }
        for id in stray {
            self.lie(id);
        }
    }
    /// Which windows share a virtual desktop. Windows only says who is on the one that is there now.
    fn know_desk(&mut self) {
        let mut here: Vec<Id> = self.view.seen.iter().filter(|s| s.here && self.wins.contains_key(&s.id)).map(|s| s.id).collect();
        here.sort_unstable();
        if here.is_empty() {
            return;
        }
        let of = |id: &Id| self.wins.get(id).map_or(0, |w| w.desk);
        // On the way from one to the other a few of both may be there. What most of them say counts.
        let most = here.iter().map(of).filter(|d| *d != 0).max_by_key(|d| (here.iter().filter(|i| of(i) == *d).count(), *d));
        // The same ones twice: these are all, and whoever else had this number is on another desktop.
        let apart = |d: u64| here == self.here && self.wins.iter().any(|(id, w)| w.desk == d && here.binary_search(id).is_err());
        let desk = most.filter(|d| !apart(*d)).unwrap_or(self.desks + 1);
        self.desks = self.desks.max(desk);
        for id in &here {
            if let Some(w) = self.wins.get_mut(id) {
                w.desk = desk;
            }
        }
        self.here = here;
    }
    /// What was made by hand has only windows that are of its screen, and lies as the screen does.
    fn tidy(&mut self) {
        let tall: HashMap<String, bool> = self.view.screens.iter().map(|s| (s.key.clone(), self.tall(s))).collect();
        // Another window may still take the place of one that went a moment ago.
        let ghosts: HashSet<Id> = self.gone.iter().map(|g| g.id).collect();
        for (key, k) in &mut self.kept {
            let order: HashSet<Id> = k.order.iter().copied().collect();
            k.thin(&|i| order.contains(&i) || ghosts.contains(&i));
            if let (Some(m), Some(now)) = (&mut k.made, tall.get(key)) {
                if std::mem::replace(&mut m.tall, *now) != *now {
                    m.tree.turn();
                }
            }
        }
    }
    /// Windows that are not there any more.
    fn forget(&mut self) {
        let there: HashSet<Id> = self.view.seen.iter().map(|s| s.id).collect();
        let now = self.now;
        self.gone.retain(|g| now < g.at + SWAP);
        for (id, w) in self.wins.iter().filter(|(id, w)| !there.contains(id) && w.asked.is_some()) {
            let order = self.kept.iter().filter_map(|(key, k)| Some((key.clone(), k.order.iter().position(|i| i == id)?))).collect();
            self.gone.push(Gone { id: *id, pid: w.pid, at: now, order });
        }
        let left = self.wins.extract_if(|id, _| !there.contains(id)).filter_map(|(_, w)| w.trial.filter(|t| now < t.at + TRIAL));
        for t in left.collect::<Vec<_>>() {
            self.unlearn(t);
        }
        self.kept.values_mut().for_each(|k| k.order.retain(|id| there.contains(id)));
    }
    /// Windows that were not there before.
    fn welcome(&mut self, keys: &[String]) {
        let fresh: Vec<Seen> = self.view.seen.iter().filter(|s| !self.wins.contains_key(&s.id)).cloned().collect();
        let was = |s: &Seen| self.old_known.iter().any(|o| (o.id, o.pid) == (s.id, s.pid)) || self.old.iter().any(|o| (o.id, o.pid) == (s.id, s.pid));
        // After a new start of Windows none of the old ones is there, and all that are there now are arranged, as when it is switched on.
        let begun = std::mem::replace(&mut self.begun, true);
        let new = begun || fresh.iter().any(was);
        for s in fresh {
            let at = keys[s.screen.min(keys.len() - 1)].clone();
            let (before, known) = (self.old.iter().find(|o| (o.id, o.pid) == (s.id, s.pid)), self.old_known.iter().find(|o| (o.id, o.pid) == (s.id, s.pid)));
            let mut w = Win { before: before.map(|o| o.before), scale: before.map_or(0.0, |o| o.scale), listed: s.kind == Kind::Listed, since: self.now, ..Win::new(s.pid, at.clone()) };
            w.size = known.map_or((0, 0), |k| k.size);
            if w.size == (0, 0) {
                w.size = self.size_of(&s);
            }
            if let Some(k) = known {
                (w.floats, w.waits) = if k.waits { (None, Some(Wait::There)) } else { (k.floats, None) };
            } else if before.is_none() && !self.on(&at) {
                // It may still become a guest where windows are arranged.
                w.floats = (s.kind == Kind::Tile && self.shy(&s)).then_some(true);
            } else if before.is_none() {
                // One in the place of another that was arranged a moment ago, such as after a picture that a program starts with.
                let heir = if new && s.kind == Kind::Tile { self.gone.iter().position(|g| g.pid == s.pid) } else { None };
                match heir.map(|i| self.gone.remove(i)) {
                    Some(g) => {
                        for (key, i) in g.order.into_iter().filter(|o| o.0 == at) {
                            let k = self.kept.entry(key).or_default();
                            k.order.insert(i.min(k.order.len()), s.id);
                            if let Some(m) = &mut k.made {
                                m.tree.swap(g.id, s.id);
                            }
                        }
                        w.arrives = true;
                    }
                    None if new && !self.wants.join => w.floats = Some(true),
                    // One that was opened while we were away may have been in use for long.
                    None => w.waits = Some(if begun { Wait::New } else { Wait::There }),
                }
            }
            self.wins.insert(s.id, w);
        }
    }
    /// Whether such a window rather floats: what the person did with the last one of its program, and else what it is. The list of the
    /// person is not asked here, because it is a [`Kind`].
    fn shy(&self, s: &Seen) -> bool {
        let p = self.view.programs.get(&s.id);
        let (b, scale) = self.own(s);
        let shy = p.is_some_and(|p| p.shy);
        let own = match s.shape {
            Shape::Normal if !self.is_arranged(s.id) => Some(s.place),
            Shape::Normal | Shape::Away if !b.large => Some(b.outer),
            _ => None,
        };
        let small = || own.is_some_and(|r| (r.w as f32) < SMALL.0 as f32 * scale || (r.h as f32) < SMALL.1 as f32 * scale);
        let size = self.size_of(s);
        // The one that is most like it, and of those the last one.
        let of = self.habits.iter().rev().filter(|h| p.is_some_and(|p| p.name == h.program) && h.counts(size, shy));
        let learnt = of.min_by(|a, b| a.far(size).total_cmp(&b.far(size))).map(|h| h.floats);
        learnt.unwrap_or_else(|| shy || small())
    }
    /// How it was before it was arranged, and the scale of the screen that it was on.
    fn own(&self, s: &Seen) -> (Before, f32) {
        let now = self.view.screens.get(s.screen).map_or(1.0, |s| s.scale);
        self.wins.get(&s.id).and_then(|w| Some((w.before?, if w.scale > 0.0 { w.scale } else { now }))).unwrap_or((s.before, now))
    }
    /// How large it was opened, before scaling.
    fn size_of(&self, s: &Seen) -> (i32, i32) {
        if let Some(size) = self.wins.get(&s.id).map(|w| w.size).filter(|s| *s != (0, 0)) {
            return size;
        }
        let (b, scale) = self.own(s);
        let r = sized(b.outer, scale, 1.0);
        (r.w, r.h)
    }
    /// The person did this with a window, and it is so for the next one of its program. If that only takes back a drop from a moment ago,
    /// the drop was a mistake, and nothing is learnt from either.
    fn learn(&mut self, id: Id, floats: bool) {
        let trial = self.wins.get_mut(&id).and_then(|w| w.trial.take()).filter(|t| floats && self.now < t.at + TRIAL);
        if let Some(t) = trial {
            return self.unlearn(t);
        }
        let Some((s, p)) = self.seen(id).zip(self.view.programs.get(&id)).filter(|(_, p)| !p.name.is_empty()) else { return };
        let new = Habit { program: p.name.clone(), floats, size: self.size_of(s), shy: p.shy };
        self.habits.retain(|h| h.program != new.program || h.far(new.size) > SORT);
        self.habits.push(new);
        self.habits.drain(..self.habits.len().saturating_sub(HABITS));
    }
    fn unlearn(&mut self, t: Trial) {
        self.habits.retain(|h| h.program != t.program);
        self.habits.extend(t.was);
    }
    /// It was dropped into a place, and is learnt from only if it stays there.
    fn try_out(&mut self, id: Id) {
        let Some(program) = self.view.programs.get(&id).map(|p| p.name.clone()) else { return };
        let was = self.habits.iter().filter(|h| h.program == program).cloned().collect();
        self.learn(id, false);
        if let Some(w) = self.wins.get_mut(&id) {
            w.trial = Some(Trial { at: self.now, program, was });
        }
    }
    /// Those that joined without a name and turn out to be better not arranged.
    fn named(&mut self) {
        let name = |id: &Id| self.view.programs.get(id).is_some_and(|p| !p.name.is_empty());
        let late: Vec<Id> = self.wins.iter().filter(|(id, w)| w.nameless && name(id)).map(|(id, _)| *id).collect();
        for id in late {
            let shy = self.seen(id).is_some_and(|s| s.kind == Kind::Tile && self.shy(s));
            if let Some(w) = self.wins.get_mut(&id) {
                w.nameless = false;
                w.floats = if shy { Some(true) } else { w.floats };
            }
        }
    }
    /// Which of those that wait join by themselves on this screen. The ones in front are asked first. During a drag only those are decided
    /// that join, so that they are in the picture. Nothing moves meanwhile, and the one in hand is the business of the person.
    fn decide(&mut self, to: &Screen, out: &mut Vec<Step>) {
        let hand = self.dragging.map(|g| g.id);
        let waits = |s: &&Seen| Some(s.id) != hand && s.here && s.shape != Shape::Away && s.kind != Kind::Never && self.wins.get(&s.id).is_some_and(|w| w.waits.is_some() && w.spot() == to.key);
        let all: Vec<Seen> = self.view.seen.iter().filter(waits).cloned().collect();
        for s in all {
            let Some((wait, since)) = self.wins.get(&s.id).and_then(|w| Some((w.waits?, w.since))) else { continue };
            let nameless = self.view.programs.get(&s.id).is_some_and(|p| p.name.is_empty());
            if nameless && self.now < since + NAMELESS {
                self.again = Some(self.again.unwrap_or(u64::MAX).min(since + NAMELESS));
                continue;
            }
            if let Some(t) = self.dropped.map(|t| t + PATIENCE).filter(|t| wait == Wait::New && self.now < *t) {
                // It was not in the picture. First all is as was shown, and then it comes.
                self.again = Some(self.again.unwrap_or(u64::MAX).min(t));
                continue;
            }
            let tile = s.kind == Kind::Tile;
            let shy = !tile || self.shy(&s);
            let plan = if shy { None } else { self.entry(to, s.id, true) };
            let joins = plan.is_some();
            if !joins && hand.is_some() {
                continue;
            }
            if let Some(p) = plan {
                self.enter(&to.key, p);
            }
            if let Some(w) = self.wins.get_mut(&s.id) {
                (w.waits, w.floats, w.arrives, w.nameless) = (None, (tile && !joins).then_some(true), joins && wait == Wait::New, joins && nameless);
            }
            if !shy && !joins && wait == Wait::New && s.shape == Shape::Normal {
                // There is no room to be comfortable in. It is put where one sees it.
                let outer = self.middle(to, &s, out);
                if outer != s.before.outer {
                    out.push(Step::Back(s.id, Before { outer, large: false }));
                }
            }
        }
    }
    /// The middle of a screen for a window that floats, or a little further down if another one lies just there. `out`: where some of them
    /// are about to go.
    fn middle(&self, to: &Screen, s: &Seen, out: &[Step]) -> Rect {
        let (first, by) = (s.before.outer.centred(&to.work), (CASCADE * to.scale) as i32);
        let there = self.view.seen.iter().filter(|o| o.id != s.id && o.shape == Shape::Normal && self.shows(o.id) && !self.is_arranged(o.id)).map(|o| o.before.outer);
        let going = out.iter().filter_map(|o| if let Step::Back(id, b) = o { (*id != s.id).then_some(b.outer) } else { None });
        let taken: Vec<Rect> = there.chain(going).collect();
        let free = |r: &Rect| !taken.iter().any(|t| (t.x - r.x).abs() < by / 2 && (t.y - r.y).abs() < by / 2);
        (0..).map(|n| Rect { x: first.x + n * by, y: first.y + n * by, ..first }).take_while(|r| to.work.covers(r)).find(free).unwrap_or(first)
    }
    /// How a screen is once a window has joined that nobody has dropped anywhere: in the place that it had, or as the last one. By hand it
    /// goes under the last one, or else beside all others. `itself`: nobody has asked for it, so all have to be comfortable then.
    fn entry(&self, to: &Screen, id: Id, itself: bool) -> Option<Plan> {
        let mut now = self.plan(&to.key);
        if !now.order.contains(&id) {
            now.order.push(id);
        }
        let plans = match now.made.clone().filter(|t| !t.has(id)) {
            None => vec![now],
            Some(t) => {
                let there: HashSet<Id> = self.present_on(&to.key).into_iter().filter(|i| !self.crowded(*i)).collect();
                let seen = |i: Id| there.contains(&i);
                let (under, beside) = if self.tall(to) { (Way::Right, Way::Down) } else { (Way::Down, Way::Right) };
                let last = t.ids().into_iter().rfind(|i| seen(*i));
                let trees = last.map(|l| t.clone().put(id, l, under, &seen)).into_iter().chain([t.clone().outer(id, beside, &seen)]);
                trees.map(|t| Plan { order: read(&now.order, &t), made: Some(t), ..now.clone() }).collect()
            }
        };
        let fine = |p: &Plan| self.comfortable(to, p, id);
        if let Some(p) = plans.iter().find(|p| fine(p)) {
            return Some(p.clone());
        }
        if itself {
            // It may only be what the person has once dragged. That gives way as far as it has to, or nobody would ever join again.
            return plans.into_iter().filter_map(|p| self.eased(to, p, id)).find(fine);
        }
        plans.into_iter().find(|p| self.place_in(to, p, id).is_some())
    }
    /// The same with shares that leave everybody enough. None: it is not the shares.
    fn eased(&self, to: &Screen, mut plan: Plan, with: Id) -> Option<Plan> {
        let ids = self.who(to, &plan, Some(with), None);
        let least: Vec<_> = ids.iter().map(|i| self.least(*i, to)).collect();
        plan.made = plan.made.map(|t| self.whole(to, t, &ids));
        let new = self.room(to, plan.layout, &plan.sizes, plan.made.as_ref().map(|t| (t, &ids[..]))).eased(&least);
        if new.is_empty() {
            return None;
        }
        match &mut plan.made {
            Some(t) => new.iter().for_each(|(at, shares)| t.cut(&path(at), shares, &|i| ids.contains(&i))),
            None => plan.sizes.extend(new),
        }
        Some(plan)
    }
    fn enter(&mut self, key: &str, plan: Plan) {
        let Some(k) = self.kept.get_mut(key) else { return };
        (k.order, k.sizes) = (plan.order, plan.sizes);
        if let Some((m, t)) = k.made.as_mut().zip(plan.made) {
            m.tree = t;
        }
    }
    /// Whether this window has enough on the screen, and nobody has too little or has to go because of it. One that the person has made
    /// small may stay as small as it is.
    fn comfortable(&self, to: &Screen, plan: &Plan, id: Id) -> bool {
        let (w, h) = self.comfort(to);
        let was: HashMap<Id, Option<Rect>> = self.all_in(to, &self.plan(&to.key), None, Some(id)).into_iter().collect();
        let fine = |(i, p): (Id, Option<Rect>)| {
            let (w, h) = was.get(&i).copied().flatten().map_or((w, h), |r| (w.min(r.w), h.min(r.h)));
            p.map_or(i != id && self.crowded(i), |p| p.w >= w && p.h >= h)
        };
        self.all_in(to, plan, Some(id), None).into_iter().all(fine)
    }
    /// Somebody has let Windows put it beside others. It gets the place that is there.
    fn understand(&mut self, id: Id) {
        let (Some(s), now) = (self.seen(id), self.now) else { return };
        let (c, key) = (s.place.centre(), self.view.screens.get(s.screen).map(|s| s.key.clone()).unwrap_or_default());
        // The middle of half a screen is often just between two.
        let at = |o: &Id| self.wins.get(o).and_then(|w| w.asked).map_or(i64::MAX, |r| r.away(c));
        let other = self.windows(&key).into_iter().min_by_key(|o| (at(o), *o != id)).filter(|o| *o != id);
        self.missed = true;
        if let Some(o) = other {
            self.change(id, o);
        } else if self.wins.get(&id).and_then(|w| w.sent_back).is_some_and(|t| now < t + CALM) {
            // It was sent back once. This is where the person wants it.
            return self.lie(id);
        }
        if let Some(w) = self.wins.get_mut(&id) {
            w.anew(self.now);
            w.sent_back = if other.is_some() { None } else { Some(now) };
        }
    }
    /// It floats where it is.
    fn lie(&mut self, id: Id) {
        let listed = self.seen(id).is_some_and(|s| s.kind == Kind::Listed);
        let Some(w) = self.wins.get_mut(&id) else { return };
        if w.free() {
            self.more.push(Step::Round(id, false));
        }
        (w.floats, w.waits) = ((!listed).then_some(true), None);
    }

    /// What has to be done now.
    pub fn steps(&mut self) -> Vec<Step> {
        let mut out = std::mem::take(&mut self.more);
        self.again = None;
        self.arrivals.clear();
        if self.held() || self.view.screens.is_empty() {
            return out;
        }
        if self.dragging.is_some() {
            for s in self.view.screens.clone().iter().filter(|s| self.on(&s.key) && !self.full(&s.key)).collect::<Vec<_>>() {
                self.decide(s, &mut out);
            }
            return out;
        }
        self.named();
        self.let_go(&mut out);
        let on: HashSet<&String> = self.kept.iter().filter(|(_, k)| k.on).map(|(key, _)| key).collect();
        for w in self.wins.values_mut().filter(|w| w.asked.is_none() && w.guest.is_none() && !on.contains(&w.home)) {
            // It is home again, and nobody arranges anything there any more.
            w.before = None;
        }
        for s in self.view.screens.clone() {
            if self.on(&s.key) && !self.full(&s.key) {
                self.decide(&s, &mut out);
                // Each round has learnt that somebody needs more.
                for _ in 0..4 {
                    if !self.arrange(&s, &mut out) {
                        break;
                    }
                }
            }
        }
        out
    }
    /// The new windows that got a place with the last steps, a few at most. None while some program covers a whole screen, and none that
    /// were there already when this began or when their screen was switched on.
    pub fn arrivals(&mut self) -> Vec<Arrival> {
        let mut all = std::mem::take(&mut self.arrivals);
        all.truncate(ARRIVALS);
        all
    }
    /// Those that are arranged and should not be.
    fn let_go(&mut self, out: &mut Vec<Step>) {
        let mut all = self.arranged();
        // From the back, so that the one in front stays there.
        let depth = |id: &Id| self.view.seen.iter().position(|s| s.id == *id);
        all.sort_by_key(|id| std::cmp::Reverse(depth(id)));
        for id in all {
            let Some(s) = self.seen(id).cloned() else { continue };
            let (on, full) = self.wins.get(&id).map_or((false, false), |w| (self.on(w.spot()), self.full(w.spot())));
            // Behind a game they wait until it is gone.
            if full || s.shape == Shape::Full || (on && self.tiles(id)) {
                continue;
            }
            self.back(&s, out);
        }
    }
    fn back(&mut self, s: &Seen, out: &mut Vec<Step>) {
        let Some(w) = self.wins.get_mut(&s.id) else { return };
        w.asked = None;
        (w.wont, w.tries, w.due, w.arrived, w.astray) = (None, 0, false, false, None);
        out.push(Step::Round(s.id, false));
        // It has become something else by itself, such as one that stays in front. Then it knows best where it should be.
        let before = if w.guest.is_some() && s.kind != Kind::Never { w.before } else { w.before.take() };
        let Some(b) = before.filter(|_| s.kind != Kind::Never) else { return };
        let (key, scale) = (w.spot().to_string(), w.scale);
        let Some(here) = self.view.screens.iter().find(|x| x.key == key) else { return };
        // It may have come from another screen, or from one that is gone.
        let fine = here.area.has(b.outer.centre()) && b.outer.reachable(&here.work);
        out.push(Step::Back(s.id, if fine { b } else { Before { outer: sized(b.outer, scale, here.scale).centred(&here.work), ..b } }));
    }
    /// True if it has to be worked out anew.
    fn arrange(&mut self, s: &Screen, out: &mut Vec<Step>) -> bool {
        let mut plan = self.plan(&s.key);
        if let Some(t) = plan.made.take() {
            let t = self.whole(s, t, &self.present_on(&s.key));
            plan.order = read(&plan.order, &t);
            if let Some(k) = self.kept.get_mut(&s.key) {
                k.order.clone_from(&plan.order);
                k.made.iter_mut().for_each(|m| m.tree.clone_from(&t));
            }
            plan.made = Some(t);
        }
        let ids = self.present_on(&s.key);
        let places = self.places(s, &plan, &ids);
        // First whether somebody needs more, so that nobody is moved twice.
        for (id, to) in ids.iter().zip(&places) {
            let (Some(is), Some(w), Some(to)) = (self.seen(*id).cloned(), self.wins.get_mut(id), to) else { continue };
            let there = (is.place.x - to.x).abs() <= 2 && (is.place.y - to.y).abs() <= 2;
            let more = (is.place.w > to.w + 2, is.place.h > to.h + 2);
            if is.shape == Shape::Normal && !is.busy && w.asked == Some(*to) && w.tries >= 2 && (w.asked_at + PATIENCE..=w.asked_at + CALM).contains(&self.now) && there && (more.0 || more.1) {
                let was = (w.learnt.0 as f32 * s.scale / w.learnt.2, w.learnt.1 as f32 * s.scale / w.learnt.2);
                w.learnt = (if more.0 { is.place.w } else { was.0 as i32 }, if more.1 { is.place.h } else { was.1 as i32 }, s.scale);
                return true;
            }
        }
        let game = self.view.screens.iter().any(|s| self.full(&s.key));
        for (id, to) in ids.iter().zip(places) {
            let Some(is) = self.seen(*id).cloned() else { continue };
            if let Some(w) = self.wins.get_mut(id) {
                w.crowded = to.is_none();
            }
            let Some(to) = to else {
                if self.wins.get(id).is_some_and(|w| w.asked.is_some()) {
                    self.back(&is, out);
                }
                continue;
            };
            let Some(w) = self.wins.get_mut(id) else { continue };
            if let Some(since) = w.astray {
                self.again = Some(self.again.unwrap_or(u64::MAX).min(since + ASTRAY));
                continue;
            }
            let arrives = std::mem::take(&mut w.arrives) && !game;
            w.was_large &= is.shape == Shape::Large;
            let first = w.asked.is_none();
            let large = is.shape == Shape::Large && if first { w.named } else { !w.was_large };
            w.named = false;
            if first {
                if w.before.is_none() {
                    (w.before, w.scale) = (Some(is.before), self.view.screens.get(is.screen).map_or(s.scale, |s| s.scale));
                }
                out.push(Step::Round(*id, true));
            }
            if large {
                // The person has made it large. Its place is kept.
                (w.asked, w.was_large) = (Some(to), false);
                continue;
            }
            if is.shape == Shape::Normal && settled(is.place, to, s.scale) {
                // One that goes there and then away again by itself, over and over, must not get new tries each time.
                if w.asked != Some(to) || self.now > w.asked_at + CALM {
                    w.tries = 0;
                }
                (w.asked, w.wont, w.due) = (Some(to), None, false);
                continue;
            }
            if w.asked == Some(to) {
                if w.wont == Some(to) {
                    continue;
                }
                if self.now < w.asked_at + PATIENCE && w.tries > 0 {
                    self.again = Some(self.again.unwrap_or(u64::MAX).min(w.asked_at + PATIENCE));
                    continue;
                }
                if is.busy && w.tries > 0 {
                    // It has been told, and does it once it can. That is heard.
                    w.tries = 0;
                    continue;
                }
                if self.now > w.asked_at + CALM {
                    w.tries = 0;
                }
                if w.tries >= TRIES {
                    (w.wont, w.was_large, w.due) = (Some(to), false, false);
                    continue;
                }
                w.tries += 1;
            } else {
                (w.asked, w.tries, w.wont) = (Some(to), 1, None);
            }
            (w.asked_at, w.arrived, w.due) = (self.now, false, true);
            (w.was_large, w.was_snapped) = (is.shape == Shape::Large, is.snapped);
            self.again = Some(self.again.unwrap_or(u64::MAX).min(self.now + PATIENCE));
            out.push(Step::Place(*id, to));
            if arrives {
                self.arrivals.push(Arrival { id: *id, from: is.place, to, work: s.work, scale: s.scale });
            }
        }
        false
    }

    // --- what the person does ---

    pub fn set_on(&mut self, key: &str, on: bool) {
        let layout = self.layout(key);
        let was = self.on(key);
        // Switched off and on again behind a program that covers the screen, they were never let go of.
        let still = self.wins.values().any(|w| w.asked.is_some() && w.spot() == key);
        if on && !was {
            // From left to right as they lie there, so that nobody has to look for them.
            let part = self.view.screens.iter().find(|s| s.key == key).map_or(1, |s| (s.work.w / 8).max(1));
            // Those that are minimised lie nowhere, and go last.
            let at: HashMap<Id, (i32, i32)> = self.view.seen.iter().filter(|s| s.shape != Shape::Away).map(|s| (s.id, s.place.centre())).collect();
            if let Some(k) = self.kept.get_mut(key).filter(|_| !still) {
                k.order.sort_by_key(|id| at.get(id).map_or((i32::MAX, 0), |c| (c.0 / part, c.1)));
            }
            // All that are there may take part, but for those that rather float.
            for w in self.wins.values_mut().filter(|w| w.spot() == key && w.floats != Some(false)) {
                (w.floats, w.waits) = (None, w.asked.is_none().then_some(Wait::There));
            }
        }
        let k = self.kept.entry(key.into()).or_default();
        k.on = on;
        k.layout = layout.id().into();
        if !on && self.held() {
            // Somebody else puts the windows where they should be.
            for (id, w) in self.wins.iter_mut().filter(|(_, w)| w.asked.is_some() && w.spot() == key) {
                w.free();
                self.more.push(Step::Round(*id, false));
            }
        }
    }
    /// What was made by hand is kept, and is there again when it is chosen. If there is none, it is how the windows are now.
    pub fn set_layout(&mut self, key: &str, layout: Layout) {
        let was = self.layout(key);
        if layout == Layout::Hand && was != Layout::Hand {
            let on = self.view.screens.iter().find(|s| s.key == key);
            let new = on.filter(|_| self.made(key).is_none()).and_then(|s| Some((self.tree(s)?, self.tall(s))));
            let k = self.kept.entry(key.into()).or_default();
            k.made = k.made.take().or(new.filter(|n| n.0.ids().len() > 1).map(|(tree, tall)| Made { tree, tall, from: String::new() }));
            match &mut k.made {
                Some(m) => m.from = was.id().into(),
                None => return,
            }
        }
        self.kept.entry(key.into()).or_default().layout = layout.id().into();
    }
    pub fn next_layout(&self, key: &str) -> Layout {
        self.layout(key).next(self.made(key).is_some())
    }
    /// The windows in it are arranged, as those that are named.
    pub fn set_made(&mut self, key: &str, tree: Tree) {
        let Some(tree) = tree.sound().and_then(|t| t.keep(&|id| self.could(id))) else { return };
        // Whoever asks knows only the virtual desktop that is there now. On the others all stays.
        let far = |id: Id| !tree.has(id) && self.seen(id).is_some_and(|s| !s.here);
        let rest = self.view.screens.iter().find(|s| s.key == key).and_then(|s| self.tree(s)).and_then(|t| t.keep(&far));
        self.set_order(key, &tree.ids());
        let Some(tall) = self.view.screens.iter().find(|s| s.key == key).map(|s| self.tall(s)) else { return };
        if tree.ids().len() > 1 {
            let from = self.under(key);
            let tree = match rest {
                Some(rest) => tree.join(rest, !tall),
                None => tree,
            };
            let k = self.kept.entry(key.into()).or_default();
            (k.made, k.layout) = (Some(Made { tree, tall, from }), Layout::Hand.id().into());
        }
    }
    /// The layout that is there without what was made by hand.
    fn under(&self, key: &str) -> String {
        match (self.layout(key), self.kept.get(key).and_then(|k| k.made.as_ref())) {
            (Layout::Hand, Some(m)) => m.from.clone(),
            (l, _) => l.id().into(),
        }
    }
    /// All as wide and as high as the layout has it.
    pub fn even(&mut self, key: &str) {
        let layout = self.layout(key);
        let start = layout.id();
        if let Some(k) = self.kept.get_mut(key) {
            if layout == Layout::Hand {
                return k.made.iter_mut().for_each(|m| m.tree.even());
            }
            k.sizes.retain(|name, _| !name.starts_with(start));
        }
    }
    pub fn set_sizes(&mut self, key: &str, sizes: Sizes) {
        self.kept.entry(key.into()).or_default().sizes = sizes;
    }
    /// Those named go first, in this order, and are arranged.
    pub fn set_order(&mut self, key: &str, ids: &[Id]) {
        let there: Vec<Id> = ids.iter().copied().filter(|id| self.could(*id)).collect();
        for id in &there {
            let Some((pid, listed)) = self.seen(*id).map(|s| (s.pid, s.kind == Kind::Listed)) else { continue };
            // While somebody holds everything still, new ones are not known yet.
            let w = self.wins.entry(*id).or_insert_with(|| Win::new(pid, key.into()));
            (w.home, w.guest, w.floats, w.named, w.waits, w.nameless) = (key.into(), None, listed.then_some(false), true, None, false);
        }
        for (k, v) in &mut self.kept {
            v.order.retain(|id| !there.contains(id));
            if k != key {
                v.thin(&|id| !there.contains(&id));
                continue;
            }
            v.order.splice(0..0, there.iter().copied());
            if let Some(m) = v.made.as_mut().filter(|_| v.layout == Layout::Hand.id()) {
                // The places stay, and the windows go into them in this order.
                let mut next = v.order.iter().copied().filter(|id| m.tree.has(*id)).collect::<Vec<_>>().into_iter();
                let known: HashSet<Id> = v.order.iter().copied().collect();
                m.tree.each(&mut |id| *id = if known.contains(id) { next.next().unwrap_or(*id) } else { *id });
            }
        }
    }
    /// The nearest arranged window on that side, on this screen or on whichever.
    fn beside(&self, id: Id, way: Way, on: Option<&str>) -> Option<Id> {
        let places: Vec<(Id, Rect)> =
            self.view.screens.iter().filter(|s| on.is_none_or(|k| k == s.key)).flat_map(|s| self.windows(&s.key)).filter(|i| *i != id).filter_map(|i| Some((i, self.wins.get(&i)?.asked?))).collect();
        let from = self.wins.get(&id).and_then(|w| w.asked).or_else(|| self.seen(id).map(|s| s.place))?;
        neighbour(from, &places, way)
    }
    /// The one to change places with on that side. Of several that are as near, the one it came from, so that the way back is one.
    fn other(&self, id: Id, way: Way, on: Option<&str>) -> Option<Id> {
        let first = self.beside(id, way, on)?;
        let place = |id: Id| self.wins.get(&id).and_then(|w| w.asked);
        let last = self.wins.get(&id).and_then(|w| w.partner).filter(|p| self.present(*p));
        let near = |p: &Id| place(id).zip(place(first)).zip(place(*p)).is_some_and(|((at, a), b)| at.as_near(&a, &b, way));
        Some(last.filter(near).unwrap_or(first))
    }
    pub fn focus(&mut self, way: Way) {
        if let Some(to) = self.active().and_then(|a| self.beside(a, way, None)) {
            self.more.push(Step::Focus(to));
        }
    }
    pub fn swap(&mut self, way: Way) {
        if let Some(a) = self.active().filter(|a| self.is_arranged(*a)) {
            if let Some(b) = self.other(a, way, None) {
                self.change(a, b);
            }
        }
    }
    /// The active window gets the main place; if it has that already, the next one does.
    pub fn main(&mut self) {
        let Some(a) = self.active().filter(|a| self.is_arranged(*a)) else { return };
        let all = self.wins.get(&a).map(|w| self.present_on(w.spot())).unwrap_or_default();
        match all[..] {
            [first, second, ..] if first == a => self.change(a, second),
            [first, ..] if first != a => self.change(a, first),
            _ => {}
        }
    }
    pub fn is_arranged(&self, id: Id) -> bool {
        self.wins.get(&id).is_some_and(|w| w.asked.is_some())
    }
    /// Two windows change places, also between screens.
    fn change(&mut self, a: Id, b: Id) {
        for k in self.kept.values_mut() {
            // On one screen, what was made by hand stays as it is while there is another layout.
            if k.layout == Layout::Hand.id() || !(k.order.contains(&a) && k.order.contains(&b)) {
                k.made.iter_mut().for_each(|m| m.tree.swap(a, b));
            }
            for id in &mut k.order {
                *id = if *id == a {
                    b
                } else if *id == b {
                    a
                } else {
                    *id
                };
            }
        }
        let of = |w: Option<&Win>| w.map(|w| (w.home.clone(), w.guest.clone()));
        if let (Some(x), Some(y)) = (of(self.wins.get(&a)), of(self.wins.get(&b))) {
            for (id, other, (home, guest)) in [(a, b, y), (b, a, x)] {
                if let Some(w) = self.wins.get_mut(&id) {
                    (w.home, w.guest, w.partner) = (home, guest, Some(other));
                    w.anew(self.now);
                }
            }
        }
    }
    /// Wider or narrower, higher or lower.
    pub fn size(&mut self, across: bool, more: bool) {
        self.resize(self.active(), |r, least, i, work| {
            let by = (STEP * if across { work.w } else { work.h } as f32) as i32;
            r.grown(least, i, across, if more { by } else { -by })
        });
    }
    fn resize(&mut self, id: Option<Id>, f: impl Fn(&Room, &[(i32, i32)], usize, Rect) -> Option<Sizes>) {
        let Some((id, key)) = id.and_then(|id| Some((id, self.wins.get(&id).filter(|w| w.asked.is_some())?.spot().to_string()))) else { return };
        let Some(s) = self.view.screens.iter().find(|s| s.key == key) else { return };
        let ids = self.present_on(&key);
        let least: Vec<_> = ids.iter().map(|i| self.least(*i, s)).collect();
        let (Some(i), sizes, plan) = (ids.iter().position(|i| *i == id), self.sizes(&key), self.plan(&key)) else { return };
        let made = plan.made.as_ref().map(|t| (t, &ids[..]));
        let Some(new) = f(&self.room(s, plan.layout, &sizes, made), &least, i, s.work) else { return };
        if made.is_none() {
            return self.set_sizes(&key, new);
        }
        let seen: HashSet<Id> = ids.iter().copied().filter(|i| self.is_arranged(*i)).collect();
        if let Some(m) = self.kept.get_mut(&key).and_then(|k| k.made.as_mut()) {
            new.iter().for_each(|(at, shares)| m.tree.cut(&path(at), shares, &|i| seen.contains(&i)));
        }
    }
    /// The active window goes under the one beside it, or out of its stack again. On a screen that is higher than wide a stack lies
    /// across. False: there is no room for that.
    pub fn stack(&mut self) -> bool {
        let Some(id) = self.active().filter(|a| self.is_arranged(*a)) else { return true };
        let key = self.wins.get(&id).map(|w| w.spot().to_string()).unwrap_or_default();
        let Some(to) = self.view.screens.iter().find(|s| s.key == key).cloned().filter(|_| !self.full(&key)) else { return true };
        let (Some(tree), tall) = (self.tree(&to), self.tall(&to)) else { return true };
        let (before, after, under) = if tall { (Way::Up, Way::Down, Way::Right) } else { (Way::Left, Way::Right, Way::Down) };
        let seen: HashSet<Id> = self.windows(&key).into_iter().collect();
        let tree = match tree.clone().out(id, tall, &|i| seen.contains(&i)) {
            Some(t) => t,
            None => match self.beside(id, before, Some(&key)).or_else(|| self.beside(id, after, Some(&key))) {
                Some(by) => tree.put(id, by, under, &|i| seen.contains(&i)),
                None => return true,
            },
        };
        let plan = self.plan_of(&to, id, tree);
        let room = self.place_in(&to, &plan, id).is_some();
        if room {
            self.take(id, &key, plan);
        }
        room
    }
    /// The person wants it, with a key or in the bar. That is so for the next window of its program too.
    pub fn wish(&mut self, id: Id, floats: bool) {
        if self.floats(id) == Some(!floats) {
            self.learn(id, floats);
        }
        self.set_float(id, floats);
    }
    pub fn set_float(&mut self, id: Id, floats: bool) {
        let Some(s) = self.seen(id) else { return };
        let (pid, listed, at) = (s.pid, s.kind == Kind::Listed, self.view.screens.get(s.screen).map(|s| s.key.clone()));
        if let Some(at) = at.filter(|_| self.could(id)) {
            // While somebody holds everything still, new ones are not known yet.
            self.wins.entry(id).or_insert_with(|| Win::new(pid, at));
        }
        let key = self.wins.get(&id).map(|w| w.spot().to_string()).filter(|key| !floats && self.on(key));
        let to = key.and_then(|key| self.view.screens.iter().find(|s| s.key == key));
        if let Some((key, plan)) = to.and_then(|to| Some((to.key.clone(), self.entry(to, id, false)?))) {
            self.enter(&key, plan);
        }
        if let Some(w) = self.wins.get_mut(&id) {
            // What goes without saying is not kept, so that a change of the list counts.
            w.floats = (floats != listed).then_some(floats);
            (w.crowded, w.waits, w.nameless) = (false, None, false);
        }
    }

    /// The person has got hold of a window.
    pub fn grab(&mut self, id: Id, place: Rect) {
        let seen = self.seen(id);
        let own = self.wins.get(&id).filter(|_| seen.is_some_and(|s| s.shape == Shape::Normal)).and_then(|w| w.asked);
        let was = own.unwrap_or(place);
        let mut still = [was, place, seen.map_or(place, |s| s.place)];
        if own.is_some() && !still.iter().enumerate().any(|(i, r)| i != 1 && (r.x - place.x).abs().max((r.y - place.y).abs()) <= LATE) {
            // We hear of it late. It has moved for real already.
            still[1] = was;
        }
        self.dragging = Some(Grip { id, was, still, hand: None, blind: !self.wins.contains_key(&id), zone: None });
    }
    /// The same with one that nobody has looked at before, such as a tab that was pulled out. It is moving since it is there.
    pub fn grab_new(&mut self, id: Id, place: Rect) {
        self.grab(id, place);
        self.dragging = self.dragging.map(|g| Grip { still: [Rect::default(); 3], ..g });
    }
    pub fn grabbed(&self) -> Option<Id> {
        self.dragging.map(|d| d.id)
    }
    /// What is to be seen while the window in hand is here. None: it was only clicked on, its size is changed, or nothing is arranged here.
    pub fn scene(&mut self, h: &Hand) -> Option<Scene> {
        let g = self.dragging?;
        let (land, zone) = self.landing(&g, h);
        let scene = self.picture(&g, h, &land, zone);
        if self.could(g.id) && self.wins.contains_key(&g.id) {
            self.dragging = Some(Grip { hand: Some(*h), zone, ..g });
        }
        scene
    }
    /// Whether Shift was held when the scene was shown last.
    pub fn shifted(&self) -> Option<bool> {
        self.dragging?.hand.map(|h| h.shift)
    }
    /// The screen that is meant with a window in hand.
    fn aimed(&self, s: &Seen, pointer: (i32, i32)) -> Option<&Screen> {
        self.view.screens.iter().find(|x| x.area.has(pointer)).or(self.view.screens.get(s.screen))
    }
    /// What comes of it, for all windows that it changes.
    fn picture(&self, g: &Grip, h: &Hand, land: &Land, zone: Option<Zone>) -> Option<Scene> {
        let (id, arranged) = (g.id, self.is_arranged(g.id));
        let to = self.aimed(self.seen(id)?, h.pointer).filter(|to| self.on(&to.key) && !self.full(&to.key))?;
        let key = self.wins.get(&id).filter(|_| arranged).map(|w| w.spot());
        let from = self.view.screens.iter().find(|s| Some(&s.key[..]) == key).filter(|s| s.key != to.key && self.on(&s.key) && !self.full(&s.key));
        let without = |s: &Screen| self.all_in(s, &self.left(&s.key, id), None, Some(id));
        let (mut there, mut hints, mut with) = (vec![], vec![], None);
        let rest;
        match land {
            Land::Nothing | Land::Sized(_) | Land::Pulled => return None,
            Land::Takes { plan, .. } => (there, rest) = (self.all_in(to, plan, Some(id), None), from.map(without).unwrap_or_default()),
            Land::Swaps { with: o } => {
                with = Some(*o);
                there = self.all_in(to, &self.swapped(&to.key, id, *o), Some(id), Some(*o));
                rest = from.map(|s| self.all_in(s, &self.swapped(&s.key, id, *o), Some(*o), Some(id))).unwrap_or_default();
            }
            Land::Out { place, .. } => {
                there = self.all_in(to, &self.plan(&to.key), None, Some(id));
                there.push((id, Some(*place)));
                rest = from.map(without).unwrap_or_default();
            }
            Land::Lies(_) => {
                if key == Some(&to.key) {
                    // It was arranged, and the others close up.
                    there = self.all_in(to, &self.plan(&to.key), None, Some(id));
                } else {
                    hints = self.hints(to, id, zone);
                }
                rest = from.map(without).unwrap_or_default();
            }
        }
        // One that is maximised stays so, and only its place is kept.
        let large = |i: Id| i != id && Some(i) != with && self.seen(i).is_some_and(|s| s.shape == Shape::Large);
        let spots = |all: Vec<(Id, Option<Rect>)>| -> Vec<Spot> {
            let spot = |(i, place): (Id, Option<Rect>)| {
                let stays = self.wins.get(&i).is_some_and(|w| w.asked == place);
                Some(Spot {
                    id: i,
                    place: place?,
                    role: if i == id {
                        Role::Hand
                    } else if stays {
                        Role::Stays
                    } else {
                        Role::Moves
                    },
                })
            };
            all.into_iter().filter(|a| !large(a.0)).filter_map(spot).collect()
        };
        let place = arranged.then(|| Out { place: out(to), hot: matches!(land, Land::Out { .. }) });
        let mut on = vec![On { work: to.work, scale: to.scale, spots: spots(there), hints, out: place }];
        let rest = spots(rest);
        if let Some(s) = from.filter(|_| rest.iter().any(|s| s.role == Role::Moves)) {
            on.push(On { work: s.work, scale: s.scale, spots: rest, hints: vec![], out: None });
        }
        Some(Scene { below: id, on })
    }
    /// The parts of the window under the pointer where a drop would do something.
    fn hints(&self, to: &Screen, id: Id, zone: Option<Zone>) -> Vec<Rect> {
        let Some(o) = zone.and_then(|z| z.by).filter(|o| *o != id) else { return vec![] };
        let Some(r) = self.wins.get(&o).and_then(|w| w.asked) else { return vec![] };
        let near = self.near(to, &r);
        let (left, right) = (near[0].1, near[1].1);
        let fits = |side: &Way| self.place_in(to, &self.with_tree(to, id, |t, seen| t.put(id, o, *side, seen)), id).is_some();
        near.into_iter()
            .filter(|(side, _)| fits(side))
            .map(|(side, d)| match side {
                Way::Left => Rect { w: d, ..r },
                Way::Right => Rect { x: r.right() - d, w: d, ..r },
                // The corners belong to the sides, so that no part is there twice.
                Way::Up => Rect { x: r.x + left, w: r.w - left - right, h: d, ..r },
                Way::Down => Rect { x: r.x + left, y: r.bottom() - d, w: r.w - left - right, h: d },
            })
            .collect()
    }
    /// How far into a window each of its edges counts.
    fn near(&self, to: &Screen, r: &Rect) -> [(Way, i32); 4] {
        let px = |v: f32| (v * to.scale) as i32;
        let beside = px(BESIDE).min(r.w / 4);
        [(Way::Left, beside), (Way::Right, beside), (Way::Up, px(ABOVE).min(r.h / 4)), (Way::Down, px(BELOW).min(r.h / 3))]
    }
    /// What the preview shows and what is done then are both decided here, so they are the same. The zone is the one it was decided by.
    fn landing(&self, g: &Grip, h: &Hand) -> (Land, Option<Zone>) {
        let Some(s) = self.seen(g.id).filter(|s| s.kind != Kind::Never && !self.held()) else { return (Land::Nothing, None) };
        if g.still.contains(&h.place) {
            return (Land::Nothing, None);
        }
        let Some(to) = self.aimed(s, h.pointer) else { return (Land::Nothing, None) };
        let (arranged, lies) = (self.is_arranged(g.id), Land::Lies(false));
        if !h.large {
            if let Gesture::Sized(by) = gesture(g.was, h.place, h.pointer, to.scale) {
                return (if arranged { Land::Sized(by) } else { Land::Pulled }, None);
            }
        }
        if !self.on(&to.key) || self.full(&to.key) {
            return (lies, None);
        }
        if arranged && out(to).has(h.pointer) {
            let (b, scale) = self.own(s);
            let outer = sized(b.outer, scale, to.scale).centred(&to.work);
            // It has invisible borders, the same as now.
            let (now, seen) = if s.shape == Shape::Normal { (s.before.outer, s.place) } else { (outer, outer) };
            let place = Rect { x: outer.x + seen.x - now.x, y: outer.y + seen.y - now.y, w: outer.w + seen.w - now.w, h: outer.h + seen.h - now.h };
            return (Land::Out { key: to.key.clone(), outer, place }, None);
        }
        // One of a program on the list floats always, so it is the one that needs Shift to take part.
        let tiled = arranged || self.floats(g.id) == Some(false) && self.on_here(g.id);
        if h.shift != (!tiled && s.kind == Kind::Listed) {
            return (Land::Lies(arranged), None);
        }
        // The dragged one itself is over the others, so where they are is what they were asked. Its own place is one of them.
        let mine = arranged && self.wins.get(&g.id).is_some_and(|w| w.spot() == to.key);
        let all: Vec<(Id, Rect)> = self.windows(&to.key).into_iter().filter(|o| mine || *o != g.id).filter_map(|o| Some((o, self.wins.get(&o)?.asked?))).collect();
        // One that floats can be moved about without a key.
        let free = !tiled && !h.shift;
        let zone = self.zone(to, g, h.pointer, &all);
        if let (Zone { by: Some(o), side: None }, true) = (zone, arranged && !mine) {
            if let Some(land) = self.across(to, g.id, o) {
                return (land, Some(zone));
            }
        }
        let plans = match (zone.by, zone.side) {
            (None, None) if free => return (lies, Some(zone)),
            (None, None) => vec![self.behind(to, g.id)],
            (None, Some(_)) if all.is_empty() => vec![self.behind(to, g.id)],
            (None, Some(side)) => vec![self.with_tree(to, g.id, |t, seen| t.outer(g.id, side, seen))],
            (Some(o), _) if o == g.id => vec![],
            // Where there is no room beside or above it, two can still change places.
            (Some(o), Some(side)) => {
                let put = self.with_tree(to, g.id, |t, seen| t.put(g.id, o, side, seen));
                if mine {
                    vec![put, self.swapped(&to.key, g.id, o)]
                } else {
                    vec![put]
                }
            }
            (Some(o), None) if mine => vec![self.swapped(&to.key, g.id, o)],
            (Some(_), None) if free => return (lies, Some(zone)),
            (Some(o), None) => {
                // From another screen, and they cannot change places: the half under the pointer.
                let r = all.iter().find(|a| a.0 == o).map_or(to.work, |a| a.1);
                let c = r.centre();
                let side = match self.tree(to).and_then(|t| t.axis(o)).unwrap_or(!self.tall(to)) {
                    true if h.pointer.0 < c.0 => Way::Left,
                    true => Way::Right,
                    false if h.pointer.1 < c.1 => Way::Up,
                    false => Way::Down,
                };
                vec![self.with_tree(to, g.id, |t, seen| t.put(g.id, o, side, seen))]
            }
        };
        let stay = mine.then(|| self.plan(&to.key));
        let land = plans.into_iter().chain(stay).find(|plan| self.place_in(to, plan, g.id).is_some()).map(|plan| Land::Takes { key: to.key.clone(), plan });
        (land.unwrap_or(lies), Some(zone))
    }
    /// An arranged window and one of another screen change places. None: one of them has no room there, or nothing may move on the screen
    /// that it comes from.
    fn across(&self, to: &Screen, id: Id, o: Id) -> Option<Land> {
        let key = self.wins.get(&id)?.spot();
        let from = self.view.screens.iter().find(|s| s.key == key).filter(|s| self.on(&s.key) && !self.full(&s.key))?;
        self.place_in(to, &self.swapped(&to.key, id, o), id)?;
        self.place_in(from, &self.swapped(&from.key, id, o), o)?;
        Some(Land::Swaps { with: o })
    }
    /// Which window the pointer is at, and which of its edges is the nearest. The one from before still counts a little beyond its border.
    fn zone(&self, to: &Screen, g: &Grip, (x, y): (i32, i32), all: &[(Id, Rect)]) -> Zone {
        let px = |v: f32| (v * to.scale) as i32;
        let (w, was) = (to.work, |z: Zone| g.zone == Some(z));
        let side = |r: &(Way, i32)| r.1 < px(RIM) + if was(Zone { by: None, side: Some(r.0) }) { px(FIRM) } else { 0 };
        let rim = if self.tall(to) { [(Way::Up, y - w.y), (Way::Down, w.bottom() - 1 - y)] } else { [(Way::Left, x - w.x), (Way::Right, w.right() - 1 - x)] };
        if all.is_empty() {
            // One that is only moved about must not fill the screen all at once.
            return Zone { by: None, side: rim.into_iter().find(side).map(|r| r.0) };
        }
        // Alone in its own place there is nothing that it could be beside.
        if all.iter().any(|a| a.0 != g.id) {
            if let Some(r) = rim.iter().find(|r| side(r)) {
                return Zone { by: None, side: Some(r.0) };
            }
        }
        let away = |a: &&(Id, Rect)| a.1.away((x, y));
        let last = g.zone.and_then(|z| z.by).and_then(|o| all.iter().find(|a| a.0 == o)).filter(|a| away(a) <= i64::from(px(FIRM)).pow(2));
        let Some((o, r)) = last.or_else(|| all.iter().min_by_key(away)) else { return Zone { by: None, side: None } };
        if *o == g.id {
            return Zone { by: Some(*o), side: None };
        }
        let (x, y) = (x.clamp(r.x, r.right() - 1), y.clamp(r.y, r.bottom() - 1));
        // How far it is into each, as a share: from 1 on it is in the middle.
        let far = |(side, near): (Way, i32)| {
            let d = match side {
                Way::Left => x - r.x,
                Way::Right => r.right() - 1 - x,
                Way::Up => y - r.y,
                Way::Down => r.bottom() - 1 - y,
            };
            let firm = px(FIRM).min(near / 3);
            let d = match g.zone.filter(|z| z.by == Some(*o)) {
                Some(z) if z.side == Some(side) => d - firm,
                Some(z) if z.side.is_none() => d + firm,
                _ => d,
            };
            (d as f32 / near.max(1) as f32, side)
        };
        let side = self.near(to, r).into_iter().map(far).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|e| e.0 < 1.0).map(|e| e.1);
        Zone { by: Some(*o), side }
    }
    /// The windows of a screen in their rows and columns, whatever the layout. Those that are away for now are in it too.
    fn tree(&self, to: &Screen) -> Option<Tree> {
        let plan = self.plan(&to.key);
        if plan.made.is_some() {
            return plan.made;
        }
        let (sizes, ids, tall) = (self.sizes(&to.key), self.windows(&to.key), self.tall(to));
        // Each virtual desktop for itself, or one would get what another has made.
        let mut desks: Vec<(Option<u64>, Vec<Id>)> = vec![];
        for id in plan.order {
            let Some((s, w)) = self.seen(id).zip(self.wins.get(&id)).filter(|(_, w)| self.tiles(id) && w.spot() == to.key) else { continue };
            let desk = (!s.here).then_some(w.desk);
            match desks.iter_mut().find(|d| d.0 == desk) {
                Some(d) => d.1.push(id),
                None => desks.push((desk, vec![id])),
            }
        }
        let shown = |id: &Id| if self.seen(*id).is_some_and(|s| s.here) { ids.contains(id) } else { self.seen(*id).is_some_and(|s| s.shape != Shape::Away) && !self.crowded(*id) };
        let trees = desks.into_iter().filter_map(|(_, all)| {
            let some: Vec<Id> = all.iter().copied().filter(shown).collect();
            self.with_away(self.room(to, plan.layout, &sizes, None).by_hand(&some), &all, tall)
        });
        trees.reduce(|a, b| a.join(b, !tall))
    }
    /// Those of these windows that are away for now go where they are in the order.
    fn with_away(&self, mut tree: Option<Tree>, order: &[Id], tall: bool) -> Option<Tree> {
        for (n, id) in order.iter().enumerate().rev() {
            tree = Some(match tree {
                None => Tree::Window(*id),
                Some(t) if t.has(*id) => t,
                Some(t) => {
                    let next = order[n + 1..].iter().find(|i| t.has(**i)).map(|i| (*i, false));
                    let last = || order[..n].iter().rev().find(|i| t.has(**i)).map(|i| (*i, true));
                    match next.or_else(last) {
                        Some((by, after)) => {
                            let side = match (t.axis(by).unwrap_or(!tall), after) {
                                (true, false) => Way::Left,
                                (true, true) => Way::Right,
                                (false, false) => Way::Up,
                                (false, true) => Way::Down,
                            };
                            t.put(*id, by, side, &|_| true)
                        }
                        None => t,
                    }
                }
            });
        }
        tree
    }
    /// The screen once this has been done to its rows and columns with a window.
    fn with_tree(&self, to: &Screen, id: Id, f: impl FnOnce(Tree, &dyn Fn(Id) -> bool) -> Tree) -> Plan {
        let seen: HashSet<Id> = self.windows(&to.key).into_iter().collect();
        let tree = self.tree(to).map_or(Tree::Window(id), |t| f(t, &|i| seen.contains(&i)));
        self.plan_of(to, id, tree)
    }
    /// If the layout of the screen can say the same, it stays. If not, it was made by hand from now on.
    fn plan_of(&self, to: &Screen, id: Id, tree: Tree) -> Plan {
        let now = self.plan(&to.key);
        if now.layout != Layout::Hand {
            let there: HashSet<Id> = self.windows(&to.key).into_iter().chain([id]).collect();
            let sizes = self.sizes(&to.key);
            let order = tree.clone().keep(&|i| there.contains(&i)).and_then(|t| self.room(to, now.layout, &sizes, None).order_of(&t));
            if let Some(o) = order {
                return Plan { order: woven(&now.order, &o, id), ..now };
            }
        }
        Plan { layout: Layout::Hand, sizes: now.sizes, order: read(&with(&now.order, id, None), &tree), made: Some(tree) }
    }
    /// Behind all others.
    fn behind(&self, to: &Screen, id: Id) -> Plan {
        let now = self.plan(&to.key);
        let made = now.made.map(|t| self.whole(to, t.keep(&|i| i != id).unwrap_or(Tree::Window(id)), &[id]));
        Plan { order: with(&now.order, id, None), made, ..now }
    }
    fn swapped(&self, key: &str, a: Id, b: Id) -> Plan {
        let mut p = self.plan(key);
        p.made.iter_mut().for_each(|t| t.swap(a, b));
        p.order.iter_mut().for_each(|id| {
            *id = match *id {
                i if i == a => b,
                i if i == b => a,
                i => i,
            }
        });
        p
    }
    /// Where it would be on a screen that is arranged like this. None: there is no room for it, or another one would have to go.
    fn place_in(&self, to: &Screen, plan: &Plan, id: Id) -> Option<Rect> {
        let here = |i: &Id| self.wins.get(i).is_some_and(|w| w.spot() == to.key);
        let places = self.all_in(to, plan, Some(id), None);
        let all = places.iter().all(|(i, p)| p.is_some() || !(self.is_arranged(*i) && here(i)));
        places.iter().find(|p| p.0 == id)?.1.filter(|_| all)
    }
    /// Where the windows of a screen are if it is arranged like this. `with` is one of them then, and `without` is not.
    fn all_in(&self, to: &Screen, plan: &Plan, with: Option<Id>, without: Option<Id>) -> Vec<(Id, Option<Rect>)> {
        let ids = self.who(to, plan, with, without);
        let places = self.places(to, plan, &ids);
        ids.into_iter().zip(places).collect()
    }
    /// Which ones those are, in the order in which they get room.
    fn who(&self, to: &Screen, plan: &Plan, with: Option<Id>, without: Option<Id>) -> Vec<Id> {
        let here = |i: Id| self.present(i) && self.wins.get(&i).is_some_and(|w| w.spot() == to.key);
        let ids: Vec<Id> = plan.order.iter().copied().filter(|i| Some(*i) != without && (Some(*i) == with || here(*i))).collect();
        match &plan.made {
            // As it is done later. If there is no room for all, the order says who has to go.
            Some(t) => read(&ids, &self.whole(to, t.clone(), &ids)),
            None => ids,
        }
    }
    /// It is arranged on this screen from now on, which is like this.
    fn take(&mut self, id: Id, key: &str, plan: Plan) {
        let listed = self.seen(id).is_some_and(|s| s.kind == Kind::Listed);
        let (from, tall) = (self.under(key), self.view.screens.iter().find(|s| s.key == key).is_some_and(|s| self.tall(s)));
        self.leave(id, key);
        let k = self.kept.entry(key.into()).or_default();
        k.order = plan.order;
        if let Some(tree) = plan.made {
            (k.layout, k.made) = (plan.layout.id().into(), Some(Made { tree, tall, from }));
        }
        if let Some(w) = self.wins.get_mut(&id) {
            w.anew(self.now);
            // Thrown at the upper edge, Windows has just made it large. Our place counts.
            (w.home, w.guest, w.floats, w.was_large, w.waits) = (key.into(), None, listed.then_some(false), true, None);
        }
    }
    /// It is on this screen from now on, and none of the others keeps a place for it.
    fn leave(&mut self, id: Id, key: &str) {
        for (_, k) in self.kept.iter_mut().filter(|(other, _)| *other != key) {
            k.order.retain(|i| *i != id);
            k.thin(&|i| i != id);
        }
    }
    /// It has let go. How the desktop is now comes with it.
    pub fn drop(&mut self, now: u64, view: View) {
        let Some(g) = self.dragging.take() else { return };
        let ((pointer, shift), id) = (g.hand.map_or((view.pointer, view.shift), |h| (h.pointer, h.shift)), g.id);
        self.see_but(now, view, Some(id));
        self.dropped = Some(now);
        let Some(s) = self.seen(id).cloned() else { return };
        // The pointer may be on one screen and most of the window on another. If it only lies there, that one counts, as for Windows.
        let key = self.view.screens.get(s.screen).map(|s| s.key.clone()).unwrap_or_default();
        let land = match self.landing(&g, &Hand { place: s.place, large: s.shape == Shape::Large, pointer, shift }).0 {
            // No shape was shown.
            Land::Takes { .. } | Land::Swaps { .. } if g.blind && g.hand.is_none() => Land::Lies(false),
            land => land,
        };
        match land {
            Land::Nothing => {}
            Land::Sized(by) => {
                if let Some(w) = self.wins.get_mut(&id) {
                    w.anew(self.now);
                }
                self.resize(Some(id), |r, least, i, _| r.dragged(least, i, by));
            }
            Land::Lies(_) | Land::Pulled => {
                if land == Land::Lies(true) {
                    self.learn(id, true);
                }
                if self.on(&key) {
                    self.lie(id);
                } else if self.wins.get_mut(&id).is_some_and(Win::free) {
                    // Nobody arranges anything there. It stays as it was put.
                    self.more.push(Step::Round(id, false));
                }
                if let Some(w) = self.wins.get_mut(&id) {
                    (w.home, w.guest) = (key, None);
                }
            }
            Land::Out { key, outer, .. } => {
                self.learn(id, true);
                self.lie(id);
                self.leave(id, &key);
                if let Some(w) = self.wins.get_mut(&id) {
                    (w.home, w.guest) = (key, None);
                }
                self.more.push(Step::Back(id, Before { outer, large: false }));
            }
            Land::Takes { key, plan } => {
                // A new one that would have joined anyway says nothing about its program.
                let known = self.is_arranged(id) || self.wins.get(&id).is_some_and(|w| w.waits.is_some()) && s.kind == Kind::Tile && !self.shy(&s);
                // Alone on a screen it says little about where it belongs.
                let alone = self.windows(&key).iter().all(|i| *i == id);
                if !known && !alone {
                    self.try_out(id);
                }
                self.take(id, &key, plan);
            }
            Land::Swaps { with } => {
                self.change(id, with);
                for i in [id, with] {
                    if let Some(w) = self.wins.get_mut(&i) {
                        // Large or not, both go to the places that were shown.
                        w.was_large = true;
                        // And stay there, also if one was a guest, and its screen comes back.
                        w.home = w.guest.take().unwrap_or(std::mem::take(&mut w.home));
                    }
                }
                // The place was shown, whatever was said about it meanwhile.
                if let Some(w) = self.wins.get_mut(&id) {
                    w.floats = (s.kind == Kind::Listed).then_some(false);
                }
            }
        }
    }

    /// The keys of Windows, for a window that is arranged. `far`: to another screen, with Shift.
    pub fn go(&mut self, id: Id, way: Way, far: bool) {
        let Some(s) = self.seen(id).cloned().filter(|_| self.keyed().contains(&id)) else { return };
        let (Some(key), large) = (self.wins.get(&id).map(|w| w.spot().to_string()), s.shape == Shape::Large) else { return };
        match way {
            Way::Up if !far && !large => {
                if let Some(w) = self.wins.get_mut(&id) {
                    w.was_large = false;
                }
                return self.more.push(Step::Large(id));
            }
            Way::Down if !far && !large => return self.more.push(Step::Small(id)),
            Way::Down if !far => {}
            Way::Up | Way::Down => return,
            Way::Left | Way::Right => {
                let other = if far { None } else { self.other(id, way, Some(&key)) };
                let areas: Vec<(usize, Rect)> = self.view.screens.iter().enumerate().map(|(i, s)| (i, s.area)).collect();
                let here = self.view.screens.iter().find(|s| s.key == key).map(|s| s.area);
                let next = here.and_then(|h| neighbour(h, &areas.iter().copied().filter(|a| a.1 != h).collect::<Vec<_>>(), way));
                match (other, next.map(|i| self.view.screens[i].clone())) {
                    (Some(o), _) => self.change(id, o),
                    (None, Some(to)) => return self.send(&s, &to, way),
                    (None, None) => {}
                }
            }
        }
        // It is not large any more, and in its place.
        if let Some(w) = self.wins.get_mut(&id).filter(|_| large || way == Way::Left || way == Way::Right) {
            w.anew(self.now);
            w.was_large = true;
        }
    }
    /// Over to another screen. It comes in at the side that it comes from.
    fn send(&mut self, s: &Seen, to: &Screen, way: Way) {
        let id = s.id;
        let (now, from) = (self.plan(&to.key), s.place.centre().1);
        let ids: Vec<Id> = self.windows(&to.key);
        let far = |r: &Rect| (if way == Way::Right { r.x } else { -r.right() }, (r.centre().1 - from).abs());
        let best = |plans: Vec<Plan>| plans.into_iter().filter_map(|p| Some((self.place_in(to, &p, id)?, p))).min_by_key(|(r, _)| far(r)).map(|(_, p)| p);
        let plan = if now.made.is_some() {
            let put = |by: Id, side| self.with_tree(to, id, |t, seen| t.put(id, by, side, seen));
            // With the full height, or if there is no room for that, into a stack. On a high screen it goes between the others.
            let side = if way == Way::Right { Way::Left } else { Way::Right };
            let column = if self.tall(to) { None } else { best(vec![self.with_tree(to, id, |t, seen| t.outer(id, side, seen))]) };
            column.or_else(|| best(ids.iter().flat_map(|i| [put(*i, Way::Up), put(*i, Way::Down)]).chain(ids.is_empty().then(|| self.behind(to, id))).collect()))
        } else {
            let ways = ids.first().map(|f| (*f, false)).into_iter().chain(ids.iter().map(|i| (*i, true))).map(Some).chain(ids.is_empty().then_some(None));
            best(ways.map(|at| Plan { order: with(&now.order, id, at), ..now.clone() }).collect())
        };
        if let Some(plan) = plan.filter(|_| self.on(&to.key) && !self.full(&to.key)) {
            return self.take(id, &to.key, plan);
        }
        let floats = self.on(&to.key).then_some(true);
        let Some(w) = self.wins.get_mut(&id) else { return };
        let b = w.before.unwrap_or(s.before);
        w.free();
        (w.home, w.guest, w.floats) = (to.key.clone(), None, floats);
        self.more.extend([Step::Round(id, false), Step::Back(id, Before { outer: b.outer.centred(&to.work), large: false })]);
    }

    // --- what other modules ask for ---

    /// Nothing is moved until [`Engine::release`], or for so many seconds.
    pub fn hold(&mut self, now: u64, seconds: u64) -> u64 {
        self.next_hold += 1;
        self.holds.push((self.next_hold, now + seconds.clamp(1, LONGEST_HOLD) * 1000));
        self.next_hold
    }
    pub fn release(&mut self, id: u64) -> bool {
        let n = self.holds.len();
        self.holds.retain(|h| h.0 != id);
        self.holds.len() != n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::rect;

    /// A desktop on which every window goes where it is told, unless it is stubborn.
    struct Desk {
        e: Engine,
        v: View,
        now: u64,
        /// The least size that it does not talk about.
        secret: HashMap<Id, (i32, i32)>,
        stuck: HashSet<Id>,
        rounded: HashSet<Id>,
        focus: Option<Id>,
        moves: usize,
        /// Shown in the last drag for the one that it changes places with, and all of it.
        other: Option<Rect>,
        scene: Option<Scene>,
    }
    /// New ones float, in columns, and nobody asks whether it is comfortable. What the tests are about that do not say anything else.
    const PLAIN: Wants = Wants { gap: 8, layout: Layout::Columns, join: false, comfort: (0, 0) };
    fn screen(key: &str, x: i32, w: i32, scale: f32) -> Screen {
        Screen { key: key.into(), name: key.to_uppercase(), area: rect(x, 0, w, 1440), work: rect(x, 48, w, 1392), scale }
    }
    fn win(id: Id, x: i32) -> Seen {
        let place = rect(x, 200, 800, 600);
        Seen { id, pid: 7, kind: Kind::Tile, shape: Shape::Normal, here: true, screen: 0, place, snapped: false, least: (300, 200), busy: false, before: Before { outer: place, large: false } }
    }
    /// Of what is shown: the place of the one in hand, and on another screen that of the one that it changes places with.
    fn both(e: &Engine, s: &Option<Scene>) -> (Option<Rect>, Option<Rect>) {
        let on = |i: usize| s.as_ref().and_then(|s| s.on.get(i));
        let hand = on(0).and_then(|o| o.spots.iter().find(|s| s.role == Role::Hand));
        // Those that only close up were there already.
        let new = |id: Id, work: Rect| e.wins[&id].spot() != e.view.screens.iter().find(|s| s.work == work).unwrap().key;
        let other = on(1).and_then(|o| o.spots.iter().find(|s| new(s.id, o.work)));
        (hand.map(|s| s.place), other.map(|s| s.place))
    }
    impl Engine {
        fn preview(&mut self, h: &Hand) -> Option<Rect> {
            let s = self.scene(h);
            both(self, &s).0
        }
    }
    impl Desk {
        /// Three screens with four windows on the left one.
        fn new() -> Desk {
            let screens = vec![screen("a", 0, 3440, 1.0), screen("b", 3440, 3440, 1.0), screen("c", 6880, 2560, 1.5)];
            let seen = vec![win(1, 100), win(2, 900), win(3, 1700), win(4, 2500)];
            let v = View { screens, seen, active: Some(1), ..View::default() };
            let e = Engine { wants: PLAIN, ..Engine::default() };
            Desk { e, v, now: 1000, secret: HashMap::new(), stuck: HashSet::new(), rounded: HashSet::new(), focus: None, moves: 0, other: None, scene: None }
        }
        /// As it is if the person has changed no setting, with the first so many windows.
        fn today(n: usize) -> Desk {
            let mut d = Desk::new();
            d.e.wants = Wants::default();
            d.v.seen.truncate(n);
            d
        }
        /// This program is started anew, with what it has written down.
        fn again(&mut self, text: &str) {
            self.e = Engine { wants: self.e.wants, ..Engine::new(serde_json::from_str(text).unwrap()) };
        }
        /// In front of the others.
        fn opens(&mut self, w: Seen, program: &str) {
            self.named(w.id, program, false);
            self.v.seen.insert(0, w);
            self.calm();
        }
        fn named(&mut self, id: Id, program: &str, shy: bool) {
            self.v.programs.insert(id, Program { name: program.into(), shy });
        }
        fn closes(&mut self, id: Id) {
            self.v.seen.retain(|s| s.id != id);
            self.now += SWAP;
            self.calm();
            self.now += SWAP;
            self.calm();
        }
        /// The same, and new windows are arranged at once.
        fn joining() -> Desk {
            let mut d = Desk::new();
            d.e.wants.join = true;
            d
        }
        fn w(&mut self, id: Id) -> &mut Seen {
            self.v.seen.iter_mut().find(|s| s.id == id).expect("it is there")
        }
        fn place(&self, id: Id) -> Rect {
            self.v.seen.iter().find(|s| s.id == id).expect("it is there").place
        }
        fn put(&mut self, id: Id, r: Rect) {
            // The nearest one, as Windows has it.
            let at = (0..self.v.screens.len()).min_by_key(|i| self.v.screens[*i].area.away(r.centre())).unwrap_or(0);
            let scales: Vec<f32> = self.v.screens.iter().map(|s| s.scale).collect();
            let w = self.w(id);
            let k = scales[at] / scales.get(w.screen).unwrap_or(&scales[at]);
            w.least = ((w.least.0 as f32 * k).round() as i32, (w.least.1 as f32 * k).round() as i32);
            (w.place, w.screen, w.before.outer, w.snapped) = (r, at, r, false);
        }
        fn look(&mut self) {
            self.now += 50;
            self.e.see(self.now, self.v.clone());
        }
        fn run(&mut self) {
            for s in self.e.steps() {
                match s {
                    Step::Place(id, mut r) if !self.stuck.contains(&id) => {
                        let l = self.secret.get(&id).copied().unwrap_or_default();
                        (r.w, r.h) = (r.w.max(l.0), r.h.max(l.1));
                        self.put(id, r);
                        self.w(id).shape = Shape::Normal;
                        self.moves += 1;
                    }
                    Step::Place(..) => self.moves += 1,
                    Step::Back(id, b) => {
                        self.put(id, b.outer);
                        self.w(id).shape = if b.large { Shape::Large } else { Shape::Normal };
                    }
                    Step::Round(id, on) => drop(if on { self.rounded.insert(id) } else { self.rounded.remove(&id) }),
                    Step::Focus(id) => self.focus = Some(id),
                    Step::Large(id) => {
                        let at = self.w(id).screen;
                        let on = self.v.screens[at].work;
                        let w = self.w(id);
                        (w.shape, w.place) = (Shape::Large, on);
                    }
                    Step::Small(id) => self.w(id).shape = Shape::Away,
                }
            }
        }
        /// Until nothing is left to do.
        fn calm(&mut self) {
            for _ in 0..30 {
                self.look();
                self.run();
                match self.e.again() {
                    Some(t) => self.now = self.now.max(t),
                    None => return,
                }
            }
            panic!("it never comes to rest");
        }
        fn on(&mut self, key: &str) {
            self.look();
            self.e.set_on(key, true);
            self.calm();
        }
        fn does(&mut self, f: impl FnOnce(&mut Engine)) {
            self.look();
            f(&mut self.e);
            self.calm();
        }
        fn order(&self, key: &str) -> Vec<Id> {
            self.e.windows(key)
        }
        /// Answers with the preview.
        fn drag(&mut self, id: Id, to: Rect, pointer: (i32, i32)) -> Option<Rect> {
            self.look();
            let r = self.place(id);
            self.e.grab(id, r);
            self.put(id, to);
            self.v.pointer = pointer;
            let large = self.w(id).shape == Shape::Large;
            self.scene = self.e.scene(&Hand { place: to, large, pointer, shift: self.v.shift });
            let (p, other) = both(&self.e, &self.scene);
            self.other = other;
            self.look();
            assert!(self.e.steps().is_empty(), "nothing moves meanwhile");
            self.now += 50;
            self.e.drop(self.now, self.v.clone());
            self.run();
            self.calm();
            p
        }
        /// By its title, to so far across and down a place.
        fn onto(&mut self, id: Id, over: Rect, x: f32, y: f32) -> Option<Rect> {
            let p = (over.x + (over.w as f32 * x) as i32, over.y + (over.h as f32 * y) as i32);
            let r = self.place(id);
            self.drag(id, rect(p.0 - r.w / 3, p.1 - 10, r.w, r.h), p)
        }
    }

    #[test]
    fn on_they_share_the_screen_and_off_they_are_where_they_were() {
        let mut d = Desk::new();
        d.w(2).shape = Shape::Large;
        d.w(2).before.large = true;
        let was: Vec<_> = d.v.seen.iter().map(|s| (s.place, s.shape)).collect();
        d.look();
        assert!(d.e.steps().is_empty(), "off is off");
        d.on("a");
        assert_eq!(d.order("a"), [1, 2, 3, 4]);
        assert_eq!((d.place(1), d.rounded.len()), (rect(8, 56, 850, 1376), 4));
        assert_eq!(d.place(2).x, d.place(1).right() + 8);
        let n = d.moves;
        d.calm();
        assert_eq!((n, d.moves), (4, 4), "each once, and then peace");
        d.does(|e| e.set_on("a", false));
        assert_eq!(d.v.seen.iter().map(|s| (s.place, s.shape)).collect::<Vec<_>>(), was);
        assert!(d.rounded.is_empty() && d.e.arranged().is_empty());
    }
    #[test]
    fn windows_come_go_and_keep_their_place() {
        let mut d = Desk::joining();
        d.on("a");
        d.v.seen.insert(0, win(5, 0));
        d.calm();
        assert_eq!(d.order("a"), [1, 2, 3, 4, 5], "a new one goes last");
        d.w(2).shape = Shape::Away;
        d.calm();
        assert_eq!((d.order("a"), d.place(3).x), (vec![1, 3, 4, 5], d.place(1).right() + 8));
        d.w(2).shape = Shape::Normal;
        d.calm();
        assert_eq!(d.order("a"), [1, 2, 3, 4, 5]);
        // Another virtual desktop.
        for id in [1, 2, 3, 4] {
            d.w(id).here = false;
        }
        d.calm();
        assert_eq!((d.order("a"), d.place(5).w), (vec![5], 3424));
        d.w(5).here = false;
        for id in [1, 2, 3, 4] {
            d.w(id).here = true;
        }
        d.calm();
        assert_eq!(d.order("a"), [1, 2, 3, 4]);
        d.v.seen.retain(|s| s.id != 5 && s.id != 1);
        d.calm();
        assert_eq!(d.order("a"), [2, 3, 4]);
        d.w(3).kind = Kind::Never;
        d.calm();
        assert_eq!(d.order("a"), [2, 4], "one that stays in front from now on");
        assert!(!d.rounded.contains(&3));
    }
    #[test]
    fn games_and_large_windows_are_left_alone() {
        let mut d = Desk::joining();
        d.on("a");
        let was = d.place(3);
        // Also right after it was moved, before anybody has looked whether it got there.
        d.does(|e| e.set_layout("a", Layout::Main));
        d.look();
        d.e.set_layout("a", Layout::Columns);
        d.run();
        d.w(2).shape = Shape::Large;
        d.w(2).place = d.v.screens[0].work;
        d.calm();
        assert_eq!((d.place(2), d.place(3)), (d.v.screens[0].work, was), "the person made it large, and its place is kept");
        d.w(2).shape = Shape::Normal;
        d.calm();
        assert_eq!(d.place(2).w, was.w);
        // Full screen: neither it nor its screen is touched, not even when switched off.
        d.w(2).shape = Shape::Full;
        d.w(2).place = d.v.screens[0].area;
        d.v.seen.push(win(9, 50));
        d.calm();
        assert_eq!((d.place(2), d.place(9).w, d.place(3)), (d.v.screens[0].area, 800, was));
        d.look();
        d.e.set_on("a", false);
        assert!(d.e.steps().is_empty(), "nor is anything behind it");
        d.v.seen.retain(|s| s.id != 2);
        d.calm();
        assert_eq!((d.place(3), d.e.arranged()), (rect(1700, 200, 800, 600), vec![]), "once it is gone");
    }
    #[test]
    fn one_window_over_the_whole_screen_is_no_game() {
        let mut d = Desk::joining();
        d.e.wants.gap = 0;
        d.v.screens[0].work = d.v.screens[0].area;
        d.v.seen.truncate(1);
        d.on("a");
        assert_eq!(d.place(1), d.v.screens[0].area);
        d.w(1).shape = Shape::Full;
        d.v.seen.push(win(2, 900));
        d.calm();
        assert_eq!((d.place(1).w, d.place(2).w), (1720, 1720));
    }
    #[test]
    fn one_that_goes_back_by_itself_is_not_fought_with() {
        let mut d = Desk::new();
        d.on("a");
        let (n, own) = (d.moves, rect(100, 200, 640, 360));
        for _ in 0..20 {
            // Each time it was seen in its place before it left again.
            d.put(1, own);
            d.look();
            d.run();
            d.now += PATIENCE;
            d.look();
            d.run();
            d.look();
        }
        assert!(d.moves - n <= 5, "{} times", d.moves - n);
        assert_eq!(d.place(1), own);
    }
    #[test]
    fn one_that_is_busy_has_not_said_that_it_needs_more() {
        let mut d = Desk::joining();
        d.v.seen.truncate(2);
        d.on("a");
        d.stuck.insert(1);
        d.w(1).busy = true;
        d.v.seen.push(win(3, 1700));
        d.calm();
        assert_eq!(d.place(1).w, 1708, "it stands still, its left edge where it should be");
        d.stuck.clear();
        d.w(1).busy = false;
        d.calm();
        assert_eq!((d.place(1).w, d.place(3).right()), (1136, 3432));
    }
    #[test]
    fn who_needs_more_gets_it_and_who_does_not_listen_is_let_be() {
        let mut d = Desk::new();
        d.secret.insert(2, (1200, 0));
        d.on("a");
        assert_eq!((d.place(2).w, d.place(3).x), (1200, d.place(2).right() + 8));
        d.stuck.insert(4);
        let was = d.place(4);
        d.does(|e| e.set_layout("a", Layout::Grid));
        assert_eq!(d.place(4), was);
        let n = d.moves;
        d.calm();
        assert_eq!(d.moves, n, "it is not asked for ever");
        // A terminal takes only whole lines.
        let mut d = Desk::new();
        d.on("a");
        let n = d.moves;
        d.w(1).place.h -= 15;
        d.calm();
        assert_eq!(d.moves, n);
        d.w(1).place.h += 15;
        // Too large for the others: it floats, where it was before, and nothing lies outside.
        let before = rect(100, 200, 800, 600);
        d.w(1).least = (3300, 0);
        d.calm();
        assert_eq!((d.order("a"), d.place(1)), (vec![2, 3, 4], before));
    }
    #[test]
    fn dragging_swaps_sizes_and_changes_screens() {
        let mut d = Desk::new();
        d.on("a");
        let (one, three) = (d.place(1), d.place(3));
        d.drag(1, rect(1800, 300, one.w, one.h), three.centre());
        assert_eq!((d.place(1), d.place(3), d.order("a")), (three, one, vec![3, 2, 1, 4]));
        // Let go over nothing in particular: back.
        d.drag(1, rect(three.x + 30, three.y + 9, three.w, three.h), (three.x + 60, three.y + 12));
        assert_eq!(d.place(1), three);
        // An edge changes both sides.
        let (a, b) = (d.place(3), d.place(2));
        d.drag(3, rect(a.x, a.y, a.w + 200, a.h), (a.right() + 200, 500));
        assert_eq!((d.place(3).w, d.place(2).w, d.place(2).right()), (a.w + 200, b.w - 200, b.right()));
        d.does(|e| e.even("a"));
        assert_eq!(d.place(3), a);
        // To a screen where nobody arranges: it stays as it was put.
        let there = rect(4000, 100, 850, 1376);
        d.drag(3, there, (4100, 110));
        assert_eq!((d.place(3), d.order("a"), d.rounded.contains(&3)), (there, vec![2, 1, 4], false));
        // And to one where somebody does, in the place of what lies there.
        d.on("b");
        assert_eq!(d.drag(2, rect(3500, 690, 850, 1376), (3600, 700)), Some(d.place(2)));
        assert_eq!((d.order("b"), d.order("a")), (vec![2, 3], vec![1, 4]));
        // One that is not arranged joins there.
        d.v.seen.push(Seen { screen: 2, ..win(6, 7000) });
        d.calm();
        d.onto(6, d.place(1), 0.1, 0.5);
        assert_eq!(d.order("a"), [6, 1, 4]);
    }
    #[test]
    fn dropped_in_the_middle_of_one_on_another_screen_they_change_places() {
        let two = || {
            let mut d = Desk::new();
            d.v.seen.extend([Seen { screen: 1, ..win(5, 3600) }, Seen { screen: 1, ..win(6, 5200) }]);
            d.on("a");
            d.on("b");
            d
        };
        let hold = |d: &mut Desk, id: Id, over: Rect, x: f32, y: f32| {
            let (r, p) = (d.place(id), (over.x + (over.w as f32 * x) as i32, over.y + (over.h as f32 * y) as i32));
            d.look();
            d.e.grab(id, r);
            let s = d.e.scene(&Hand { place: rect(p.0 - 200, p.1 - 10, r.w, r.h), large: false, pointer: p, shift: false });
            both(&d.e, &s)
        };
        let mut d = two();
        let (own, five) = (d.place(2), d.place(5));
        assert_eq!(hold(&mut d, 2, five, 0.5, 0.45), (Some(five), Some(own)), "both places are shown");
        // On to an edge, and nobody has to go.
        assert_eq!(hold(&mut d, 2, five, 0.05, 0.45).1, None);
        d.onto(2, five, 0.5, 0.45);
        assert_eq!((d.order("a"), d.order("b"), d.place(2), d.place(5)), (vec![1, 5, 3, 4], vec![2, 6], five, own));
        // And back.
        d.onto(2, own, 0.5, 0.45);
        assert_eq!((d.order("a"), d.order("b"), d.place(2), d.place(5)), (vec![1, 2, 3, 4], vec![5, 6], own, five));
        // At an edge there is room made for it, as before.
        d.onto(2, five, 0.05, 0.45);
        assert_eq!((d.order("a"), d.order("b")), (vec![1, 3, 4], vec![2, 5, 6]));

        // A stack stays one, whichever of the two screens it is on.
        let mut d = two();
        d.onto(3, d.place(2), 0.5, 0.9);
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | 4");
        d.onto(3, d.place(5), 0.5, 0.45);
        assert_eq!((made(&d, "a"), d.order("b")), ("1 | (2 / 5) | 4".into(), vec![3, 6]));
        d.onto(6, d.place(2), 0.5, 0.45);
        assert_eq!((made(&d, "a"), d.order("b")), ("1 | (6 / 5) | 4".into(), vec![3, 2]));

        // One that the person has made large goes to the place that was shown.
        let mut d = two();
        let (own, five) = (d.place(2), d.place(5));
        let work = d.v.screens[1].work;
        (d.w(5).shape, d.w(5).place) = (Shape::Large, work);
        d.calm();
        d.onto(2, five, 0.5, 0.45);
        assert_eq!((d.place(2), d.place(5), d.w(5).shape), (five, own, Shape::Normal));

        // The other one is too wide for the place that it would get: there is room made, as at an edge.
        let mut d = two();
        let five = d.place(5);
        d.w(5).least = (2700, 200);
        d.calm();
        assert_eq!(hold(&mut d, 2, five, 0.5, 0.45).1, None);
        d.onto(2, five, 0.4, 0.45);
        assert_eq!((d.order("a"), d.order("b")), (vec![1, 3, 4], vec![2, 5, 6]));

        // A game covers the screen that it comes from: nothing goes there.
        let mut d = two();
        let area = d.v.screens[0].area;
        d.v.seen.push(Seen { kind: Kind::Never, shape: Shape::Full, place: area, ..win(9, 0) });
        d.calm();
        let five = d.place(5);
        assert_eq!(hold(&mut d, 2, five, 0.5, 0.45).1, None);

        // A key has said that it should float, while it was in hand. The places were shown.
        let mut d = two();
        let (own, five) = (d.place(2), d.place(5));
        hold(&mut d, 2, five, 0.05, 0.45);
        d.e.set_float(2, true);
        let p = (five.centre().0, five.centre().1 - 60);
        let to = rect(p.0 - 200, p.1 - 10, own.w, own.h);
        assert_eq!(d.e.preview(&Hand { place: to, large: false, pointer: p, shift: false }), Some(five));
        d.put(2, to);
        d.v.pointer = p;
        d.now += 50;
        d.e.drop(d.now, d.v.clone());
        d.calm();
        assert_eq!((d.place(2), d.place(5)), (five, own));

        // One that floats can still be moved about there.
        let mut d = two();
        d.does(|e| e.set_float(2, true));
        let five = d.place(5);
        assert_eq!(hold(&mut d, 2, five, 0.5, 0.45), (None, None));
    }
    #[test]
    fn a_guest_that_changes_places_is_at_home_there() {
        for guest_in_hand in [true, false] {
            let mut d = Desk::new();
            d.v.seen.extend([Seen { screen: 1, ..win(5, 3600) }, Seen { screen: 2, ..win(7, 7000) }]);
            d.on("a");
            d.on("b");
            d.on("c");
            // Its screen goes, and Windows puts it on one of the others.
            let all = d.v.screens.clone();
            d.v.screens.remove(2);
            let x = if guest_in_hand { 100 } else { 3600 };
            d.w(7).screen = usize::from(!guest_in_hand);
            d.put(7, rect(x, 100, 800, 600));
            d.calm();
            let (id, other) = if guest_in_hand { (7, 5) } else { (2, 7) };
            let (own, there) = (d.place(id), d.place(other));
            // The other one takes its time.
            d.stuck.insert(other);
            d.w(other).busy = true;
            let p = (there.centre().0, there.centre().1 - 60);
            d.look();
            d.e.grab(id, own);
            let to = rect(p.0 - 200, p.1 - 10, own.w, own.h);
            d.put(id, to);
            d.v.pointer = p;
            let s = d.e.scene(&Hand { place: to, large: false, pointer: p, shift: false });
            assert_eq!(both(&d.e, &s), (Some(there), Some(own)));
            d.now += 50;
            d.e.drop(d.now, d.v.clone());
            d.run();
            for _ in 0..3 {
                d.look();
                d.run();
            }
            d.stuck.clear();
            d.w(other).busy = false;
            d.calm();
            assert_eq!((d.place(id), d.place(other)), (there, own), "{guest_in_hand}");
            d.v.screens = all;
            d.calm();
            assert_eq!((d.place(id), d.place(other), d.order("c")), (there, own, vec![]), "{guest_in_hand}: it is back");
        }
    }
    #[test]
    fn a_click_on_a_title_changes_nothing() {
        let mut d = Desk::new();
        d.on("a");
        // Large, it covers the places of the others.
        let work = d.v.screens[0].work;
        d.w(1).shape = Shape::Large;
        d.w(1).place = work;
        d.calm();
        d.drag(1, work, d.e.wins[&3].asked.unwrap().centre());
        assert_eq!(d.order("a"), [1, 2, 3, 4]);
        // Neither does one on a window that there is no room for.
        d.w(1).shape = Shape::Normal;
        d.w(4).least = (3300, 0);
        d.calm();
        let four = d.place(4);
        d.drag(4, four, d.place(2).centre());
        assert_eq!((d.order("a"), d.place(4)), (vec![1, 2, 3], four));
    }
    #[test]
    fn the_keyboard_moves_between_windows_and_screens() {
        let mut d = Desk::new();
        d.v.seen.push(Seen { screen: 1, ..win(5, 3600) });
        d.on("a");
        d.on("b");
        d.does(|e| e.focus(Way::Right));
        assert_eq!(d.focus, Some(2));
        d.v.active = Some(4);
        d.does(|e| e.focus(Way::Right));
        assert_eq!(d.focus, Some(5), "over to the next screen");
        d.does(|e| e.swap(Way::Left));
        assert_eq!(d.order("a"), [1, 2, 4, 3]);
        d.does(|e| e.main());
        assert_eq!(d.order("a"), [4, 2, 1, 3]);
        d.does(|e| e.main());
        assert_eq!(d.order("a"), [2, 4, 1, 3]);
        let was = d.place(4).w;
        d.does(|e| e.size(true, true));
        assert_eq!(d.place(4).w, was + 137);
        d.does(|e| e.size(true, false));
        assert_eq!(d.place(4).w, was);
        d.does(|e| e.swap(Way::Right));
        d.does(|e| e.swap(Way::Right));
        d.does(|e| e.swap(Way::Right));
        assert_eq!((d.order("a"), d.order("b")), (vec![2, 1, 3, 5], vec![4]), "two change screens");
        // The bar is active: it means the window from before.
        d.v.active = Some(77);
        d.does(|e| e.set_float(e.active().unwrap(), true));
        assert!(d.order("b").is_empty());
        assert_eq!((d.e.floats(4), d.place(4)), (Some(true), rect(3440 + 1320, 48 + 396, 800, 600)), "as large as before, on its screen");
        d.does(|e| e.set_float(4, false));
        assert_eq!(d.order("b"), [4]);
    }
    #[test]
    fn a_window_that_floats_can_still_be_named_from_the_bar() {
        let mut d = Desk::new();
        d.on("a");
        d.does(|e| e.set_float(1, true));
        // The panel of the bar has the focus.
        d.v.active = Some(77);
        d.look();
        assert_eq!((d.e.active(), d.e.floats(1)), (Some(1), Some(true)));
        d.does(|e| e.set_float(e.active().unwrap(), false));
        assert!(d.order("a").contains(&1));
    }
    #[test]
    fn a_screen_that_comes_back_gets_its_windows_back() {
        let mut d = Desk::new();
        for (id, x) in [(5, 3600), (6, 4600)] {
            d.v.seen.push(Seen { screen: 1, ..win(id, x) });
        }
        d.on("a");
        d.on("b");
        let was: Vec<_> = d.v.seen.iter().map(|s| s.place).collect();
        // Windows puts them on another one.
        let all = d.v.screens.clone();
        d.v.screens.remove(1);
        d.v.seen.iter_mut().for_each(|s| s.screen = 0);
        d.put(5, rect(10, 60, 800, 600));
        d.put(6, rect(20, 70, 800, 600));
        d.calm();
        assert_eq!(d.order("a"), [1, 2, 3, 4, 5, 6]);
        // During sleep there may be none at all.
        let some = std::mem::take(&mut d.v.screens);
        d.look();
        assert!(d.e.steps().is_empty());
        d.v.screens = some;
        d.calm();
        d.v.screens = all;
        d.calm();
        assert_eq!((d.order("a"), d.order("b")), (vec![1, 2, 3, 4], vec![5, 6]));
        assert_eq!(d.v.seen.iter().map(|s| s.place).collect::<Vec<_>>(), was);
    }
    #[test]
    fn a_screen_that_was_gone_changes_nothing_for_good() {
        let mut d = Desk::new();
        for (id, x) in [(5, 3600), (6, 4600)] {
            d.v.seen.push(Seen { screen: 1, ..win(id, x) });
        }
        let first: Vec<_> = d.v.seen.iter().map(|s| s.place).collect();
        d.on("b");
        let (there, all) = (d.place(5), d.v.screens.clone());
        // The other one is not arranged.
        d.v.screens.remove(1);
        d.put(5, rect(10, 60, 1708, 1376));
        d.put(6, rect(20, 70, 1708, 1376));
        d.calm();
        assert_eq!((d.place(5).w, d.e.arranged()), (800, vec![]), "as large as it was, where one sees it");
        d.v.screens = all;
        d.w(5).screen = 0;
        d.calm();
        assert_eq!((d.place(5), d.order("b")), (there, vec![5, 6]));
        // It was gone for so short a time that nobody saw it, but Windows has moved everything.
        d.now += 60_000;
        d.put(5, rect(10, 60, 1708, 1376));
        d.e.shaken = true;
        d.look();
        d.run();
        d.e.shaken = false;
        d.calm();
        assert_eq!((d.place(5), d.order("b")), (there, vec![5, 6]));
        // Without any screen nothing is forgotten either.
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.e.see(d.now, View::default());
        assert_eq!(serde_json::to_string(&d.e.saved()).unwrap(), text);
        d.does(|e| e.set_on("b", false));
        assert_eq!(d.v.seen.iter().map(|s| s.place).collect::<Vec<_>>(), first);
        assert!(d.e.saved().windows.is_empty());
    }
    #[test]
    fn nothing_moves_while_somebody_holds_it_still() {
        let mut d = Desk::new();
        d.on("a");
        d.look();
        let (h, n) = (d.e.hold(d.now, 10), d.moves);
        let there = rect(3500, 60, 900, 900);
        d.put(2, there);
        d.look();
        d.e.set_order("a", &[4, 3]);
        assert!(d.e.steps().is_empty() && d.e.held());
        assert!(d.e.release(h) && !d.e.release(h));
        d.now += PATIENCE;
        d.calm();
        assert_eq!((d.order("a"), d.place(2), d.moves > n), (vec![4, 3, 1], there, true), "one that was put elsewhere stays there");
        // Switched off meanwhile, the windows stay where the other one puts them.
        d.look();
        let h = d.e.hold(d.now, 10);
        d.e.set_on("a", false);
        let was = d.place(4);
        d.look();
        d.run();
        d.e.release(h);
        d.calm();
        assert_eq!((d.place(4), d.rounded.len()), (was, 0));
        // Whoever forgets to let go does not stop it for ever.
        d.e.hold(d.now, 1_000_000);
        d.now += LONGEST_HOLD * 1000;
        d.look();
        assert!(!d.e.held());
    }
    #[test]
    fn after_a_crash_they_still_go_back_to_where_they_were() {
        let mut d = Desk::new();
        let was: Vec<_> = d.v.seen.iter().map(|s| s.place).collect();
        d.on("a");
        d.does(|e| e.set_layout("a", Layout::Main));
        d.does(|e| e.main());
        let (order, text) = (d.order("a"), serde_json::to_string(&d.e.saved()).unwrap());
        d.again(&text);
        d.e.see_screens(d.now, d.v.screens.clone());
        d.calm();
        assert_eq!((d.order("a"), d.e.layout("a")), (order, Layout::Main));
        assert_eq!(serde_json::to_string(&d.e.saved()).unwrap(), text);
        d.does(|e| e.set_on("a", false));
        assert_eq!(d.v.seen.iter().map(|s| s.place).collect::<Vec<_>>(), was);
    }
    #[test]
    fn new_windows_float_and_join_when_the_person_wants_it() {
        let mut d = Desk::new();
        d.on("a");
        let (n, was) = (d.moves, d.place(1));
        let own = win(5, 1300);
        d.v.seen.insert(0, own.clone());
        d.calm();
        assert_eq!((d.place(5), d.order("a"), d.moves, d.e.floating()), (own.place, vec![1, 2, 3, 4], n, vec![5]));
        // One that was arranged and comes back still is.
        d.w(2).shape = Shape::Away;
        d.calm();
        d.w(2).shape = Shape::Normal;
        d.w(3).here = false;
        d.calm();
        d.w(3).here = true;
        d.calm();
        assert_eq!((d.order("a"), d.place(1)), (vec![1, 2, 3, 4], was));
        // The key, and back: as large as it was.
        d.does(|e| e.set_float(5, false));
        assert_eq!((d.order("a"), d.e.floating()), (vec![1, 2, 3, 4, 5], vec![]));
        d.does(|e| e.set_float(5, true));
        assert_eq!((d.order("a"), d.place(5)), (vec![1, 2, 3, 4], own.place));
        // Its program starts anew.
        d.does(|e| e.set_float(5, false));
        d.v.seen.retain(|s| s.id != 5);
        d.calm();
        d.now += SWAP;
        d.v.seen.insert(0, win(6, 1300));
        d.calm();
        assert_eq!(d.e.floating(), [6]);
        // Off and on again, all that are there take part.
        d.does(|e| e.set_on("a", false));
        d.on("a");
        assert!(d.order("a").contains(&6) && d.e.floating().is_empty());
        // From where nobody arranges anything, not by hand.
        d.v.seen.push(Seen { screen: 1, ..win(7, 3600) });
        d.calm();
        d.put(7, rect(300, 300, 800, 600));
        d.calm();
        assert_eq!((d.e.floating(), d.place(7)), (vec![7], rect(300, 300, 800, 600)));
        d.does(|e| e.set_on("b", true));
        d.put(7, rect(3700, 300, 800, 600));
        d.calm();
        assert!(d.order("b").is_empty(), "it still floats");
        d.e.wants.join = true;
        d.v.seen.push(Seen { screen: 1, ..win(8, 3600) });
        d.calm();
        assert_eq!(d.order("b"), [8]);
    }
    #[test]
    fn one_window_in_the_place_of_another_takes_its_place() {
        let mut d = Desk::new();
        for (i, s) in d.v.seen.iter_mut().enumerate() {
            s.pid = 10 + i as u32;
        }
        d.on("a");
        let there = d.place(2);
        d.v.seen.retain(|s| s.id != 2);
        d.v.seen.push(Seen { pid: 11, ..win(20, 1000) });
        d.calm();
        assert_eq!((d.order("a"), d.place(20)), (vec![1, 20, 3, 4], there));
        // One of another program does not, nor one that comes later.
        d.v.seen.retain(|s| s.id != 20);
        d.v.seen.push(Seen { pid: 99, ..win(21, 1000) });
        d.calm();
        d.now += SWAP;
        d.v.seen.push(Seen { pid: 11, ..win(22, 1000) });
        d.calm();
        assert_eq!((d.order("a"), d.e.floating()), (vec![1, 3, 4], vec![21, 22]));
    }
    #[test]
    fn after_a_restart_each_is_as_it_was() {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 300));
        d.w(4).shape = Shape::Away;
        d.calm();
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        // One is opened while we are away.
        d.v.seen.push(win(6, 500));
        d.w(4).shape = Shape::Normal;
        d.again(&text);
        d.calm();
        assert_eq!((d.order("a"), d.e.floating()), (vec![1, 2, 3, 4], vec![5, 6]));
        // Windows itself was started anew: nobody is there from before, and all that are there take part.
        d.v.seen = vec![Seen { pid: 70, ..win(1, 100) }, Seen { pid: 71, ..win(40, 900) }];
        d.again(&text);
        d.calm();
        assert_eq!((d.order("a").len(), d.e.floating()), (2, vec![]));
        // What an older version has written down.
        d.again(r#"{"screens":{"a":{"on":true,"order":[1]}},"windows":[{"id":1,"pid":70,"before":{"outer":{"x":1,"y":2,"w":3,"h":4},"large":false}}]}"#);
        d.calm();
        assert_eq!((d.order("a"), d.e.floating()), (vec![1], vec![40]));
    }
    #[test]
    fn a_program_that_leaves_the_list_stays_as_it_is_until_it_is_arranged() {
        let mut d = Desk::new();
        d.w(1).kind = Kind::Listed;
        d.w(2).kind = Kind::Listed;
        d.on("a");
        assert_eq!((d.order("a"), d.e.floating()), (vec![3, 4], vec![1, 2]));
        // To move it about never arranges it. With Shift it does.
        assert_eq!(d.onto(1, d.place(3), 0.1, 0.5), None);
        d.v.shift = true;
        assert!(d.onto(1, d.place(3), 0.2, 0.5).is_some());
        assert_eq!(d.order("a"), [1, 3, 4]);
        d.v.shift = false;
        d.does(|e| e.set_float(1, true));
        d.w(1).kind = Kind::Tile;
        d.w(2).kind = Kind::Tile;
        d.does(|e| e.set_float(1, false));
        assert_eq!((d.order("a"), d.e.floating()), (vec![1, 3, 4], vec![2]));
    }
    #[test]
    fn where_a_floating_window_is_dropped_says_what_becomes_of_it() {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 1300));
        d.calm();
        let two = d.place(2);
        // Over the middle it stays, and so it does with Shift.
        assert_eq!((d.onto(5, two, 0.5, 0.5), d.order("a")), (None, vec![1, 2, 3, 4]));
        d.v.shift = true;
        assert_eq!((d.onto(5, two, 0.1, 0.5), d.order("a")), (None, vec![1, 2, 3, 4]));
        d.v.shift = false;
        // To change its size is not to drop it.
        let r = d.place(5);
        assert_eq!(d.drag(5, rect(r.x, r.y, r.w + 300, r.h), (r.right() + 300, r.y + 300)), None);
        assert_eq!((d.order("a").len(), d.place(5).w), (4, r.w + 300));
        let p = d.onto(5, two, 0.2, 0.5);
        assert_eq!((d.order("a"), p), (vec![1, 5, 2, 3, 4], Some(d.place(5))));
        // With Shift an arranged one floats where it is dropped.
        d.v.shift = true;
        let r = d.place(5);
        assert_eq!(d.onto(5, d.place(4), 0.5, 0.5), None);
        assert_eq!((d.order("a"), d.e.floating(), d.place(5).w, d.rounded.contains(&5)), (vec![1, 2, 3, 4], vec![5], r.w, false));
        d.v.shift = false;
        d.onto(5, d.place(2), 0.8, 0.5);
        assert_eq!(d.order("a"), [1, 2, 5, 3, 4]);
        // Esc puts it back before it is let go of, wherever the pointer is. A terminal is a little smaller than its place.
        d.w(5).place.h -= 15;
        d.calm();
        let r = d.place(5);
        assert_eq!((d.drag(5, r, d.place(1).centre()), d.order("a")), (None, vec![1, 2, 5, 3, 4]));
        // In a stack before and after are above and below.
        d.does(|e| e.set_layout("a", Layout::Main));
        d.does(|e| e.set_float(5, true));
        d.onto(5, d.place(2), 0.9, 0.05);
        assert_eq!(d.order("a"), [1, 5, 2, 3, 4]);
        d.does(|e| e.set_float(5, true));
        d.onto(5, d.place(2), 0.1, 0.9);
        assert_eq!(d.order("a"), [1, 2, 5, 3, 4]);
        // Onto a screen where nothing is yet, and thrown at the top, where Windows makes it large.
        d.does(|e| e.set_on("b", true));
        d.v.shift = false;
        d.does(|e| e.set_float(5, true));
        d.look();
        d.e.grab(5, d.place(5));
        let work = d.v.screens[1].work;
        (d.w(5).screen, d.w(5).shape, d.w(5).place) = (1, Shape::Large, work);
        d.v.pointer = (work.x + 10, 0);
        d.now += 50;
        d.e.drop(d.now, d.v.clone());
        d.run();
        d.calm();
        assert_eq!((d.order("b"), d.place(5), d.w(5).shape), (vec![5], work.inset(8), Shape::Normal));
    }
    /// Numbers that are the same each time.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n.max(1)
        }
    }
    /// The arranged windows of a screen fill it, with the gap and no hole.
    fn is_whole(d: &Desk, key: &str, what: &str) {
        let s = d.v.screens.iter().find(|s| s.key == key).unwrap();
        let gap = (d.e.wants.gap as f32 * s.scale).round() as i32;
        let all: Vec<Rect> = d.order(key).iter().map(|id| d.e.wins[id].asked.unwrap()).collect();
        let area: i64 = all.iter().map(|r| i64::from(r.w + gap) * i64::from(r.h + gap)).sum();
        assert!(all.is_empty() || area == i64::from(s.work.w - gap) * i64::from(s.work.h - gap), "{what}: {all:?}");
        for (i, a) in all.iter().enumerate() {
            assert!(s.work.inset(gap).covers(a), "{what}: {all:?}");
            assert!(all[i + 1..].iter().all(|b| (b.x - a.right()).max(a.x - b.right()).max(b.y - a.bottom()).max(a.y - b.bottom()) >= gap), "{what}: {all:?}");
        }
    }
    #[test]
    fn the_preview_is_what_happens() {
        let (mut dice, mut shown, mut stayed, mut by_hand, mut deep, mut swapped, mut outs, mut both) = (Dice(7), 0, 0, 0, 0, 0, 0, 0);
        let mut closed = 0;
        for round in 0..4000 {
            let mut d = Desk::new();
            if round % 3 == 0 {
                // One that is higher than wide.
                (d.v.screens[2].area.h, d.v.screens[2].work.h) = (4200, 4152);
            }
            // Many small ones on one screen, which end up deep in each other.
            let close = round % 5 == 0;
            if round % 4 == 1 {
                // Where there is enough for all, everybody has it.
                d.e.wants.comfort = SMALL;
            }
            d.e.wants.gap = [0, 8, 24][dice.roll(3)];
            d.v.seen = (1..=1 + dice.roll(8) as Id)
                .map(|id| {
                    let screen = dice.roll(3);
                    let mut w = win(id, d.v.screens[screen].work.x + dice.roll(1700) as i32);
                    (w.screen, w.least) = (screen, (200 + 300 * dice.roll(4) as i32, 90 + 150 * dice.roll(4) as i32));
                    w.kind = [Kind::Tile, Kind::Tile, Kind::Tile, Kind::Listed][dice.roll(4)];
                    w.shape = [Shape::Normal, Shape::Normal, Shape::Normal, Shape::Large, Shape::Away][dice.roll(5)];
                    if close {
                        (w.screen, w.least, w.kind) = (0, (200, 90), Kind::Tile);
                    }
                    w
                })
                .collect();
            for key in ["a", "b", "c"] {
                if dice.roll(4) > 0 {
                    d.on(key);
                    d.does(|e| e.set_layout(key, crate::layout::LAYOUTS[dice.roll(5)].0));
                }
            }
            let n = d.v.seen.len();
            for _ in 0..dice.roll(3) {
                let id = 1 + dice.roll(n) as Id;
                d.does(|e| e.set_float(id, true));
            }
            // One after the other, so that stacks grow in each other.
            for turn in 0..1 + dice.roll(if close { 14 } else { 5 }) {
                let id = 1 + dice.roll(n) as Id;
                match dice.roll(12) {
                    0 => {
                        d.v.active = Some(id);
                        d.does(|e| {
                            e.stack();
                        });
                    }
                    1 if d.w(id).shape == Shape::Normal => {
                        d.w(id).shape = Shape::Away;
                        d.calm();
                    }
                    _ => {}
                }
                if d.w(id).shape == Shape::Away {
                    continue;
                }
                d.w(id).shape = Shape::Normal;
                d.calm();
                d.v.shift = dice.roll(6) == 0;
                // Rather at one of the edges of a window than just anywhere.
                let over = 1 + dice.roll(n) as Id;
                let mut p = (dice.roll(9440) as i32, dice.roll(1440) as i32);
                if let Some(r) = d.e.wins[&over].asked.filter(|_| dice.roll(4) > 0) {
                    p = [(r.x + 70, r.centre().1), (r.right() - 70, r.centre().1), (r.centre().0, r.y + 20), (r.centre().0, r.bottom() - 20), r.centre()][dice.roll(5)];
                }
                if dice.roll(12) == 0 {
                    p = super::out(&d.v.screens[dice.roll(3)]).centre();
                }
                let r = d.place(id);
                let to = rect(p.0 - r.w / 3, p.1 - 10, r.w, r.h);
                let on = d.v.screens.iter().find(|s| s.area.has(p)).unwrap().clone();
                let had: Vec<Id> = d.order(&on.key).into_iter().filter(|i| *i != id).collect();
                let from = d.e.wins[&id].spot().to_string();
                let asked: HashMap<Id, Option<Rect>> = d.e.wins.iter().map(|(i, w)| (*i, w.asked)).collect();
                let before = d.e.wins[&id].before.map(|b| (b.outer, d.e.wins[&id].scale));
                let seen = d.drag(id, to, p);
                let what = format!("round {round}.{turn}: {id} to {p:?} on {}", on.key);
                assert!(settled(d.place(id), seen.unwrap_or(to), on.scale), "{what}: {seen:?} and {:?}", d.place(id));
                let hot = d.scene.as_ref().and_then(|s| s.on[0].out).is_some_and(|o| o.hot);
                assert_eq!(d.e.is_arranged(id), seen.is_some() && !hot, "{what}");
                if hot {
                    let (own, scale) = before.unwrap();
                    assert_eq!((d.place(id), &d.e.wins[&id].home), (sized(own, scale, on.scale).centred(&on.work), &on.key), "{what}");
                    outs += 1;
                }
                // All that was drawn is so, and nothing was left out.
                for s in d.scene.iter().flat_map(|s| &s.on).filter(|s| !s.spots.is_empty()) {
                    let key = d.v.screens.iter().find(|x| x.work == s.work).unwrap().key.clone();
                    for spot in &s.spots {
                        assert!(settled(d.place(spot.id), spot.place, s.scale), "{what}: {spot:?} and {:?}", d.place(spot.id));
                        let role = if asked[&spot.id] == Some(spot.place) { Role::Stays } else { Role::Moves };
                        assert_eq!(spot.role, if spot.id == id { Role::Hand } else { role }, "{what}");
                    }
                    let (mut drawn, mut there): (Vec<Id>, _) = (s.spots.iter().map(|s| s.id).filter(|i| !hot || *i != id).collect(), d.order(&key));
                    drawn.sort_unstable();
                    there.sort_unstable();
                    assert_eq!(drawn, there, "{what} on {key}");
                    assert!(s.hints.is_empty(), "{what}");
                }
                // One that floats now leaves its room to the others, and that was to be seen too.
                if let (true, None, false, Some(s)) = (asked[&id].is_some(), seen, d.e.is_arranged(id), &d.scene) {
                    let all: Vec<&Spot> = s.on.iter().flat_map(|s| &s.spots).collect();
                    assert!(d.order(&from).iter().all(|i| all.iter().any(|s| s.id == *i)), "{what}");
                    closed += usize::from(all.iter().any(|s| s.role == Role::Moves));
                }
                both += usize::from(d.scene.as_ref().is_some_and(|s| s.on.len() > 1));
                let gone: Vec<Id> = had.into_iter().filter(|i| !d.order(&on.key).contains(i)).collect();
                match (&gone[..], d.other) {
                    ([], None) => {}
                    ([o], Some(r)) => {
                        let scale = d.v.screens.iter().find(|s| s.key == from).unwrap().scale;
                        assert!(from != on.key && d.order(&from).contains(o) && settled(d.place(*o), r, scale), "{what}: {o} to {r:?}, {:?}", d.place(*o));
                        swapped += 1;
                    }
                    all => panic!("{what}: {all:?}"),
                }
                ["a", "b", "c"].iter().for_each(|k| is_whole(&d, k, &what));
                if seen.is_some() {
                    shown += 1
                } else {
                    stayed += 1
                }
                let made = d.e.made(&on.key).filter(|_| d.e.layout(&on.key) == Layout::Hand).map(crate::tree::tests::text);
                by_hand += usize::from(made.is_some());
                deep += usize::from(made.is_some_and(|m| m.split(')').any(|m| m.matches('(').count() > 1)));
            }
        }
        println!("{shown} shown, {stayed} not, {by_hand} by hand, {deep} of them deep, {swapped} changed places between screens, {outs} let go of to float, {both} on two screens, {closed} left to the others");
        assert!(
            shown > 3000 && stayed > 1000 && by_hand > 1000 && deep > 100 && swapped > 100 && outs > 100 && both > 100 && closed > 100,
            "{shown} {stayed} {by_hand} {deep} {swapped} {outs} {both}"
        );
    }
    fn made(d: &Desk, key: &str) -> String {
        assert_eq!(d.e.layout(key), Layout::Hand);
        crate::tree::tests::text(d.e.made(key).unwrap())
    }
    /// 1 | (2 / 5) | 3 | 4, with 5 dropped at the lower edge of 2.
    fn stacked() -> Desk {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 1300));
        d.calm();
        assert!(d.onto(5, d.place(2), 0.5, 0.95).is_some());
        d
    }
    #[test]
    fn a_window_dropped_above_or_below_another_shares_its_place() {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 1300));
        d.v.seen.push(win(6, 1300));
        d.calm();
        let (one, two, three) = (d.place(1), d.place(2), d.place(3));
        let p = d.onto(5, two, 0.5, 0.95);
        assert_eq!((made(&d, "a").as_str(), p), ("1 | (2 / 5) | 3 | 4", Some(d.place(5))));
        assert_eq!((d.place(2), d.place(5)), (Rect { h: 684, ..two }, Rect { y: two.y + 692, h: 684, ..two }));
        assert_eq!((d.place(1), d.place(3)), (one, three), "the others stay");
        // A third one between them, and beside one of a stack.
        let p = d.onto(6, d.place(5), 0.5, 0.05);
        assert_eq!((made(&d, "a").as_str(), p, d.order("a")), ("1 | (2 / 6 / 5) | 3 | 4", Some(d.place(6)), vec![1, 2, 6, 5, 3, 4]));
        assert_eq!((d.place(2).h, d.place(6).h, d.place(5).h), (453, 454, 453));
        d.w(5).least = (100, 100);
        d.w(1).least = (100, 100);
        d.onto(1, d.place(5), 0.95, 0.5);
        assert_eq!(made(&d, "a"), "(2 / 6 / (5 | 1)) | 3 | 4");
        // The middle: two change places. And out again, beside the stack, by an edge of a column.
        d.onto(3, d.place(6), 0.5, 0.5);
        assert_eq!(made(&d, "a"), "(2 / 3 / (5 | 1)) | 6 | 4");
        d.onto(1, d.place(6), 0.05, 0.5);
        assert_eq!(made(&d, "a"), "(2 / 3 / 5) | 1 | 6 | 4");
        // One that floats is moved about over the middle, and one that is taken away leaves its room to the stack.
        d.v.shift = true;
        d.onto(3, d.place(6), 0.5, 0.5);
        d.v.shift = false;
        assert_eq!((d.e.floating(), d.place(2).h, d.place(5).h), (vec![3], 684, 684));
        assert_eq!(d.onto(3, d.place(6), 0.5, 0.5), None);
    }
    #[test]
    fn a_layout_stays_as_long_as_it_can_say_the_same() {
        let mut d = Desk::new();
        d.on("a");
        d.does(|e| e.set_layout("a", Layout::Main));
        d.onto(4, d.place(2), 0.5, 0.05);
        assert_eq!((d.e.layout("a"), d.order("a"), d.e.made("a")), (Layout::Main, vec![1, 4, 2, 3], None));
        let one = d.place(1);
        d.onto(3, one, 0.5, 0.95);
        assert_eq!(made(&d, "a"), "(1 / 3) | (4 / 2)");
        assert_eq!((d.place(1).w, d.place(3).w), (one.w, one.w), "the shares of the layout go on");
        // Another one, and back.
        let was = d.place(3);
        d.does(|e| e.set_layout("a", Layout::Grid));
        d.does(|e| e.set_layout("a", e.next_layout("a")));
        assert_eq!(d.e.layout("a"), Layout::Spiral);
        d.does(|e| e.set_layout("a", e.next_layout("a")));
        assert_eq!((made(&d, "a").as_str(), d.place(3)), ("(1 / 3) | (4 / 2)", was));
        // Nothing is left of it, and it is the layout from before.
        d.v.seen.retain(|s| s.id == 3);
        d.now += SWAP;
        d.calm();
        d.calm();
        assert_eq!((d.e.layout("a"), d.e.made("a"), d.place(3).w), (Layout::Spiral, None, 3424));
    }
    #[test]
    fn a_stack_on_one_virtual_desktop_leaves_the_others_as_they_are() {
        for layout in [Layout::Columns, Layout::Main, Layout::Middle, Layout::Grid, Layout::Spiral] {
            let mut d = Desk::joining();
            d.v.seen.extend([win(5, 100), win(6, 900), win(7, 1700), win(8, 100), win(9, 900), win(10, 1700)]);
            let desks: [&[Id]; 3] = [&[1, 2, 3, 4], &[5, 6, 7], &[8, 9, 10]];
            let go = |d: &mut Desk, to: usize| {
                d.v.seen.iter_mut().for_each(|s| s.here = desks[to].contains(&s.id));
                d.calm();
            };
            go(&mut d, 0);
            d.e.set_on("a", true);
            d.does(|e| e.set_layout("a", layout));
            go(&mut d, 1);
            go(&mut d, 2);
            go(&mut d, 0);
            let was = |d: &Desk, ids: &[Id]| ids.iter().map(|id| d.place(*id)).collect::<Vec<_>>();
            let (one, three) = (was(&d, desks[0]), was(&d, desks[2]));
            go(&mut d, 1);
            // Into a stack of three, which no layout says like this.
            d.v.active = Some(5);
            d.onto(6, d.place(5), 0.5, 0.95);
            d.onto(7, d.place(6), 0.5, 0.95);
            assert_eq!(d.e.layout("a"), Layout::Hand, "{layout:?}");
            let two = was(&d, desks[1]);
            go(&mut d, 0);
            assert_eq!(was(&d, desks[0]), one, "{layout:?}");
            go(&mut d, 2);
            assert_eq!(was(&d, desks[2]), three, "{layout:?}");
            // Neither does somebody who says how this one should be.
            let tree: Tree = serde_json::from_str(r#"{"across":false,"parts":[[1,8],[1,{"across":true,"parts":[[1,9],[1,10]]}]]}"#).unwrap();
            d.does(|e| e.set_made("a", tree));
            assert_eq!((d.place(8).w, d.place(9).y), (3424, d.place(10).y));
            go(&mut d, 0);
            assert_eq!(was(&d, desks[0]), one, "{layout:?}");
            go(&mut d, 1);
            assert_eq!(was(&d, desks[1]), two, "{layout:?}");
        }
    }
    #[test]
    fn the_edges_are_as_wide_for_a_floating_window_as_for_an_arranged_one() {
        // By its title, near the lower edge of a high column.
        let mut d = Desk::new();
        d.on("a");
        d.onto(1, d.place(3), 0.5, 0.8);
        assert_eq!(made(&d, "a"), "2 | (3 / 1) | 4");
        let mut d = Desk::new();
        d.on("a");
        d.onto(1, d.place(3), 0.5, 0.08);
        assert_eq!(made(&d, "a"), "2 | (1 / 3) | 4");
        let mut d = Desk::new();
        d.on("a");
        d.onto(1, d.place(3), 0.5, 0.45);
        assert_eq!((d.order("a"), d.e.layout("a")), (vec![3, 2, 1, 4], Layout::Columns), "the middle still swaps");
        d.v.seen.push(win(5, 1300));
        d.calm();
        let (three, r) = (d.place(3), d.place(5));
        for y in [125, 200, 700, 1050] {
            let at = (three.centre().0, three.y + y);
            assert_eq!(d.drag(5, rect(at.0 - 300, at.1 - 12, r.w, r.h), at), None, "{y}");
        }
        assert!(d.onto(5, three, 0.5, 0.8).is_some_and(|p| p.y > three.y + 600));
        d.does(|e| e.set_float(5, true));
        let at = (three.centre().0, three.y + 115);
        assert!(d.drag(5, rect(at.0 - 300, at.1 - 12, r.w, r.h), at).is_some_and(|p| p.y == three.y));
        // On a wide one it is 240 pixels at the sides, times the scale.
        for (id, arranged) in [(6, false), (7, true)] {
            for (key, x, k) in [("b", 3440, 1.0), ("c", 6880, 1.5)] {
                let mut d = Desk::new();
                let screen = if key == "b" { 1 } else { 2 };
                d.v.seen.extend([Seen { screen, ..win(9, x + 300) }, Seen { screen, ..win(id, x + 1300) }]);
                d.on("a");
                d.on(key);
                d.does(|e| e.set_layout(key, Layout::Main));
                d.does(|e| e.set_float(id, !arranged));
                let (r, own) = (d.place(9), d.place(id));
                for (at, some) in [(240.0 * k - 4.0, true), (240.0 * k + 4.0, false)] {
                    let p = (r.x + at as i32, r.centre().1);
                    d.look();
                    d.e.grab(id, own);
                    d.e.preview(&Hand { place: rect(p.0 - 200, p.1 - 10, own.w, own.h), large: false, pointer: p, shift: false });
                    let side = d.e.dragging.unwrap().zone.unwrap().side;
                    assert_eq!(side, some.then_some(Way::Left), "{key} {arranged} {at}");
                }
            }
        }
    }
    #[test]
    fn what_is_done_in_another_layout_leaves_by_hand_alone() {
        let mut d = stacked();
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.does(|e| e.go(1, Way::Right, false));
        d.v.active = Some(4);
        d.does(|e| e.main());
        assert_eq!(d.order("a")[0], 4);
        d.does(|e| e.set_layout("a", Layout::Hand));
        assert_eq!(made(&d, "a"), "1 | (2 / 5) | 3 | 4");
    }
    #[test]
    fn there_and_back_beside_a_stack_changes_nothing() {
        for id in [2, 5] {
            let mut d = stacked();
            d.does(|e| e.go(id, Way::Left, false));
            d.does(|e| e.go(id, Way::Right, false));
            assert_eq!(made(&d, "a"), "1 | (2 / 5) | 3 | 4");
            d.v.active = Some(id);
            d.does(|e| e.swap(Way::Right));
            d.does(|e| e.swap(Way::Left));
            assert_eq!(made(&d, "a"), "1 | (2 / 5) | 3 | 4");
        }
    }
    #[test]
    fn one_that_is_named_and_maximised_stays_so_and_has_its_place() {
        let mut d = Desk::new();
        d.v.seen.truncate(2);
        d.look();
        let h = d.e.hold(d.now, 10);
        let work = d.v.screens[0].work;
        d.v.seen.push(Seen { shape: Shape::Large, place: work, ..win(5, 300) });
        d.look();
        d.e.set_on("a", true);
        d.e.set_order("a", &[1, 5, 2]);
        d.e.release(h);
        d.calm();
        assert_eq!((d.w(5).shape, d.place(5), d.order("a")), (Shape::Large, work, vec![1, 5, 2]));
        d.w(5).shape = Shape::Normal;
        d.calm();
        assert_eq!((d.place(5).x, d.place(5).w), (d.place(1).right() + 8, d.place(1).w));
    }
    #[test]
    fn at_the_far_edges_a_window_gets_the_full_height() {
        let mut d = stacked();
        d.onto(1, d.place(2), 0.5, 0.05);
        assert_eq!(made(&d, "a"), "(1 / 2 / 5) | 3 | 4");
        let one = d.place(1);
        // A little further in it goes beside one of the stack.
        d.w(1).least = (100, 100);
        d.w(5).least = (100, 100);
        let at = (one.x + 60, d.place(1).centre().1);
        let r = d.place(5);
        assert_eq!(d.drag(5, rect(at.0 - 9, at.1 - 9, r.w, r.h), at).unwrap().h, d.place(1).h);
        assert_eq!(made(&d, "a"), "((5 | 1) / 2) | 3 | 4");
        let r = d.place(5);
        let p = d.drag(5, rect(-300, 500, r.w, r.h), (3, 510)).unwrap();
        assert_eq!((made(&d, "a").as_str(), p.x, p.h), ("5 | (1 / 2) | 3 | 4", 8, 1376));
        let r = d.place(1);
        d.drag(1, rect(3000, 500, r.w, r.h), (3420, 510));
        assert_eq!(made(&d, "a"), "5 | 2 | 3 | 4 | 1");
        // On a screen that is higher than wide it is above and below.
        let mut d = Desk::new();
        (d.v.screens[0].area, d.v.screens[0].work) = (rect(0, -1000, 3440, 4440), rect(0, -952, 3440, 4392));
        d.on("a");
        d.onto(2, d.place(3), 0.95, 0.5);
        assert_eq!(made(&d, "a"), "1 / (3 | 2) / 4");
        d.drag(2, rect(900, -940, 800, 600), (1700, -940));
        assert_eq!((d.order("a"), d.place(2).w), (vec![2, 1, 3, 4], 3424));
    }
    #[test]
    fn a_hand_that_shakes_does_not_make_the_preview_flicker() {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 1300));
        d.calm();
        let (two, r) = (d.place(2), d.place(5));
        d.look();
        d.e.grab(5, r);
        let mut at = |x: i32, y: i32| d.e.preview(&Hand { place: rect(x - 200, y - 10, r.w, r.h), large: false, pointer: (x, y), shift: false });
        let (x, border) = (two.centre().0, two.y + ABOVE as i32);
        assert_eq!(at(x, border + 3), None);
        assert_eq!(at(x, border - 3), None, "still in the middle");
        let above = at(x, border - 13);
        assert_eq!(above.map(|p| (p.y, p.h)), Some((two.y, 684)));
        assert_eq!((at(x, border + 3), at(x, border + 11), at(x, border + 13)), (above, above, None));
        // From one edge to the other around a corner.
        let up = at(two.x + 60, two.y + 5);
        assert_eq!((up, at(two.x + 50, two.y + 20)), (above, above));
        let left = at(two.x + 40, two.y + 40);
        assert_eq!(left.map(|p| p.h), Some(1376));
        assert_eq!(at(two.x + 50, two.y + 30), left);
        // What was shown last is what happens.
        let p = (two.x + 50, two.y + 30);
        d.v.pointer = p;
        d.put(5, rect(p.0 - 200, p.1 - 10, r.w, r.h));
        d.now += 50;
        d.e.drop(d.now, d.v.clone());
        d.calm();
        assert_eq!((Some(d.place(5)), d.order("a")), (left, vec![1, 5, 2, 3, 4]));
    }
    #[test]
    fn what_was_made_by_hand_stays_whatever_the_windows_do() {
        let mut d = stacked();
        // An edge within the stack, and one of the whole stack.
        let (two, five) = (d.place(2), d.place(5));
        d.drag(2, Rect { h: two.h + 200, ..two }, (two.x + 300, two.bottom() + 200));
        assert_eq!((d.place(2).h, d.place(5).h, d.place(5).bottom()), (two.h + 200, five.h - 200, five.bottom()));
        let five = d.place(5);
        d.drag(5, Rect { w: five.w + 150, ..five }, (five.right() + 150, five.y + 100));
        assert_eq!((d.place(2).w, d.place(5).w), (two.w + 150, two.w + 150));
        let ids = [1, 2, 3, 4, 5];
        let now = |d: &Desk| ids.map(|id| d.place(id));
        let was = now(&d);
        // Minimised, and back.
        for id in ids {
            d.w(id).shape = Shape::Away;
            d.calm();
            if id == 2 {
                assert_eq!((d.place(5).y, d.place(5).h), (two.y, 1376), "its room is for its stack");
            }
            d.w(id).shape = Shape::Normal;
            d.calm();
            assert_eq!(now(&d), was, "{id}");
        }
        // Floating, and arranged again.
        d.does(|e| e.set_float(5, true));
        assert_eq!(d.place(2).h, 1376);
        d.does(|e| e.set_float(5, false));
        assert_eq!(now(&d), was);
        // One opens, is arranged, and closes.
        d.v.seen.push(win(6, 1300));
        d.calm();
        assert_eq!(now(&d), was);
        d.does(|e| e.set_float(6, false));
        assert_eq!((made(&d, "a").as_str(), d.place(6).h), ("1 | (2 / 5) | 3 | (4 / 6)", 684));
        d.v.seen.retain(|s| s.id != 6);
        d.calm();
        assert_eq!(now(&d), was);
        // Another virtual desktop, off and on, and this module started again.
        d.v.seen.iter_mut().for_each(|s| s.here = false);
        d.calm();
        d.v.seen.iter_mut().for_each(|s| s.here = true);
        d.calm();
        d.does(|e| e.set_on("a", false));
        d.on("a");
        assert_eq!(now(&d), was);
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.again(&text);
        d.calm();
        assert_eq!((now(&d), serde_json::to_string(&d.e.saved()).unwrap()), (was, text));
        // The screen goes, and comes back.
        d.v.seen.push(Seen { screen: 1, ..win(7, 3600) });
        d.v.seen.push(Seen { screen: 1, ..win(8, 4600) });
        d.on("b");
        d.onto(8, d.place(7), 0.5, 0.95);
        assert_eq!(made(&d, "b"), "7 / 8");
        let (all, there) = (d.v.screens.clone(), [d.place(7), d.place(8)]);
        d.v.screens.remove(0);
        for id in ids {
            d.put(id, rect(3500 + 10 * id as i32, 60, 800, 600));
        }
        d.v.seen.iter_mut().for_each(|s| s.screen = 0);
        d.calm();
        assert_eq!(made(&d, "b"), "(7 / 8) | 1 | 2 | 3 | 4 | 5");
        d.v.screens = all;
        d.v.seen.iter_mut().for_each(|s| s.screen = 1);
        d.calm();
        assert_eq!((now(&d), [d.place(7), d.place(8)]), (was, there));
        // To another screen by hand: the stack there grows, and here it has gone.
        d.onto(5, d.place(8), 0.5, 0.05);
        assert_eq!((made(&d, "a").as_str(), made(&d, "b").as_str()), ("1 | 2 | 3 | 4", "7 / 5 / 8"));
        // It is turned.
        d.v.screens[1].area.h = 5000;
        d.v.screens[1].work.h = 4952;
        d.calm();
        assert_eq!(made(&d, "b"), "7 | 5 | 8");
    }
    #[test]
    fn one_in_the_place_of_another_is_in_its_stack() {
        let mut d = stacked();
        let there = d.place(5);
        d.v.seen.retain(|s| s.id != 5);
        d.look();
        d.run();
        d.v.seen.push(win(20, 1000));
        d.calm();
        assert_eq!((made(&d, "a").as_str(), d.place(20)), ("1 | (2 / 20) | 3 | 4", there));
    }
    #[test]
    fn the_keyboard_knows_stacks() {
        let mut d = Desk::new();
        d.v.seen.push(Seen { screen: 1, ..win(5, 3600) });
        d.on("a");
        d.on("b");
        d.v.active = Some(3);
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | 4");
        for (from, way, to) in [(3, Way::Up, 2), (2, Way::Down, 3), (3, Way::Left, 1), (2, Way::Right, 4), (4, Way::Right, 5)] {
            d.v.active = Some(from);
            d.does(|e| e.focus(way));
            assert_eq!(d.focus, Some(to), "{from} {way:?}");
        }
        d.v.active = Some(3);
        d.does(|e| e.swap(Way::Up));
        assert_eq!(made(&d, "a"), "1 | (3 / 2) | 4");
        let was = d.place(3);
        d.does(|e| e.size(false, true));
        assert_eq!((d.place(3).h, d.place(2).h), (was.h + 55, was.h - 55));
        d.does(|e| e.even("a"));
        assert_eq!(d.place(3), was);
        // A second one joins, and both go out again.
        d.v.active = Some(4);
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "1 | (3 / 4 / 2)", "under the first of those that are as near");
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "1 | (3 / 2) | 4");
        d.v.active = Some(1);
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "(3 / 1 / 2) | 4", "nothing is on its left");
        // The keys of Windows: beside, over to the next screen, large, and minimised.
        d.does(|e| e.go(1, Way::Right, false));
        assert_eq!(made(&d, "a"), "(3 / 4 / 2) | 1");
        d.does(|e| e.go(1, Way::Right, false));
        assert_eq!((made(&d, "a").as_str(), d.order("b")), ("3 / 4 / 2", vec![1, 5]));
        d.does(|e| e.go(1, Way::Left, false));
        assert_eq!((made(&d, "a").as_str(), d.place(1).h), ("(3 / 4 / 2) | 1", 1376), "with the full height");
        let was = d.place(4);
        d.does(|e| e.go(4, Way::Up, false));
        assert_eq!(d.w(4).shape, Shape::Large);
        d.does(|e| e.go(4, Way::Down, false));
        assert_eq!((d.w(4).shape, d.place(4)), (Shape::Normal, was));
        d.does(|e| e.go(4, Way::Down, false));
        d.calm();
        assert_eq!((d.w(4).shape, d.place(3).h), (Shape::Away, 684));
        // On a high screen they stack across.
        let mut d = Desk::new();
        (d.v.screens[0].area.h, d.v.screens[0].work.h) = (4400, 4352);
        d.on("a");
        d.v.active = Some(2);
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "(1 | 2) / 3 / 4");
        d.does(|e| assert!(e.stack()));
        assert_eq!(made(&d, "a"), "1 / 2 / 3 / 4");
        // Nothing beside it, and nothing arranged: nothing happens.
        let mut d = Desk::new();
        d.v.seen.truncate(1);
        assert!(d.e.stack());
        d.on("a");
        d.does(|e| assert!(e.stack()));
        assert_eq!(d.e.made("a"), None);
    }
    #[test]
    fn without_room_nobody_is_put_onto_a_stack() {
        let mut d = Desk::new();
        for id in 1..=4 {
            d.w(id).least = (300, 800);
        }
        d.on("a");
        d.v.seen.push(Seen { least: (300, 800), ..win(5, 1300) });
        d.calm();
        assert_eq!(d.onto(5, d.place(2), 0.5, 0.95), None, "it floats on");
        assert_eq!(d.order("a"), [1, 2, 3, 4]);
        // Two that are arranged can still change places.
        let two = d.place(2);
        assert_eq!((d.onto(1, two, 0.5, 0.95), d.order("a")), (Some(two), vec![2, 1, 3, 4]));
        d.v.active = Some(1);
        d.does(|e| assert!(!e.stack()));
        assert_eq!((d.order("a"), d.e.layout("a")), (vec![2, 1, 3, 4], Layout::Columns));
        // One that turns out to need more gets it from its stack.
        let mut d = stacked();
        d.secret.insert(5, (0, 1000));
        d.put(5, Rect { h: 1000, ..d.place(5) });
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.does(|e| e.set_layout("a", Layout::Hand));
        assert_eq!((d.place(5).h, d.place(2).h, d.place(5).bottom()), (1000, 368, 1432));
    }
    #[test]
    fn stacks_from_elsewhere_are_taken_while_all_is_held() {
        let mut d = Desk::new();
        d.look();
        let h = d.e.hold(d.now, 10);
        d.v.seen.push(win(5, 300));
        d.look();
        d.e.set_on("a", true);
        let tree: Tree = serde_json::from_str(r#"{"across":true,"parts":[[1,{"across":false,"parts":[[1,5],[1,2]]}],[1,99],[2,1]]}"#).unwrap();
        d.e.set_made("a", tree);
        d.e.set_float(3, true);
        d.e.release(h);
        d.calm();
        assert_eq!((made(&d, "a").as_str(), d.e.floating()), ("(5 / 2) | (1 / 4)", vec![3]));
        // A file that says nonsense is no end.
        let odd = r#"{"screens":{"a":{"on":true,"layout":"hand","order":[1,2],"made":{"tree":{"across":true,"parts":[[0,1],[-5,1],[1,2]]}}},"b":{"on":true,"layout":"hand"}}}"#;
        d.again(odd);
        assert_eq!((d.e.layout("a"), d.e.layout("b")), (Layout::Hand, Layout::Columns));
        d.calm();
        assert!(made(&d, "a").starts_with("1 | (2 / "));
    }
    #[test]
    fn the_keys_of_windows_move_an_arranged_window_place_by_place() {
        let mut d = Desk::new();
        d.v.seen.push(Seen { screen: 1, ..win(5, 3600) });
        d.on("a");
        d.on("b");
        d.does(|e| e.go(3, Way::Right, false));
        assert_eq!(d.order("a"), [1, 2, 4, 3]);
        d.does(|e| e.go(3, Way::Right, false));
        assert_eq!((d.order("a"), d.order("b")), (vec![1, 2, 4], vec![3, 5]), "in at the side it comes from");
        d.does(|e| e.go(3, Way::Left, false));
        assert_eq!((d.order("a"), d.order("b")), (vec![1, 2, 4, 3], vec![5]));
        d.does(|e| e.go(1, Way::Left, false));
        assert_eq!(d.order("a"), [1, 2, 4, 3], "nothing is there");
        d.does(|e| e.go(1, Way::Right, true));
        assert_eq!((d.order("a"), d.order("b")), (vec![2, 4, 3], vec![1, 5]));
        // On a screen where nobody arranges, it is as large as it was.
        d.does(|e| e.go(5, Way::Right, true));
        assert_eq!((d.order("b"), d.place(5).w, d.v.screens[2].work.covers(&d.place(5)), d.e.is_arranged(5)), (vec![1], 800, true, false));
        // Large, and back into its place.
        let was = d.place(2);
        d.does(|e| e.go(2, Way::Up, false));
        assert_eq!((d.w(2).shape, d.order("a")), (Shape::Large, vec![2, 4, 3]));
        d.does(|e| e.go(2, Way::Down, false));
        assert_eq!((d.w(2).shape, d.place(2)), (Shape::Normal, was));
        d.does(|e| e.go(2, Way::Up, false));
        d.does(|e| e.go(2, Way::Right, false));
        assert_eq!((d.w(2).shape, d.order("a")), (Shape::Normal, vec![4, 2, 3]));
        d.does(|e| e.go(2, Way::Down, false));
        d.calm();
        assert_eq!((d.w(2).shape, d.order("a")), (Shape::Away, vec![4, 3]));
        d.w(2).shape = Shape::Normal;
        d.calm();
        assert_eq!(d.order("a"), [4, 2, 3]);
        // One that floats is none of ours.
        d.does(|e| e.set_float(2, true));
        let was = d.place(2);
        d.does(|e| e.go(2, Way::Right, false));
        assert_eq!((d.place(2), d.e.keyed().contains(&2)), (was, false));
    }
    #[test]
    fn a_window_put_elsewhere_is_understood_or_floats_there() {
        let mut d = Desk::new();
        d.on("a");
        d.now += 60_000;
        d.calm();
        // Windows has put it on the right half, which is where the last two are.
        let snap = |d: &mut Desk, id: Id, r: Rect| {
            d.put(id, r);
            d.w(id).snapped = true;
            d.calm();
        };
        let work = d.v.screens[0].work;
        snap(&mut d, 1, rect(work.w / 2, work.y, work.w / 2, work.h));
        assert_eq!(d.order("a"), [4, 2, 3, 1]);
        // Where it is anyway: back into its place, and the second time it is meant.
        let half = rect(0, work.y, work.w / 4 + 40, work.h);
        let n = d.moves;
        snap(&mut d, 4, half);
        assert_eq!((d.order("a"), d.moves), (vec![4, 2, 3, 1], n + 1));
        snap(&mut d, 4, half);
        assert_eq!((d.order("a"), d.place(4), d.e.floating()), (vec![2, 3, 1], half, vec![4]));
        // Somebody else moves it: it is not sent back even once.
        d.now += 60_000;
        d.calm();
        let (n, there) = (d.moves, rect(200, 300, 900, 700));
        d.put(2, there);
        d.look();
        d.run();
        assert_eq!(d.moves, n);
        d.calm();
        assert_eq!((d.place(2), d.order("a")), (there, vec![3, 1]));
        // It was Windows, because the screen has gone or changed.
        d.put(3, rect(20, 300, 900, 700));
        d.look();
        d.run();
        d.v.screens[0].work.h -= 40;
        d.calm();
        assert_eq!((d.order("a"), d.place(3).x), (vec![3, 1], 8));
    }
    #[test]
    fn those_that_are_named_are_arranged_even_while_all_is_held() {
        let mut d = Desk::new();
        d.on("a");
        d.look();
        let h = d.e.hold(d.now, 10);
        d.v.seen.push(win(5, 300));
        d.v.seen.push(win(6, 400));
        d.look();
        d.e.set_order("a", &[5, 1]);
        d.e.release(h);
        d.calm();
        assert_eq!((d.order("a"), d.e.floating()), (vec![5, 1, 2, 3, 4], vec![6]));
    }
    #[test]
    fn a_window_pulled_out_of_another_is_shown_its_place_or_gets_none() {
        for looked in [true, false] {
            let mut d = Desk::new();
            d.on("a");
            let (three, was) = (d.place(3), d.v.clone());
            d.v.seen.insert(0, win(9, 1000));
            d.e.grab_new(9, d.place(9));
            let p = (three.x + 80, three.y + 300);
            let to = rect(p.0 - 200, p.1 - 10, 800, 600);
            d.put(9, to);
            d.v.pointer = p;
            let hand = Hand { place: to, large: false, pointer: p, shift: false };
            assert_eq!(d.e.preview(&hand), None, "nobody has looked yet");
            if looked {
                d.look();
                assert!(d.e.preview(&hand).is_some());
            }
            d.now += 50;
            d.e.drop(d.now, d.v.clone());
            d.calm();
            if looked {
                assert_eq!(d.order("a"), [1, 2, 9, 3, 4]);
            } else {
                assert_eq!((d.order("a"), d.place(9), d.e.floating()), (vec![1, 2, 3, 4], to, vec![9]));
                assert_eq!(d.place(3), was.seen[2].place);
            }
        }
    }
    #[test]
    fn a_window_that_we_hear_of_late_is_shown_its_place() {
        for (id, new) in [(1, false), (9, true)] {
            let mut d = Desk::new();
            d.on("a");
            if new {
                d.v.seen.insert(0, win(9, 1000));
            }
            // It is there already when we hear that somebody has it, and is held still.
            let (three, r) = (d.place(3), d.place(id));
            let p = (three.x + 80, three.y + 300);
            let to = rect(p.0 - 200, p.1 - 10, r.w, r.h);
            if new {
                d.put(id, to);
                d.look();
                d.e.grab_new(id, to);
            } else {
                d.look();
                d.put(id, to);
                d.e.grab(id, to);
            }
            d.v.pointer = p;
            let shown = d.e.preview(&Hand { place: to, large: false, pointer: p, shift: false });
            d.now += 50;
            d.e.drop(d.now, d.v.clone());
            d.calm();
            assert_eq!((shown, d.order("a")), (Some(d.place(id)), if new { vec![1, 2, 9, 3, 4] } else { vec![2, 1, 3, 4] }));
        }
    }
    #[test]
    fn what_was_shown_last_counts_and_not_what_comes_after() {
        // Shift goes up together with the button, and the pointer flies on.
        for shift in [true, false] {
            let mut d = Desk::new();
            d.on("a");
            let (three, own) = (d.place(3), d.place(1));
            d.look();
            d.e.grab(1, own);
            let p = (three.x + 80, three.y + 300);
            let to = rect(p.0 - 200, p.1 - 10, own.w, own.h);
            d.put(1, to);
            let shown = d.e.preview(&Hand { place: to, large: false, pointer: p, shift });
            (d.v.shift, d.v.pointer) = (!shift, d.place(4).centre());
            d.now += 50;
            d.e.drop(d.now, d.v.clone());
            d.calm();
            if shift {
                assert_eq!((shown, d.place(1), d.e.floating()), (None, to, vec![1]));
            } else {
                assert_eq!((shown, d.order("a")), (Some(d.place(1)), vec![2, 1, 3, 4]));
            }
        }
    }
    #[test]
    fn one_that_is_slow_still_gets_to_the_other_screen() {
        for busy in [false, true] {
            let mut d = Desk::new();
            d.v.seen.push(Seen { screen: 1, ..win(5, 3600) });
            d.on("a");
            d.on("b");
            d.stuck.insert(4);
            d.w(4).busy = busy;
            d.look();
            d.e.go(4, Way::Right, false);
            d.run();
            let n = d.moves;
            for _ in 0..if busy { 12 } else { 3 } {
                d.now += PATIENCE / 2;
                d.look();
                d.run();
                assert_eq!((d.order("a"), d.order("b")), (vec![1, 2, 3], vec![4, 5]), "nobody calls it back");
            }
            assert!(d.moves - n <= 2 * TRIES as usize, "{}", d.moves - n);
            d.stuck.clear();
            d.w(4).busy = false;
            d.calm();
            assert_eq!((d.order("a"), d.order("b"), d.place(4).x), (vec![1, 2, 3], vec![4, 5], 3448));
        }
        // One that will not go at all is left, and is of the screen where it is.
        let mut d = Desk::new();
        d.on("a");
        d.does(|e| e.set_on("b", true));
        d.stuck.insert(4);
        d.does(|e| e.go(4, Way::Right, false));
        d.calm();
        assert_eq!((d.order("a").len(), d.order("b")), (4, vec![]));
    }
    #[test]
    fn one_without_room_floats_and_is_shown_so() {
        let mut d = Desk::new();
        d.v.seen.iter_mut().for_each(|s| s.least = (800, 200));
        d.on("a");
        let own = Seen { least: (800, 200), ..win(9, 1300) };
        d.v.seen.insert(0, own.clone());
        d.calm();
        d.does(|e| e.set_float(9, false));
        assert!(!d.e.has_room(9) && d.e.has_room(1));
        assert_eq!((d.e.crowded(9), d.e.floats(9), d.e.floating(), d.order("a")), (true, Some(true), vec![9], vec![1, 2, 3, 4]));
        assert_eq!(d.place(9), own.place);
        // Dragged, it is one that floats: over the middle nothing happens.
        assert_eq!(d.onto(9, d.place(3), 0.5, 0.5), None);
        d.does(|e| e.set_float(9, false));
        d.v.seen.retain(|s| s.id != 2);
        d.look();
        assert!(d.e.has_room(9));
        d.calm();
        assert_eq!((d.order("a"), d.e.floats(9), d.e.floating()), (vec![1, 3, 4, 9], Some(false), vec![]));
    }
    #[test]
    fn thrown_at_the_edge_it_gets_the_place_there() {
        let mut d = Desk::new();
        d.on("a");
        let (one, two) = (d.place(1), d.place(2));
        // Windows has made it half as wide as the screen.
        assert_eq!(d.drag(3, rect(0, 48, 1720, 1392), (0, 700)), Some(one));
        assert_eq!((d.order("a"), d.place(1)), (vec![3, 1, 2, 4], two));
        let own = d.place(3);
        assert_eq!(d.drag(3, rect(0, 48, 1720, 1392), (0, 700)), Some(own), "it is there already");
        assert_eq!(d.order("a"), [3, 1, 2, 4]);
    }
    #[test]
    fn one_that_was_snapped_before_and_is_slow_is_waited_for() {
        for busy in [false, true] {
            let mut d = Desk::new();
            d.w(1).snapped = true;
            d.w(1).place = rect(0, 48, 1720, 1392);
            d.w(1).busy = busy;
            d.stuck.insert(1);
            d.look();
            d.e.set_on("a", true);
            d.run();
            for _ in 0..30 {
                d.now += PATIENCE / 2;
                d.look();
                d.run();
                assert_eq!((d.order("a"), d.e.floating()), (vec![1, 2, 3, 4], vec![]));
            }
            d.stuck.clear();
            d.w(1).busy = false;
            d.now += CALM;
            d.does(|e| e.set_layout("a", Layout::Main));
            assert_eq!((d.order("a"), d.place(1).x, d.w(1).snapped), (vec![1, 2, 3, 4], 8, false));
        }
    }
    // --- who takes part by itself ---

    #[test]
    fn a_new_window_joins_at_the_end_and_the_first_one_keeps_its_place() {
        let mut d = Desk::today(1);
        d.on("a");
        assert_eq!((d.e.layout("a"), d.place(1)), (Layout::Main, rect(8, 56, 3424, 1376)), "the first one has the screen");
        d.opens(win(2, 900), "two");
        let one = d.place(1);
        assert!(one.x == 8 && one.w > d.place(2).w);
        d.opens(win(3, 10), "three");
        d.opens(Seen { shape: Shape::Large, ..win(4, 20) }, "four");
        assert_eq!((d.order("a"), d.place(1), d.w(4).shape), (vec![1, 2, 3, 4], one, Shape::Normal));
        // A screen that had a layout keeps it, and so does whoever chose that new ones float.
        d.does(|e| e.set_layout("a", Layout::Grid));
        d.does(|e| e.set_on("a", false));
        d.on("a");
        assert_eq!(d.e.layout("a"), Layout::Grid);
        d.e.wants.join = false;
        d.opens(win(5, 1300), "five");
        assert_eq!((d.e.floating(), d.place(5)), (vec![5], win(5, 1300).place));
    }
    #[test]
    fn some_windows_float_by_themselves() {
        for switched_on in [false, true] {
            let mut d = Desk::today(1);
            if !switched_on {
                d.on("a");
            }
            let small = |id, w, h| Seen { place: rect(500, 300, w, h), before: Before { outer: rect(500, 300, w, h), large: false }, ..win(id, 0) };
            d.named(10, "shy", true);
            d.v.seen.insert(0, win(10, 700));
            for w in [small(11, 479, 700), small(12, 900, 319), small(13, 480, 320), Seen { kind: Kind::Listed, ..win(14, 800) }] {
                let name = format!("p{}", w.id);
                d.opens(w, &name);
            }
            let was: Vec<Rect> = [10, 11, 12, 14].map(|id| d.place(id)).to_vec();
            if switched_on {
                d.on("a");
            }
            let mut floats = d.e.floating();
            floats.sort_unstable();
            assert_eq!((floats, d.order("a").len()), (vec![10, 11, 12, 14], 2), "{switched_on}");
            assert_eq!([10, 11, 12, 14].map(|id| d.place(id)).to_vec(), was, "each where its program opened it");
            // What was learnt counts for the first three, and the list of the person beats it.
            for (id, program) in [(10, "shy"), (11, "p11"), (14, "p14")] {
                d.does(|e| e.learn(id, false));
                let w = Seen { id: id + 10, ..d.w(id).clone() };
                d.opens(w, program);
                d.named(id + 10, program, id == 10);
                assert_eq!(d.e.is_arranged(id + 10), id != 14, "{program}");
            }
        }
        // Small is before scaling.
        let mut d = Desk::today(0);
        d.on("c");
        d.opens(Seen { screen: 2, place: rect(7000, 300, 700, 600), ..win(5, 0) }, "five");
        assert_eq!(d.e.floating(), [5]);
    }
    /// A screen on which two windows are too many.
    fn narrow(n: usize) -> Desk {
        let mut d = Desk::today(n);
        (d.v.screens[0].area, d.v.screens[0].work) = (rect(0, 0, 900, 900), rect(0, 48, 900, 852));
        (1..=n as Id).for_each(|id| d.put(id, rect(10 * id as i32, 200, 600, 500)));
        d
    }
    #[test]
    fn nobody_joins_by_itself_where_it_gets_too_narrow() {
        let mut d = narrow(2);
        // The one in front, though the other one is further to the left.
        d.v.seen.reverse();
        let one = d.place(1);
        d.on("a");
        assert_eq!((d.order("a"), d.e.floating(), d.place(1)), (vec![2], vec![1], one), "it floats where it is");
        d.opens(win(3, 10), "three");
        assert_eq!((d.order("a"), d.place(3)), (vec![2], win(3, 10).place.centred(&d.v.screens[0].work)));
        // It does not jump in later.
        d.closes(2);
        assert_eq!((d.order("a"), d.e.floating()), (vec![], vec![3, 1]));
        d.opens(win(4, 10), "four");
        assert_eq!(d.order("a"), [4]);
        // The person may, and so may another module.
        d.does(|e| e.wish(3, false));
        assert_eq!(d.order("a").len(), 2);
        d.does(|e| e.set_order("a", &[1]));
        assert_eq!(d.order("a").len(), 3);
        // Large or rather floating, it stays where it was opened.
        let mut d = narrow(1);
        d.on("a");
        let work = d.v.screens[0].work;
        d.opens(Seen { shape: Shape::Large, place: work, ..win(5, 10) }, "five");
        assert_eq!((d.w(5).shape, d.place(5), d.order("a")), (Shape::Large, work, vec![1]));
        // One that needs more than that gets it, if the others still have enough.
        let mut d = narrow(1);
        (d.v.screens[0].area.w, d.v.screens[0].work.w) = (1500, 1500);
        d.on("a");
        d.opens(Seen { least: (900, 200), ..win(6, 10) }, "six");
        assert_eq!((d.place(1).w, d.place(6).w), (576, 900));
        d.closes(6);
        d.opens(Seen { least: (1100, 200), ..win(7, 10) }, "seven");
        assert_eq!((d.order("a"), d.e.floating()), (vec![1], vec![7]));
    }
    /// A usual laptop, 1366 x 768, with the first so many windows.
    fn laptop(n: usize, scale: f32) -> Desk {
        let mut d = Desk::today(n);
        d.v.screens.truncate(1);
        (d.v.screens[0].area, d.v.screens[0].work, d.v.screens[0].scale) = (rect(0, 0, 1366, 768), rect(0, 48, 1366, 720), scale);
        (1..=n as Id).for_each(|id| d.put(id, rect(10 * id as i32, 100, 800, 600)));
        d
    }
    #[test]
    fn a_dragged_edge_does_not_keep_the_next_window_out() {
        // Wide enough all the same, and what was dragged stays.
        let mut d = Desk::today(2);
        d.does(|e| e.set_sizes("a", Sizes::from([("main/2".into(), vec![0.8, 0.2])])));
        d.on("a");
        let one = d.place(1);
        d.opens(win(3, 900), "three");
        assert_eq!((d.order("a"), d.place(1)), (vec![1, 2, 3], one));
        // Too narrow for a new one: the edge goes back just so far that it is enough.
        for (n, scale, drag) in [(2, 1.0, 60), (2, 1.0, 200), (3, 1.0, 100)] {
            let mut d = laptop(n, scale);
            d.on("a");
            let r = d.place(1);
            d.drag(1, Rect { w: r.w + drag, ..r }, (r.right() + drag, r.centre().1));
            assert_eq!(d.place(1).w, r.w + drag);
            if n == 3 {
                // There is no height for one more, whatever the shares are.
                d.opens(win(9, 100), "nine");
                assert_eq!((d.e.floating(), d.place(1).w), (vec![9], r.w + drag));
                continue;
            }
            d.opens(win(9, 100), "nine");
            assert_eq!((d.order("a"), d.place(2).w, d.place(9).w), (vec![1, 2, 9], 480, 480), "{drag}");
        }
        // The same by hand.
        let mut d = Desk::today(3);
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.on("a");
        d.onto(3, d.place(2), 0.5, 0.95);
        assert_eq!(made(&d, "a"), "1 | (2 / 3)");
        let r = d.place(1);
        let by = d.place(2).w - 350;
        d.drag(1, Rect { w: r.w + by, ..r }, (r.right() + by, r.centre().1));
        assert_eq!(d.place(2).w, 350);
        d.opens(win(4, 900), "four");
        assert_eq!((made(&d, "a").as_str(), d.place(2).w), ("1 | (2 / 3 / 4)", 480));
    }
    #[test]
    fn on_a_small_laptop_two_windows_are_beside_each_other() {
        for scale in [1.0, 1.25] {
            let mut d = laptop(1, scale);
            d.on("a");
            d.opens(win(2, 100), "two");
            assert_eq!(d.order("a"), [1, 2], "{scale}");
            assert!(d.place(1).w >= d.place(2).w && d.place(2).w >= (480.0 * scale) as i32);
        }
    }
    #[test]
    fn those_without_room_do_not_hide_each_other() {
        let mut d = laptop(1, 1.0);
        d.on("a");
        d.e.wants.comfort = (900, 320);
        let small = |id| Seen { place: rect(50, 100, 700, 500), before: Before { outer: rect(50, 100, 700, 500), large: false }, ..win(id, 0) };
        // One after the other, and two at once.
        d.opens(small(2), "text");
        d.v.seen.splice(0..0, [small(3), small(4)]);
        d.calm();
        let first = small(2).place.centred(&d.v.screens[0].work);
        let at = |n: i32| Rect { x: first.x + 32 * n, y: first.y + 32 * n, ..first };
        assert_eq!([2, 3, 4].map(|id| d.place(id)), [at(0), at(1), at(2)]);
        // The first place is free again, and at the lower edge it begins anew.
        d.closes(2);
        for (id, n) in [(5, 0), (6, 3), (7, 0)] {
            d.opens(small(id), "text");
            assert_eq!(d.place(id), at(n), "{id}");
        }
    }
    #[test]
    fn those_that_float_behind_the_others_are_counted() {
        let mut d = laptop(4, 1.0);
        d.on("a");
        assert_eq!((d.order("a").len(), d.e.floating().len(), d.e.hidden("a")), (3, 1, 1));
        // In front one sees it.
        let id = d.e.floating()[0];
        let i = d.v.seen.iter().position(|s| s.id == id).unwrap();
        let w = d.v.seen.remove(i);
        d.v.seen.insert(0, w);
        d.calm();
        assert_eq!(d.e.hidden("a"), 0);
    }
    #[test]
    fn who_is_said_to_float_while_all_is_held_stays_where_it_is() {
        let mut d = Desk::today(2);
        d.on("a");
        d.look();
        let held = d.e.hold(d.now, 10);
        d.v.seen.splice(0..0, [win(5, 1300), win(6, 1500)]);
        d.look();
        d.e.set_order("a", &[1, 2, 6]);
        d.e.set_float(5, true);
        d.run();
        d.e.release(held);
        d.calm();
        assert_eq!((d.order("a"), d.e.floating(), d.place(5)), (vec![1, 2, 6], vec![5], win(5, 1300).place));
    }
    #[test]
    fn off_and_on_behind_a_game_changes_nothing() {
        let mut d = Desk::today(3);
        d.does(|e| e.set_layout("a", Layout::Middle));
        d.on("a");
        d.now += 60_000;
        d.calm();
        let all = |d: &Desk| (d.order("a"), [1, 2, 3].map(|id| (d.place(id), d.e.wins[&id].before)), d.e.floating());
        let was = all(&d);
        let area = d.v.screens[0].area;
        d.v.seen.insert(0, Seen { kind: Kind::Never, shape: Shape::Full, place: area, ..win(30, 0) });
        d.calm();
        d.does(|e| e.set_on("a", false));
        d.does(|e| e.set_on("a", true));
        d.closes(30);
        d.now += 60_000;
        d.calm();
        assert_eq!(all(&d), was);
        d.does(|e| e.set_on("a", false));
        assert_eq!([1, 2, 3].map(|id| d.place(id)), [100, 900, 1700].map(|x| win(0, x).place));
    }
    #[test]
    fn one_that_was_opened_while_we_were_away_is_not_new() {
        let mut d = Desk::today(1);
        d.on("a");
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.v.seen.insert(0, win(5, 1300));
        d.again(&text);
        d.look();
        d.run();
        assert_eq!((d.e.arrivals(), d.e.is_arranged(5)), (vec![], true));
        // Without room it is not moved either.
        d.again(&text);
        d.e.wants.comfort = (5000, 5000);
        d.v.seen.retain(|s| s.id != 5);
        d.v.seen.insert(0, win(6, 1300));
        d.calm();
        assert_eq!((d.e.floating(), d.place(6)), (vec![6], win(6, 1300).place));
    }
    #[test]
    fn an_older_version_lets_those_float_that_nobody_has_decided_about() {
        let mut d = Desk::today(2);
        d.w(2).shape = Shape::Away;
        d.on("a");
        let saved = serde_json::to_value(d.e.saved()).unwrap();
        let two = saved["known"].as_array().unwrap().iter().find(|k| k["id"] == 2).unwrap();
        assert_eq!((&two["floats"], &two["waits"]), (&true.into(), &true.into()));
        // This one still asks.
        d.again(&saved.to_string());
        d.calm();
        d.w(2).shape = Shape::Normal;
        d.calm();
        assert_eq!(d.order("a"), [1, 2]);
    }
    #[test]
    fn whether_it_joins_is_decided_when_it_is_first_seen() {
        let mut d = Desk::today(4);
        d.w(3).shape = Shape::Away;
        d.w(4).here = false;
        d.named(4, "shy", true);
        d.v.seen.push(Seen { shape: Shape::Away, ..win(5, 300) });
        d.on("a");
        assert_eq!(d.order("a"), [1, 2]);
        // Also after a restart of this program.
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.again(&text);
        d.calm();
        let four = d.place(4);
        d.w(3).shape = Shape::Normal;
        d.w(4).here = true;
        d.calm();
        assert_eq!((d.order("a").len(), d.e.floating(), d.place(4)), (3, vec![4], four));
        // Whoever has a place gets it back, whatever there is room for.
        d.w(3).shape = Shape::Away;
        d.calm();
        d.e.wants.comfort = (5000, 5000);
        d.w(3).shape = Shape::Normal;
        d.calm();
        assert!(d.order("a").contains(&3));
        let five = d.place(5);
        d.w(5).shape = Shape::Normal;
        d.calm();
        assert_eq!((d.order("a").len(), d.place(5)), (3, five), "it was there already, and is not put into the middle");
    }
    #[test]
    fn a_window_after_a_start_picture_has_its_place_also_if_new_ones_join() {
        let mut d = Desk::today(3);
        d.v.seen.iter_mut().for_each(|s| s.pid = 10 + s.id as u32);
        d.on("a");
        let there = d.place(2);
        d.v.seen.retain(|s| s.id != 2);
        d.opens(Seen { pid: 12, ..win(20, 1000) }, "two");
        assert_eq!((d.order("a"), d.place(20)), (vec![1, 20, 3], there));
    }
    #[test]
    fn a_window_waits_for_the_name_of_its_program() {
        for comes in [true, false] {
            let mut d = Desk::today(1);
            d.on("a");
            d.named(5, "", false);
            d.v.seen.insert(0, win(5, 900));
            d.look();
            d.run();
            assert_eq!((d.order("a"), d.e.again().is_some()), (vec![1], true));
            if comes {
                d.named(5, "sums", true);
            }
            d.calm();
            assert_eq!(d.e.is_arranged(5), !comes);
            // The name comes at last, unless the person has done something with it meanwhile.
            if !comes {
                for touched in [true, false] {
                    if touched {
                        d.does(|e| e.set_float(5, false));
                    } else {
                        d.closes(5);
                        d.named(5, "", false);
                        d.v.seen.insert(0, win(5, 900));
                        d.calm();
                    }
                    d.named(5, "sums", true);
                    d.calm();
                    assert_eq!(d.e.is_arranged(5), touched);
                }
                assert_eq!(d.place(5), win(5, 900).place, "where its program opened it");
            }
        }
    }
    #[test]
    fn a_program_that_leaves_the_list_does_not_jump_into_a_place() {
        let mut d = Desk::today(3);
        d.w(2).kind = Kind::Listed;
        d.on("a");
        d.w(2).kind = Kind::Tile;
        d.calm();
        assert_eq!((d.order("a"), d.e.floating()), (vec![1, 3], vec![2]));
    }
    #[test]
    fn who_has_just_joined_is_told_with_where_it_was() {
        let mut d = Desk::today(1);
        d.look();
        d.e.set_on("a", true);
        d.run();
        assert_eq!(d.e.arrivals(), [], "the screen was switched on");
        d.calm();
        let open = |d: &mut Desk, w: Seen| {
            d.v.seen.insert(0, w);
            d.look();
            d.run();
            d.e.arrivals()
        };
        let new = open(&mut d, win(2, 900));
        let work = d.v.screens[0].work;
        assert_eq!(new, [Arrival { id: 2, from: win(2, 900).place, to: d.place(2), work, scale: 1.0 }]);
        assert_eq!(d.e.arrivals(), [], "once");
        d.calm();
        // One that floats does not go anywhere, and minimised and back is not new.
        d.named(3, "shy", true);
        assert_eq!(open(&mut d, win(3, 900)), []);
        d.w(2).shape = Shape::Away;
        d.calm();
        d.w(2).shape = Shape::Normal;
        d.look();
        d.run();
        assert_eq!((d.e.arrivals(), d.order("a")), (vec![], vec![1, 2]));
        // Many at once.
        d.e.wants.layout = Layout::Columns;
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.v.seen.extend((10..14).map(|id| win(id, 900)));
        assert_eq!((open(&mut d, win(14, 900)).len(), d.order("a").len()), (ARRIVALS, 7));
        d.calm();
        // During a game on another screen it joins, and nothing is shown.
        let area = d.v.screens[1].area;
        d.v.seen.push(Seen { kind: Kind::Never, shape: Shape::Full, screen: 1, place: area, ..win(30, 0) });
        d.e.wants.comfort = (0, 0);
        assert_eq!((open(&mut d, win(15, 900)), d.e.is_arranged(15)), (vec![], true));
        // On the same screen it waits until the game is gone.
        d.w(30).screen = 0;
        assert_eq!((open(&mut d, win(16, 900)), d.e.is_arranged(16), d.place(16)), (vec![], false, win(16, 900).place));
        d.closes(30);
        assert!(d.e.is_arranged(16));
        // This program starts again.
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.again(&text);
        d.look();
        d.run();
        assert_eq!(d.e.arrivals(), []);
    }

    // --- where it goes ---

    #[test]
    fn by_hand_a_new_window_goes_under_the_last_one() {
        let mut d = Desk::today(4);
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.on("a");
        d.onto(3, d.place(2), 0.5, 0.95);
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | 4");
        let one = d.place(1);
        for (id, now) in [(5, "1 | (2 / 3) | (4 / 5)"), (6, "1 | (2 / 3) | (4 / 5 / 6)"), (7, "1 | (2 / 3) | (4 / 5 / 6 / 7)")] {
            d.opens(win(id, 900), "any");
            assert_eq!((made(&d, "a").as_str(), d.place(1)), (now, one));
        }
        // It would get too low there, so it stands beside them.
        d.opens(win(8, 900), "any");
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | (4 / 5 / 6 / 7) | 8");
        // One that comes back has the place that it had.
        d.w(5).shape = Shape::Away;
        d.calm();
        d.opens(win(9, 900), "any");
        d.w(5).shape = Shape::Normal;
        d.calm();
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | (4 / 5 / 6 / 7) | (8 / 9)");
        // Neither there nor beside them.
        d.e.wants.comfort = (900, 900);
        d.opens(win(10, 900), "any");
        assert_eq!((d.e.floating(), d.place(10)), (vec![10], win(10, 900).place.centred(&d.v.screens[0].work)));
        // The person asks for it, and it goes the same way with less room.
        d.does(|e| e.wish(10, false));
        assert_eq!(made(&d, "a"), "1 | (2 / 3) | (4 / 5 / 6 / 7) | (8 / 9 / 10)");
    }
    #[test]
    fn by_hand_on_a_high_screen_a_new_window_goes_beside_the_last_one() {
        let mut d = Desk::today(3);
        (d.v.screens[0].area, d.v.screens[0].work) = (rect(0, 0, 3440, 4440), rect(0, 48, 3440, 4392));
        d.does(|e| e.set_layout("a", Layout::Columns));
        d.on("a");
        d.onto(2, d.place(1), 0.97, 0.5);
        assert_eq!(made(&d, "a"), "(1 | 2) / 3");
        d.opens(win(5, 900), "any");
        assert_eq!(made(&d, "a"), "(1 | 2) / (3 | 5)");
    }

    // --- where it is dropped ---

    #[test]
    fn an_arranged_window_is_let_go_of_at_the_bottom_and_floats() {
        let mut d = Desk::today(3);
        d.on("a");
        d.does(|e| e.set_on("b", true));
        let (own, r) = (win(2, 900).place, d.place(2));
        let place = rect(1720 - 110, 1440 - 24 - 48, 220, 48);
        assert_eq!(super::out(&d.v.screens[0]), place);
        assert_eq!(super::out(&d.v.screens[2]), rect(6880 + 1280 - 165, 1440 - 36 - 72, 330, 72), "before scaling");
        let to = |p: (i32, i32)| rect(p.0 - 200, p.1 - 10, r.w, r.h);
        // It is there as long as an arranged one is in hand, and hot with the pointer on it, whatever lies below.
        let mut look = |p: (i32, i32), shift| {
            d.look();
            d.e.grab(2, r);
            let s = d.e.scene(&Hand { place: to(p), large: false, pointer: p, shift }).unwrap();
            d.e.dragging = None;
            s
        };
        assert_eq!(look((900, 700), false).on[0].out, Some(Out { place, hot: false }));
        assert_eq!(look((900, 700), true).on[0].out, Some(Out { place, hot: false }));
        for shift in [false, true] {
            assert_eq!(look(place.centre(), shift).on[0].out, Some(Out { place, hot: true }));
        }
        let middle = own.centred(&d.v.screens[0].work);
        assert_eq!(d.drag(2, to(place.centre()), place.centre()), Some(middle));
        assert_eq!((d.place(2), d.e.floating(), d.order("a"), d.rounded.contains(&2)), (middle, vec![2], vec![1, 3], false));
        // Not for one that floats.
        d.look();
        d.e.grab(2, middle);
        let s = d.e.scene(&Hand { place: to(place.centre()), large: false, pointer: place.centre(), shift: false }).unwrap();
        d.e.dragging = None;
        assert!(s.on.iter().all(|o| o.out.is_none()));
        // On another screen, and what stays behind closes up.
        let there = super::out(&d.v.screens[1]).centre();
        d.drag(3, to(there), there);
        let s = d.scene.clone().unwrap();
        assert_eq!((d.place(3), d.order("a")), (win(3, 1700).place.centred(&d.v.screens[1].work), vec![1]));
        assert_eq!((s.on.len(), s.on[1].work, &s.on[1].spots[..], s.on[1].out), (2, d.v.screens[0].work, &[Spot { id: 1, place: d.place(1), role: Role::Moves }][..], None));
    }
    #[test]
    fn what_is_to_be_seen_says_what_becomes_of_each() {
        let mut d = Desk::new();
        d.on("a");
        d.v.seen.push(win(5, 1300));
        d.calm();
        let (two, own) = (d.place(2), d.place(5));
        let mut look = |id: Id, p: (i32, i32), shift: bool| {
            let r = d.place(id);
            d.look();
            d.e.grab(id, r);
            let s = d.e.scene(&Hand { place: rect(p.0 - 200, p.1 - 10, r.w, r.h), large: false, pointer: p, shift });
            d.e.dragging = None;
            s
        };
        // Under the second one: only that one makes room.
        let s = look(5, (two.centre().0, two.bottom() - 40), false).unwrap();
        let roles: Vec<(Id, Role)> = s.on[0].spots.iter().map(|s| (s.id, s.role)).collect();
        assert_eq!((s.below, s.on.len(), roles), (5, 1, vec![(1, Role::Stays), (2, Role::Moves), (5, Role::Hand), (3, Role::Stays), (4, Role::Stays)]));
        assert_eq!((s.on[0].out, &s.on[0].hints[..]), (None, &[][..]));
        // Over its middle nothing would happen, and one sees where something would.
        let s = look(5, two.centre(), false).unwrap();
        let (side, bottom) = (two.w / 4, two.bottom());
        let hints =
            [rect(two.x, two.y, side, two.h), rect(two.right() - side, two.y, side, two.h), rect(two.x + side, two.y, two.w - 2 * side, 120), rect(two.x + side, bottom - 320, two.w - 2 * side, 320)];
        assert_eq!((&s.on[0].spots[..], &s.on[0].hints[..]), (&[][..], &hints[..]));
        // With Shift it floats anywhere.
        let s = look(5, two.centre(), true).unwrap();
        assert!(s.on[0].spots.is_empty() && s.on[0].hints.is_empty());
        // An arranged one changes places there.
        let s = look(1, two.centre(), false).unwrap();
        assert!(s.on[0].hints.is_empty() && s.on[0].spots.contains(&Spot { id: 1, place: two, role: Role::Hand }));
        // Nothing is arranged there.
        assert_eq!(look(1, (4000, 700), false), None);
        assert_eq!(look(5, (4000, 700), false), None);
        // A click, and another size.
        d.look();
        for (id, r) in [(1, d.place(1)), (5, own)] {
            for place in [r, Rect { w: r.w + 200, ..r }] {
                d.e.grab(id, r);
                assert_eq!(d.e.scene(&Hand { place, large: false, pointer: (place.right(), 700), shift: false }), None, "{id}");
            }
        }
        d.e.dragging = None;
        // Without room beside or below it there is no hint.
        d.w(5).least = (1200, 1250);
        d.look();
        d.e.grab(5, own);
        let s = d.e.scene(&Hand { place: rect(two.x + 100, 500, own.w, own.h), large: false, pointer: two.centre(), shift: false }).unwrap();
        assert_eq!(s.on[0].hints, hints[..2]);
    }

    #[test]
    fn who_floats_from_now_on_shows_how_the_others_close_up() {
        let mut d = Desk::today(3);
        d.on("a");
        let r = d.place(2);
        d.v.shift = true;
        assert_eq!(d.drag(2, rect(700, 500, r.w, r.h), (900, 510)), None);
        let s = d.scene.clone().unwrap();
        let spot = |id| Spot { id, place: d.place(id), role: if id == 1 { Role::Stays } else { Role::Moves } };
        assert_eq!((&s.on[0].spots[..], d.order("a")), (&[spot(1), spot(3)][..], vec![1, 3]));
    }
    #[test]
    fn on_an_empty_screen_a_window_is_arranged_at_the_rim_only() {
        let mut d = Desk::today(0);
        d.on("a");
        d.named(5, "sums", true);
        d.v.seen.push(win(5, 900));
        d.calm();
        let to = |x: i32| rect(x - 200, 300, 800, 600);
        for x in [60, 500, 1720, 3300] {
            assert_eq!(d.drag(5, to(x), (x, 310)), None, "{x}");
        }
        assert!(d.drag(5, to(20), (20, 310)).is_some() && d.e.is_arranged(5));
        assert_eq!(d.e.saved().habits, [], "alone it says nothing about the next one");
    }
    #[test]
    fn let_go_of_on_another_screen_it_is_as_large_as_it_was_to_the_eye() {
        let mut d = Desk::today(2);
        d.v.seen.push(Seen { screen: 2, place: rect(7000, 300, 1200, 900), before: Before { outer: rect(7000, 300, 1200, 900), large: false }, ..win(5, 0) });
        d.on("a");
        d.on("c");
        assert!(d.e.is_arranged(5));
        // Also after a restart.
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.again(&text);
        d.calm();
        let (p, r) = (super::out(&d.v.screens[0]).centre(), d.place(5));
        let shown = d.drag(5, rect(p.0 - 200, p.1 - 10, r.w, r.h), p);
        let middle = rect(0, 0, 800, 600).centred(&d.v.screens[0].work);
        assert_eq!((shown, d.place(5)), (Some(middle), middle));
    }
    #[test]
    fn a_window_that_opens_during_a_drag_is_in_the_picture_or_comes_after_it() {
        for late in [false, true] {
            let mut d = Desk::today(2);
            d.on("a");
            let (r, two) = (d.place(1), d.place(2));
            d.e.grab(1, r);
            if !late {
                d.v.seen.insert(0, win(3, 900));
                d.look();
                assert_eq!(d.e.steps(), [], "nothing moves meanwhile");
            }
            let (p, to) = (two.centre(), rect(two.centre().0 - 200, two.centre().1 - 10, r.w, r.h));
            d.put(1, to);
            d.v.pointer = p;
            let s = d.e.scene(&Hand { place: to, large: false, pointer: p, shift: false }).unwrap();
            assert_eq!(s.on[0].spots.len(), if late { 2 } else { 3 });
            if late {
                d.v.seen.insert(0, win(3, 900));
            }
            d.now += 50;
            d.e.drop(d.now, d.v.clone());
            d.run();
            for spot in &s.on[0].spots {
                assert_eq!(d.place(spot.id), spot.place, "{late} {}", spot.id);
            }
            d.calm();
            assert_eq!((d.order("a"), d.order("a").len()), (vec![2, 1, 3], 3));
        }
    }

    // --- what it learns ---

    /// Whether the next window of this program joins.
    fn next(d: &mut Desk, program: &str) -> bool {
        d.opens(win(99, 700), program);
        let joins = d.e.is_arranged(99);
        d.closes(99);
        joins
    }
    #[test]
    fn what_the_person_does_with_a_window_counts_for_the_next_one_of_its_program() {
        let desk = || {
            let mut d = Desk::today(3);
            d.named(1, "one", false);
            d.named(2, "two", false);
            d.on("a");
            d
        };
        // Let go of at the bottom, with Shift, and with the key.
        let mut d = desk();
        let p = super::out(&d.v.screens[0]).centre();
        let r = d.place(2);
        d.drag(2, rect(p.0 - 200, p.1 - 10, r.w, r.h), p);
        assert!(!next(&mut d, "two") && next(&mut d, "one"));
        // Dropped into a place again, or with the key.
        assert!(d.onto(2, d.place(1), 0.02, 0.5).is_some());
        assert!(next(&mut d, "two"));
        d.does(|e| e.wish(2, true));
        assert!(!next(&mut d, "two"));
        d.does(|e| e.wish(2, false));
        assert!(next(&mut d, "two"));
        d.v.shift = true;
        d.onto(2, d.place(1), 0.5, 0.5);
        d.v.shift = false;
        assert!(!next(&mut d, "two"));
        // It is there after a restart, and when the screen is switched on.
        let text = serde_json::to_string(&d.e.saved()).unwrap();
        d.again(&text);
        d.calm();
        assert!(!next(&mut d, "two"));
        d.does(|e| e.set_on("a", false));
        d.on("a");
        assert_eq!(d.e.floating(), [2]);
    }
    #[test]
    fn a_habit_counts_for_windows_of_the_same_sort() {
        let sized = |id: Id, w: i32, h: i32| Seen { place: rect(500, 300, w, h), before: Before { outer: rect(500, 300, w, h), large: false }, ..win(id, 0) };
        let joins = |d: &mut Desk, w: i32, h: i32, shy: bool| {
            d.named(99, "web", shy);
            d.v.seen.insert(0, sized(99, w, h));
            d.calm();
            let joins = d.e.is_arranged(99);
            d.closes(99);
            joins
        };
        let mut d = Desk::today(1);
        d.on("a");
        // A page to sign in that was let go of says nothing about the browser.
        d.opens(sized(5, 500, 600), "web");
        d.does(|e| e.wish(5, true));
        assert!(!joins(&mut d, 500, 600, false) && !joins(&mut d, 520, 640, false) && joins(&mut d, 1200, 800, false));
        // One that is arranged says nothing about those that are tiny, or of a class that floats.
        d.opens(sized(6, 1200, 800), "web");
        d.does(|e| e.wish(6, true));
        assert!(!joins(&mut d, 1200, 800, false));
        d.does(|e| e.wish(6, false));
        assert!(joins(&mut d, 1200, 800, false) && !joins(&mut d, 400, 200, false) && !joins(&mut d, 1200, 800, true) && !joins(&mut d, 500, 600, false));
        // Unless it was such a one.
        d.named(6, "web", true);
        d.does(|e| e.wish(6, true));
        d.does(|e| e.wish(6, false));
        assert!(joins(&mut d, 1200, 800, true));
    }
    #[test]
    fn a_drop_that_is_taken_back_at_once_teaches_nothing() {
        for (soon, closes) in [(true, false), (true, true), (false, false)] {
            let mut d = Desk::today(2);
            d.on("a");
            d.named(5, "files", true);
            d.v.seen.insert(0, win(5, 900));
            d.calm();
            // Only moved out of the way, and too near the edge of another one.
            assert!(d.onto(5, d.place(1), 0.5, 0.02).is_some());
            assert_eq!(d.e.saved().habits.len(), 1);
            d.now += if soon { 1_000 } else { TRIAL };
            if closes {
                d.closes(5);
            } else {
                d.does(|e| e.wish(5, true));
            }
            let habits: Vec<bool> = d.e.saved().habits.iter().map(|h| h.floats).collect();
            assert_eq!(habits, if soon { vec![] } else { vec![true] }, "{soon} {closes}");
        }
    }
    #[test]
    fn what_is_not_the_wish_of_the_person_teaches_nothing() {
        let mut d = Desk::today(4);
        (1..=4).for_each(|id| d.named(id, &format!("p{id}"), false));
        d.on("a");
        d.now += 60_000;
        d.calm();
        // Another module, and what is so already.
        d.does(|e| e.set_float(4, true));
        d.does(|e| e.set_order("a", &[4]));
        d.does(|e| e.wish(4, false));
        // Its program, or Windows twice.
        d.put(3, rect(200, 300, 900, 700));
        d.calm();
        assert_eq!(d.e.floating(), [3]);
        for _ in 0..2 {
            let r = d.place(1);
            d.put(1, Rect { x: r.x + 30, ..r });
            d.w(1).snapped = true;
            d.calm();
        }
        // To swap or move an arranged one, and to a screen that is off.
        d.onto(2, d.place(4), 0.5, 0.5);
        d.onto(2, d.place(4), 0.5, 0.97);
        let r = d.place(2);
        d.drag(2, rect(4000, 300, r.w, r.h), (4100, 310));
        // No room.
        d.w(4).least = (9000, 0);
        d.calm();
        assert_eq!(d.e.saved().habits, []);
        // Nobody knows the name.
        d.w(4).least = (300, 200);
        d.calm();
        d.named(4, "", false);
        d.does(|e| e.wish(4, true));
        d.v.programs.remove(&4);
        d.does(|e| e.wish(4, false));
        assert_eq!(d.e.saved().habits, []);
        // A new tab in hand that would join anyway.
        d.named(9, "tabs", false);
        let four = d.place(4);
        d.v.seen.insert(0, win(9, 1000));
        d.e.grab_new(9, win(9, 1000).place);
        d.look();
        let p = (four.x + 40, four.centre().1);
        let to = rect(p.0 - 200, p.1 - 10, 800, 600);
        d.put(9, to);
        d.v.pointer = p;
        assert!(d.e.preview(&Hand { place: to, large: false, pointer: p, shift: false }).is_some());
        d.now += 50;
        d.e.drop(d.now, d.v.clone());
        d.calm();
        assert_eq!((d.e.is_arranged(9), d.e.saved().habits), (true, vec![]));
    }
    #[test]
    fn only_so_many_programs_are_remembered_and_the_oldest_goes() {
        let mut d = Desk::today(1);
        d.look();
        for i in 0..HABITS + 5 {
            d.e.view.programs.insert(1, Program { name: format!("p{i}"), shy: false });
            d.e.learn(1, true);
        }
        let all = d.e.saved().habits;
        assert_eq!((all.len(), &all[0].program[..], &all[HABITS - 1].program[..]), (HABITS, "p5", "p204"));
        // Said again it is the latest, and there once.
        d.e.view.programs.insert(1, Program { name: "p5".into(), shy: false });
        d.e.learn(1, false);
        let all = d.e.saved().habits;
        assert_eq!((all.len(), &all[0].program[..], &all[HABITS - 1]), (HABITS, "p6", &Habit { program: "p5".into(), floats: false, size: (800, 600), shy: false }));
    }
    #[test]
    fn screens_are_called_as_they_stand() {
        let s = [screen("a", 3440, 3440, 1.0), screen("b", 0, 3440, 1.0), screen("c", 6880, 2560, 1.0)];
        assert_eq!(names(&s), ["Middle screen", "Left screen", "Right screen"]);
        assert_eq!(names(&s[..1]), ["Screen"]);
        let above = Screen { area: rect(0, -1440, 3440, 1440), ..screen("d", 0, 3440, 1.0) };
        assert_eq!(names(&[s[1].clone(), above]), ["Screen 2", "Screen 1"]);
    }
}
