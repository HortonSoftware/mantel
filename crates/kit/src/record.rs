//! What a pass over a view leaves behind: everything on it, where it is, what it does and what it is called.
use crate::cells::Cells;
use crate::state::State;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::rc::Rc;

/// Tells one control from the others, from one pass to the next. It must not depend on where the control is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    /// For the parts of something, such as the rows of a list.
    pub const fn with(self, n: u64) -> Id {
        Id(mix(mix(self.0, 0x9e37_79b9), n))
    }
}
const fn mix(h: u64, n: u64) -> u64 {
    let x = (h ^ n).wrapping_mul(0xff51_afd7_ed55_8ccd);
    (x ^ (x >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53) ^ (x >> 29)
}
impl From<&str> for Id {
    fn from(s: &str) -> Id {
        Id(s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Text,
    Heading,
    Picture,
    Button,
    Switch,
    Slider,
    /// The whole of a segmented choice; its parts are `Option`.
    Choice,
    Option,
    Field,
    List,
    Row,
    Menu,
    MenuLine,
    Progress,
    /// Read out when it appears.
    Note,
}

/// The buttons a window has by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Minimise,
    Maximise,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot<A> {
    pub id: Id,
    /// As painted. In a strip it counts from the top of the whole content; [`Record::place`] knows where that is now.
    pub area: Rect,
    /// Where a click counts. At least as large as `area`.
    pub reach: Rect,
    pub radius: f32,
    pub action: Option<A>,
    pub frame: Option<Frame>,
    pub name: String,
    pub role: Role,
    /// What is in a field or how far something is, in words. A secret one says nothing.
    pub value: Option<String>,
    pub range: Option<Range>,
    /// On, chosen, checked; `None` for what cannot be.
    pub on: Option<bool>,
    /// Another menu comes out of it, and whether that is there now.
    pub opens: Option<bool>,
    pub disabled: bool,
    /// Never read out.
    pub secret: bool,
    /// Can be pulled out of the window, see [`crate::window::App::drag`].
    pub drags: bool,
    /// The part by which it is taken for that; pulling at any other draws a frame. `None`: all of it.
    pub grip: Option<Rect>,
    /// The list, choice or menu it is a part of, and its place there. The Tab key stops once per group.
    pub group: Option<Id>,
    pub index: usize,
    /// The row it is in.
    pub within: Option<Id>,
    pub strip: Option<Id>,
    pub popup: bool,
    /// Where the text of a field starts, how wide each step is, for a click in it.
    pub(crate) letters: Option<Letters>,
}

/// The left edge of every letter of a field, and the right edge of the last.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Letters(pub Vec<f32>);

impl<A> Spot<A> {
    pub fn can_act(&self) -> bool {
        !self.disabled && (self.action.is_some() || self.frame.is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Choice,
    List,
    /// Its places are in `cells`.
    Grid,
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: Id,
    pub kind: GroupKind,
    pub count: usize,
    /// For lists: from the top of one row to the next.
    pub step: f32,
    /// The row that had the focus last, looked up anew in every pass because lists change.
    pub current: Option<(usize, Id)>,
    pub cells: Option<Rc<Cells>>,
    /// See [`crate::Ui::eager`].
    pub eager: bool,
}
impl Group {
    /// From where to where one of a list or a grid reaches, from the top of the content.
    pub(crate) fn span(&self, i: usize) -> (f32, f32) {
        match &self.cells {
            Some(c) => (c.place(i).y, c.place(i).bottom()),
            None => (i as f32 * self.step, (i + 1) as f32 * self.step),
        }
    }
}

/// Scrolled content. Only the part between `from` and `to` is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub id: Id,
    pub view: Rect,
    pub from: f32,
    pub to: f32,
    pub total: f32,
    pub popup: bool,
}

/// How far the edges of a strip fade out while there is more behind them.
pub const SOFT: f32 = 18.0;

impl Strip {
    pub fn most(&self) -> f32 {
        (self.total - self.view.h).max(0.0)
    }
    pub fn covers(&self, scroll: f32) -> bool {
        self.from <= scroll && self.to >= (scroll + self.view.h).min(self.total)
    }
    /// What to paint: half as much again on either side, so that some scrolling needs no painting. What was painted stays while it will do.
    pub(crate) fn range(scroll: f32, view: f32, total: f32, was: Option<(f32, f32)>) -> (f32, f32) {
        if let Some((from, to)) = was.filter(|(from, to)| *from <= scroll && *to >= (scroll + view).min(total) && *to <= total) {
            return (from, to);
        }
        // A multiple of four falls on whole pixels at every scale Windows offers.
        let from = ((scroll - view * 0.5).max(0.0) / 4.0).floor() * 4.0;
        (from, (scroll + view * 1.5).min(total).max(from))
    }
    /// The scroll bar, just outside of the view on the right.
    pub fn thumb(&self, scroll: f32) -> Option<Rect> {
        if self.most() < 1.0 {
            return None;
        }
        let h = (self.view.h * self.view.h / self.total).max(28.0).min(self.view.h);
        Some(rect(self.view.right() + 4.0, self.view.y + (self.view.h - h) * (scroll / self.most()).clamp(0.0, 1.0), 4.0, h))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Popup<A> {
    pub id: Id,
    pub area: Rect,
    /// For a click beside it and the Escape key.
    pub dismiss: A,
}

/// What the compositor moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    pub id: Id,
    pub area: Rect,
    pub color: Color,
    pub shape: Shape,
    pub popup: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Glides to its place. One that lies `under` the picture shows through it.
    Slab {
        radius: f32,
        under: bool,
    },
    Caret,
    /// Runs along `area` over and over.
    Busy,
    /// Turns inside `area`; the number is how thick it is.
    BusyRing(f32),
}

#[derive(Clone, Debug)]
pub struct Record<A> {
    /// In reading order, which is also the order of the Tab key.
    pub spots: Vec<Spot<A>>,
    pub groups: Vec<Group>,
    pub strips: Vec<Strip>,
    pub movers: Vec<Mover>,
    pub popup: Option<Popup<A>>,
    /// In milliseconds since 1970: when the picture changes by itself, such as a clock. Without it nothing wakes up.
    pub wake: Option<u64>,
}

impl<A> Default for Record<A> {
    fn default() -> Self {
        Self { spots: vec![], groups: vec![], strips: vec![], movers: vec![], popup: None, wake: None }
    }
}

impl<A> Record<A> {
    pub fn spot(&self, id: Id) -> Option<&Spot<A>> {
        self.spots.iter().find(|s| s.id == id)
    }
    pub fn group(&self, id: Id) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }
    pub fn strip(&self, id: Id) -> Option<&Strip> {
        self.strips.iter().find(|s| s.id == id)
    }
    /// One of a grid in which choosing and opening are two things, see [`crate::Ui::eager`].
    pub(crate) fn is_eager(&self, s: &Spot<A>) -> bool {
        s.group.and_then(|g| self.group(g)).is_some_and(|g| g.eager)
    }
    pub(crate) fn member(&self, group: Id, index: usize) -> Option<&Spot<A>> {
        self.spots.iter().find(|s| s.group == Some(group) && s.index == index && s.role != Role::Text)
    }
    fn moved(&self, r: Rect, strip: Option<Id>, st: &State) -> (Rect, Option<Rect>) {
        match strip.and_then(|id| self.strip(id)) {
            Some(s) => (r.offset(s.view.x, s.view.y - st.scroll(s.id)), Some(s.view)),
            None => (r, None),
        }
    }
    /// Where it is in the window, whether or not that can be seen.
    pub fn place(&self, s: &Spot<A>, st: &State) -> Rect {
        self.moved(s.area, s.strip, st).0
    }
    /// The part of it that is not scrolled away.
    pub fn seen(&self, s: &Spot<A>, st: &State) -> Option<Rect> {
        let (r, view) = self.moved(s.area, s.strip, st);
        view.map_or(Some(r), |v| common(r, v))
    }
    /// What is at a point. The last one painted is on top. Nothing beside a popup can be reached.
    pub fn hit(&self, x: f32, y: f32, st: &State) -> Option<&Spot<A>> {
        self.spots.iter().rev().filter(|s| s.popup == self.popup.is_some() || s.frame.is_some()).filter(|s| s.action.is_some() || s.frame.is_some()).find(|s| {
            let (r, view) = self.moved(s.reach, s.strip, st);
            r.contains(x, y) && view.is_none_or(|v| v.contains(x, y))
        })
    }
}

pub(crate) fn common(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let r = rect(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y);
    (r.w > 0.0 && r.h > 0.0).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_are_painted_near_what_is_seen_only() {
        let (from, to) = Strip::range(5000.0, 400.0, 100_000.0, None);
        assert_eq!((from, to), (4800.0, 5600.0));
        assert_eq!(Strip::range(4900.0, 400.0, 100_000.0, Some((from, to))), (from, to), "still painted");
        assert_ne!(Strip::range(5300.0, 400.0, 100_000.0, Some((from, to))), (from, to));
        assert_eq!(Strip::range(0.0, 400.0, 100.0, None), (0.0, 100.0), "shorter than its view");
        assert_eq!(Strip::range(99_600.0, 400.0, 100_000.0, None).1, 100_000.0);
    }
    #[test]
    fn a_scroll_bar_is_there_only_with_something_to_scroll() {
        let s = Strip { id: "s".into(), view: rect(0.0, 10.0, 100.0, 200.0), from: 0.0, to: 200.0, total: 200.0, popup: false };
        assert_eq!(s.thumb(0.0), None);
        let s = Strip { total: 800.0, ..s };
        assert_eq!((s.thumb(0.0).unwrap().y, s.thumb(600.0).unwrap().bottom()), (10.0, 210.0));
    }
    #[test]
    fn ids_of_parts_differ() {
        let a = Id::from("list");
        let mut all: Vec<Id> = (0..1000).map(|i| a.with(i)).chain((0..1000).map(|i| Id::from("other").with(i))).collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 2000);
    }
}
