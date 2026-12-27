//! What is decided: which window is where, and what has to be done so that it gets there. It knows the desktop only as a [`View`], and
//! answers with [`Step`]s. Nothing in here talks to Windows, and it never reads a clock.
use crate::geom::{gesture, neighbour, Gesture, Rect, Way};
use crate::kind::Kind;
use crate::layout::{Layout, Room, Sizes};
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
    /// The least size it says it has, on its present screen.
    pub least: (i32, i32),
    /// It has not yet done what it was asked, because its program does not answer.
    pub busy: bool,
    pub before: Before,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub screens: Vec<Screen>,
    /// The ones in front first.
    pub seen: Vec<Seen>,
    /// Whoever has the keyboard.
    pub active: Option<Id>,
    pub pointer: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// So that one sees it just there. One that is maximised or snapped is not any more.
    Place(Id, Rect),
    Back(Id, Before),
    Round(Id, bool),
    Focus(Id),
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
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct KeptWindow {
    id: Id,
    pid: u32,
    before: Before,
}
/// What is written down.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    screens: BTreeMap<String, Kept>,
    #[serde(default)]
    windows: Vec<KeptWindow>,
}

struct Win {
    pid: u32,
    home: String,
    /// Its screen is gone. It is on this one until it is back.
    guest: Option<String>,
    /// While it is a guest where nobody arranges anything it has this already, and still keeps it for its return.
    before: Option<Before>,
    asked: Option<Rect>,
    asked_at: u64,
    tries: u32,
    /// It was maximised when it was asked, and that was not yet undone. Otherwise it is the person who has made it large.
    was_large: bool,
    /// It does not go there. That is how it is until it should go somewhere else.
    wont: Option<Rect>,
    /// What it turned out to need, and at which scale.
    learnt: (i32, i32, f32),
    /// What the person said about this very window.
    floats: Option<bool>,
}
impl Win {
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
}
impl Default for Wants {
    fn default() -> Self {
        Wants { gap: 8, layout: Layout::Columns }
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
    /// Screens have come, gone or changed since the last look. Whoever is on another one now was put there by Windows, and not by the person.
    pub shaken: bool,
}
#[derive(Clone, Copy)]
struct Grip {
    id: Id,
    /// Where it should be, or else where it is.
    was: Rect,
    /// If it is still here in the end, the person has only clicked on its title.
    still: Rect,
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

/// It is where it should be. Terminals take only whole lines and stay a little smaller.
fn settled(is: Rect, should: Rect, scale: f32) -> bool {
    let room = (28.0 * scale) as i32;
    let size = |is: i32, should: i32| is <= should + 2 && is >= should - room;
    (is.x - should.x).abs() <= 2 && (is.y - should.y).abs() <= 2 && size(is.w, should.w) && size(is.h, should.h)
}

impl Engine {
    pub fn new(saved: Saved) -> Engine {
        Engine { kept: saved.screens, old: saved.windows, ..Engine::default() }
    }
    pub fn saved(&self) -> Saved {
        let mut windows: Vec<_> = self.old.clone();
        // Not those that are seen: without any screen, as during sleep, nobody is.
        windows.extend(self.wins.iter().filter_map(|(id, w)| Some(KeptWindow { id: *id, pid: w.pid, before: w.before? })));
        windows.sort_by_key(|w| w.id);
        let order = |k: &Kept| if k.on { k.order.clone() } else { vec![] };
        let mut screens: BTreeMap<_, _> = self.kept.iter().map(|(key, k)| (key.clone(), Kept { order: order(k), ..k.clone() })).collect();
        screens.retain(|_, k| *k != Kept::default());
        Saved { screens, windows }
    }

    // --- what is so ---

    /// Whether anything has to be watched.
    pub fn any_on(&self) -> bool {
        self.kept.values().any(|k| k.on)
    }
    pub fn on(&self, key: &str) -> bool {
        self.kept.get(key).is_some_and(|k| k.on)
    }
    pub fn layout(&self, key: &str) -> Layout {
        self.kept.get(key).and_then(|k| Layout::read(&k.layout)).unwrap_or(self.wants.layout)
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
    /// The window that a key means.
    pub fn active(&self) -> Option<Id> {
        self.view.active.filter(|id| self.could(*id)).or(self.last.filter(|id| self.could(*id) && self.present(*id)))
    }
    /// Whether the person has let this window float. None: it is not one that could be arranged.
    pub fn floats(&self, id: Id) -> Option<bool> {
        self.could(id).then(|| !self.tiles(id))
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
        let floats = self.wins.get(&id).and_then(|w| w.floats);
        self.seen(id).is_some_and(|s| match s.kind {
            Kind::Tile => floats != Some(true),
            Kind::Listed => floats == Some(false),
            Kind::Never => false,
        })
    }
    /// It takes up room now.
    fn present(&self, id: Id) -> bool {
        self.tiles(id) && self.seen(id).is_some_and(|s| s.here && s.shape != Shape::Away)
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
    fn room<'a>(&self, s: &Screen, sizes: &'a Sizes) -> Room<'a> {
        Room { layout: self.layout(&s.key), sizes, work: s.work, gap: (self.wants.gap as f32 * s.scale).round() as i32, scale: s.scale }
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
        self.view = view;
        if self.view.screens.is_empty() {
            return;
        }
        let there: HashSet<Id> = self.view.seen.iter().map(|s| s.id).collect();
        self.wins.retain(|id, _| there.contains(id));
        self.kept.values_mut().for_each(|k| k.order.retain(|id| there.contains(id)));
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
        if self.held() || self.dragging.is_some() {
            return;
        }
        let keys: Vec<String> = self.view.screens.iter().map(|s| s.key.clone()).collect();
        for s in &self.view.seen {
            let at = &keys[s.screen.min(keys.len() - 1)];
            let old = &self.old;
            let w = self.wins.entry(s.id).or_insert_with(|| Win {
                pid: s.pid,
                home: at.clone(),
                guest: None,
                before: old.iter().find(|o| o.id == s.id && o.pid == s.pid).map(|o| o.before),
                asked: None,
                asked_at: 0,
                tries: 0,
                was_large: false,
                wont: None,
                learnt: (0, 0, 1.0),
                floats: None,
            });
            if !s.here || matches!(s.shape, Shape::Away | Shape::Full) || dropped == Some(s.id) {
                continue;
            }
            if !keys.contains(&w.home) {
                w.guest = Some(at.clone());
            } else if w.guest.take().is_some() {
                // Its screen is back, and so is it.
            } else if w.home != *at && !(w.asked.is_some() && (self.shaken || now < w.asked_at + PATIENCE)) {
                w.home = at.clone();
                if w.asked.is_some() && !self.kept.get(at).is_some_and(|k| k.on) {
                    // Somebody has put it where nobody arranges anything, and there it stays.
                    (w.asked, w.before, w.wont, w.tries) = (None, None, None, 0);
                    self.more.push(Step::Round(s.id, false));
                }
            }
        }
        self.old.clear();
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
    }

    /// What has to be done now.
    pub fn steps(&mut self) -> Vec<Step> {
        let mut out = std::mem::take(&mut self.more);
        self.again = None;
        if self.held() || self.dragging.is_some() || self.view.screens.is_empty() {
            return out;
        }
        self.let_go(&mut out);
        let on: HashSet<&String> = self.kept.iter().filter(|(_, k)| k.on).map(|(key, _)| key).collect();
        for w in self.wins.values_mut().filter(|w| w.asked.is_none() && w.guest.is_none() && !on.contains(&w.home)) {
            // It is home again, and nobody arranges anything there any more.
            w.before = None;
        }
        for s in self.view.screens.clone() {
            if self.on(&s.key) && !self.full(&s.key) {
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
        (w.wont, w.tries) = (None, 0);
        out.push(Step::Round(s.id, false));
        // It has become something else by itself, such as one that stays in front. Then it knows best where it should be.
        let before = if w.guest.is_some() && s.kind != Kind::Never { w.before } else { w.before.take() };
        let Some(b) = before.filter(|_| s.kind != Kind::Never) else { return };
        let key = w.spot().to_string();
        let Some(here) = self.view.screens.iter().find(|x| x.key == key) else { return };
        // It may have come from another screen, or from one that is gone.
        let fine = here.area.has(b.outer.centre()) && b.outer.reachable(&here.work);
        out.push(Step::Back(s.id, if fine { b } else { Before { outer: b.outer.centred(&here.work), ..b } }));
    }
    /// True if it has to be worked out anew.
    fn arrange(&mut self, s: &Screen, out: &mut Vec<Step>) -> bool {
        let ids = self.present_on(&s.key);
        let least: Vec<_> = ids.iter().map(|id| self.least(*id, s)).collect();
        let sizes = self.sizes(&s.key);
        let places = self.room(s, &sizes).arrange(&least).places;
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
        for (id, to) in ids.iter().zip(places) {
            let Some(is) = self.seen(*id).cloned() else { continue };
            let Some(to) = to else {
                if self.wins.get(id).is_some_and(|w| w.asked.is_some()) {
                    self.back(&is, out);
                }
                continue;
            };
            let Some(w) = self.wins.get_mut(id) else { continue };
            // The person has made it large. Its place is kept.
            w.was_large &= is.shape == Shape::Large;
            if is.shape == Shape::Large && w.asked.is_some() && !w.was_large {
                w.asked = Some(to);
                continue;
            }
            let first = w.asked.is_none();
            if first {
                w.before.get_or_insert(is.before);
                out.push(Step::Round(*id, true));
            }
            if is.shape == Shape::Normal && settled(is.place, to, s.scale) {
                // One that goes there and then away again by itself, over and over, must not get new tries each time.
                if w.asked != Some(to) || self.now > w.asked_at + CALM {
                    w.tries = 0;
                }
                (w.asked, w.wont) = (Some(to), None);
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
                    (w.wont, w.was_large) = (Some(to), false);
                    continue;
                }
                w.tries += 1;
            } else {
                (w.asked, w.tries, w.wont) = (Some(to), 1, None);
            }
            w.asked_at = self.now;
            w.was_large = is.shape == Shape::Large;
            self.again = Some(self.again.unwrap_or(u64::MAX).min(self.now + PATIENCE));
            out.push(Step::Place(*id, to));
        }
        false
    }

    // --- what the person does ---

    pub fn set_on(&mut self, key: &str, on: bool) {
        let layout = self.layout(key);
        let was = self.on(key);
        if on && !was {
            // From left to right as they lie there, so that nobody has to look for them.
            let part = self.view.screens.iter().find(|s| s.key == key).map_or(1, |s| (s.work.w / 8).max(1));
            // Those that are minimised lie nowhere, and go last.
            let at: HashMap<Id, (i32, i32)> = self.view.seen.iter().filter(|s| s.shape != Shape::Away).map(|s| (s.id, s.place.centre())).collect();
            if let Some(k) = self.kept.get_mut(key) {
                k.order.sort_by_key(|id| at.get(id).map_or((i32::MAX, 0), |c| (c.0 / part, c.1)));
            }
        }
        let k = self.kept.entry(key.into()).or_default();
        k.on = on;
        k.layout = layout.id().into();
        if !on && self.held() {
            // Somebody else puts the windows where they should be.
            for (id, w) in self.wins.iter_mut().filter(|(_, w)| w.asked.is_some() && w.spot() == key) {
                (w.asked, w.before, w.wont, w.tries) = (None, None, None, 0);
                self.more.push(Step::Round(*id, false));
            }
        }
    }
    pub fn set_layout(&mut self, key: &str, layout: Layout) {
        self.kept.entry(key.into()).or_default().layout = layout.id().into();
    }
    /// All as wide and as high as the layout has it.
    pub fn even(&mut self, key: &str) {
        let start = self.layout(key).id();
        if let Some(k) = self.kept.get_mut(key) {
            k.sizes.retain(|name, _| !name.starts_with(start));
        }
    }
    pub fn set_sizes(&mut self, key: &str, sizes: Sizes) {
        self.kept.entry(key.into()).or_default().sizes = sizes;
    }
    /// Those named go first, in this order.
    pub fn set_order(&mut self, key: &str, ids: &[Id]) {
        let there: Vec<Id> = ids.iter().copied().filter(|id| self.could(*id)).collect();
        for id in &there {
            if let Some(w) = self.wins.get_mut(id) {
                (w.home, w.guest) = (key.into(), None);
            }
        }
        for (k, v) in &mut self.kept {
            v.order.retain(|id| !there.contains(id));
            if k == key {
                v.order.splice(0..0, there.iter().copied());
            }
        }
    }
    /// The nearest arranged window on that side, on whichever screen.
    fn beside(&self, id: Id, way: Way) -> Option<Id> {
        let places: Vec<(Id, Rect)> = self.view.screens.iter().flat_map(|s| self.windows(&s.key)).filter(|i| *i != id).filter_map(|i| Some((i, self.wins.get(&i)?.asked?))).collect();
        let from = self.wins.get(&id).and_then(|w| w.asked).or_else(|| self.seen(id).map(|s| s.place))?;
        neighbour(from, &places, way)
    }
    pub fn focus(&mut self, way: Way) {
        if let Some(to) = self.active().and_then(|a| self.beside(a, way)) {
            self.more.push(Step::Focus(to));
        }
    }
    pub fn swap(&mut self, way: Way) {
        if let Some(a) = self.active().filter(|a| self.is_arranged(*a)) {
            if let Some(b) = self.beside(a, way) {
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
            for (id, (home, guest)) in [(a, y), (b, x)] {
                if let Some(w) = self.wins.get_mut(&id) {
                    (w.home, w.guest, w.asked_at, w.tries) = (home, guest, self.now, 0);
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
        let (Some(i), sizes) = (ids.iter().position(|i| *i == id), self.sizes(&key)) else { return };
        if let Some(new) = f(&self.room(s, &sizes), &least, i, s.work) {
            self.set_sizes(&key, new);
        }
    }
    pub fn set_float(&mut self, id: Id, floats: bool) {
        let listed = self.seen(id).is_some_and(|s| s.kind == Kind::Listed);
        if let Some(w) = self.wins.get_mut(&id) {
            // What goes without saying is not kept, so that a change of the list counts.
            w.floats = (floats != listed).then_some(floats);
        }
    }

    /// The person has got hold of a window.
    pub fn grab(&mut self, id: Id, place: Rect) {
        // Between the grip and this message it may have moved a little already.
        let win = self.wins.get(&id).filter(|_| self.seen(id).is_some_and(|s| s.shape == Shape::Normal));
        let was = win.and_then(|w| w.asked).unwrap_or(place);
        let still = if win.is_some_and(|w| w.wont.is_none()) { was } else { place };
        self.dragging = Some(Grip { id, was, still });
    }
    pub fn grabbed(&self) -> Option<Id> {
        self.dragging.map(|d| d.id)
    }
    /// It has let go. How the desktop is now comes with it.
    pub fn drop(&mut self, now: u64, view: View) {
        let Some(Grip { id, was, still }) = self.dragging.take() else { return };
        let pointer = view.pointer;
        self.see_but(now, view, Some(id));
        if self.held() || !self.tiles(id) {
            return;
        }
        let Some(s) = self.seen(id).cloned() else { return };
        if s.place == still {
            return;
        }
        let Some(to) = self.view.screens.iter().find(|x| x.area.has(pointer)).or(self.view.screens.get(s.screen)).cloned() else { return };
        let arranged = self.is_arranged(id);
        let from = self.wins.get(&id).map(|w| w.spot().to_string()).unwrap_or_default();
        if s.shape == Shape::Normal && arranged {
            if let Gesture::Sized(by) = gesture(was, s.place, pointer, to.scale) {
                if let Some(w) = self.wins.get_mut(&id) {
                    w.tries = 0;
                    w.asked_at = 0;
                }
                return self.resize(Some(id), |r, least, i, _| r.dragged(least, i, by));
            }
        }
        // Which one lies there. The dragged one itself is over it, so the picture is no help.
        let under = self.windows(&to.key).into_iter().find(|o| *o != id && self.wins.get(o).and_then(|w| w.asked).is_some_and(|r| r.has(pointer)));
        if arranged && from == to.key {
            if let Some(o) = under {
                self.change(id, o);
            }
        } else {
            for k in self.kept.values_mut() {
                k.order.retain(|i| *i != id);
            }
            let order = &mut self.kept.entry(to.key.clone()).or_default().order;
            let at = under.and_then(|o| order.iter().position(|i| *i == o)).unwrap_or(order.len());
            order.insert(at, id);
            if !self.on(&to.key) && arranged {
                // Nobody arranges anything there. It stays as it was put.
                self.more.push(Step::Round(id, false));
            }
            let stays = !self.on(&to.key);
            if let Some(w) = self.wins.get_mut(&id) {
                (w.home, w.guest) = (to.key.clone(), None);
                if stays {
                    (w.asked, w.before, w.wont) = (None, None, None);
                }
            }
        }
        if let Some(w) = self.wins.get_mut(&id) {
            (w.tries, w.asked_at, w.wont) = (0, 0, None);
        }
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
    }
    fn screen(key: &str, x: i32, w: i32, scale: f32) -> Screen {
        Screen { key: key.into(), name: key.to_uppercase(), area: rect(x, 0, w, 1440), work: rect(x, 48, w, 1392), scale }
    }
    fn win(id: Id, x: i32) -> Seen {
        let place = rect(x, 200, 800, 600);
        Seen { id, pid: 7, kind: Kind::Tile, shape: Shape::Normal, here: true, screen: 0, place, least: (300, 200), busy: false, before: Before { outer: place, large: false } }
    }
    impl Desk {
        /// Three screens with four windows on the left one.
        fn new() -> Desk {
            let screens = vec![screen("a", 0, 3440, 1.0), screen("b", 3440, 3440, 1.0), screen("c", 6880, 2560, 1.5)];
            let seen = vec![win(1, 100), win(2, 900), win(3, 1700), win(4, 2500)];
            let v = View { screens, seen, active: Some(1), pointer: (0, 0) };
            Desk { e: Engine::default(), v, now: 1000, secret: HashMap::new(), stuck: HashSet::new(), rounded: HashSet::new(), focus: None, moves: 0 }
        }
        fn w(&mut self, id: Id) -> &mut Seen {
            self.v.seen.iter_mut().find(|s| s.id == id).expect("it is there")
        }
        fn place(&self, id: Id) -> Rect {
            self.v.seen.iter().find(|s| s.id == id).expect("it is there").place
        }
        fn put(&mut self, id: Id, r: Rect) {
            let at = self.v.screens.iter().position(|s| s.area.has(r.centre())).unwrap_or(0);
            let w = self.w(id);
            (w.place, w.screen, w.before.outer) = (r, at, r);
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
        fn drag(&mut self, id: Id, to: Rect, pointer: (i32, i32)) {
            self.look();
            let r = self.place(id);
            self.e.grab(id, r);
            self.put(id, to);
            self.v.pointer = pointer;
            self.look();
            assert!(self.e.steps().is_empty(), "nothing moves meanwhile");
            self.now += 50;
            self.e.drop(self.now, self.v.clone());
            self.run();
            self.calm();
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
        let mut d = Desk::new();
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
        let mut d = Desk::new();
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
        let mut d = Desk::new();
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
        assert!(d.moves - n <= 4, "{} times", d.moves - n);
        assert_eq!(d.place(1), own);
    }
    #[test]
    fn one_that_is_busy_has_not_said_that_it_needs_more() {
        let mut d = Desk::new();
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
        // One that moves by itself, such as with the keys of Windows, goes back.
        let was = d.place(1);
        d.now += 60_000;
        d.put(1, rect(0, 48, 1720, 1392));
        d.calm();
        assert_eq!(d.place(1), was);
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
        d.drag(2, rect(3500, 100, 850, 1376), (3600, 110));
        assert_eq!((d.order("b"), d.order("a")), (vec![2, 3], vec![1, 4]));
        // One that is not arranged joins there.
        d.v.seen.push(Seen { screen: 2, ..win(6, 7000) });
        d.calm();
        d.drag(6, rect(200, 100, 800, 600), d.place(1).centre());
        assert_eq!(d.order("a"), [6, 1, 4]);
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
        d.e = Engine::new(serde_json::from_str(&text).unwrap());
        d.e.see_screens(d.now, d.v.screens.clone());
        d.calm();
        assert_eq!((d.order("a"), d.e.layout("a")), (order, Layout::Main));
        assert_eq!(serde_json::to_string(&d.e.saved()).unwrap(), text);
        d.does(|e| e.set_on("a", false));
        assert_eq!(d.v.seen.iter().map(|s| s.place).collect::<Vec<_>>(), was);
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
