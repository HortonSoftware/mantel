//! What a window remembers between two passes: pointer, focus, scrolling. Every input goes through here and is decided from the
//! record alone, so all of it can be tested without a window.
use crate::controls::share;
use crate::record::*;
use crate::tokens::{Corner, Tokens};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    Enter,
    Space,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// The key for the context menu, or Shift+F10.
    Menu,
    Delete,
    Backspace,
    /// The two buttons at the side of a mouse, and the keys for them that some keyboards have.
    Back,
    Forward,
    /// F1 to F12.
    F(u8),
    Char(char),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The key is being held down.
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    On(bool),
    At(f32),
    Pick(usize),
    /// The letter of a field in front of which the caret should go. With `true` the mark reaches from where it was to there.
    Letter(usize, bool),
    /// In a grid: the Shift key and an arrow went from the first to the second. In an eager one any arrow does, see [`crate::Ui::eager`].
    Span(usize, usize),
    /// All of a field at once, from a screen reader or a program that dictates.
    Text(String),
    /// A program that reads the screen chooses one of an eager grid, which does not open it.
    Choose(Choose),
    /// In an eager grid: a frame is being drawn with the mouse, from beside the cells. It counts from the top of the whole content. `false`
    /// is the last one, when the mouse is let go.
    Frame(Rect, bool),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// This one and no other.
    Only,
    /// It too.
    Add,
    /// Not any more.
    Remove,
}

/// Something the person did.
#[derive(Clone, Debug, PartialEq)]
pub struct Act<A> {
    pub id: Id,
    pub action: A,
    pub value: Option<Value>,
}

/// How something was pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    Pointer(Mods),
    Key(Key, Mods),
    /// By a screen reader.
    #[default]
    Other,
}

/// What became of an input.
#[derive(Clone, Debug, PartialEq)]
pub struct Step<A> {
    pub act: Option<Act<A>>,
    pub frame: Option<Frame>,
    /// A context menu is wanted for this, at this point of the window.
    pub menu: Option<(Id, A, f32, f32)>,
    /// This is being pulled out.
    pub drag: Option<(Id, A)>,
    /// Somebody did something with it. If not, a key belongs to the program.
    pub used: bool,
    /// The view has to be painted. Without it moving the ring, the light and the strips is enough.
    pub paint: bool,
}
impl<A> Default for Step<A> {
    fn default() -> Self {
        Self { act: None, frame: None, menu: None, drag: None, used: false, paint: false }
    }
}
impl<A> Step<A> {
    fn used() -> Self {
        Self { used: true, ..Self::default() }
    }
    fn act(id: Id, action: A, value: Option<Value>) -> Self {
        // Acting nearly always changes what is shown.
        Self { act: Some(Act { id, action, value }), used: true, paint: true, ..Self::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Spot(Id),
    /// The value sent last.
    Slider(Id, f32),
    Field(Id, usize),
    /// Where on the thumb of a scroll bar it was taken.
    Bar(Id, f32),
    /// A frame over a grid: where it began, from the top of the whole content, and the view of that.
    Band(Id, (f32, f32), Rect),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    Spot(Id),
    /// A row that need not be painted yet.
    Row(Id, usize),
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pointer: Option<(f32, f32)>,
    /// Where it was pressed.
    pressed: (f32, f32),
    way: Way,
    hover: Option<Id>,
    held: Option<Held>,
    focus: Option<Id>,
    /// A row that gets the focus once it is on the record.
    seek: Option<(Id, usize)>,
    /// Which of the stops of the Tab key had the focus, in case it goes away.
    order: usize,
    /// The last input came from the keyboard, so the focus has to be seen.
    keyboard: bool,
    scroll: HashMap<Id, f32>,
    ranges: HashMap<Id, (f32, f32)>,
    current: HashMap<Id, (usize, Id)>,
    /// The popup that is open, and what had the focus before.
    popup: Option<(Id, Option<Id>)>,
    /// See [`State::pin`].
    pin: Option<Id>,
    /// Another window has the keyboard: no ring and no caret, but the focus stays where it is.
    pub away: bool,
}

/// The light under the pointer and the ring around the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marks {
    pub glow: Option<(Rect, f32)>,
    pub pressed: bool,
    pub ring: Option<(Rect, f32)>,
}

impl State {
    pub fn focus(&self) -> Option<Id> {
        self.focus
    }
    /// This slider or grip is being pulled right now.
    pub fn holds(&self, id: impl Into<Id>) -> bool {
        let id = id.into();
        matches!(self.held, Some(Held::Slider(i, _)) if i == id)
    }
    /// How the last thing was pressed.
    pub fn way(&self) -> Way {
        self.way
    }
    pub fn hover(&self) -> Option<Id> {
        self.hover
    }
    /// Where the pointer was last, if it is over the window or held.
    pub fn pointer(&self) -> Option<(f32, f32)> {
        self.pointer
    }
    /// The frame that is being drawn over a grid, see [`Value::Frame`]. It grows with scrolling, too, of which no act tells.
    pub fn band(&self) -> Option<(Id, Rect)> {
        let (Some(Held::Band(id, (fx, fy), view)), Some((x, y))) = (self.held, self.pointer) else { return None };
        let (x, y) = (x.clamp(view.x, view.right()) - view.x, y.clamp(view.y, view.bottom()) - view.y + self.scroll(id));
        Some((id, rect(x.min(fx), y.min(fy), (x - fx).abs(), (y - fy).abs())))
    }
    /// This one keeps the focus while it is scrolled away and not on the record, such as a field in a row. A click beside everything takes
    /// the focus from it.
    pub fn pin(&mut self, id: Option<Id>) {
        self.pin = id;
    }
    pub fn scroll(&self, strip: Id) -> f32 {
        self.scroll.get(&strip).copied().unwrap_or(0.0)
    }
    pub fn scroll_to(&mut self, strip: impl Into<Id>, y: f32) {
        self.scroll.insert(strip.into(), y.max(0.0));
    }
    pub(crate) fn range(&self, strip: Id) -> Option<(f32, f32)> {
        self.ranges.get(&strip).copied()
    }
    pub(crate) fn current(&self, group: Id) -> Option<(usize, Id)> {
        self.current.get(&group).copied()
    }
    /// Put the focus somewhere. `keys`: show it, as if the keyboard had done it.
    pub fn set_focus(&mut self, id: impl Into<Id>, keys: bool) {
        self.focus = Some(id.into());
        self.seek = None;
        self.keyboard = keys;
    }

    /// Put the focus on one of a list or a grid by its place, also if that is not on the record yet or far from the view.
    pub fn go_to(&mut self, group: impl Into<Id>, i: usize, keys: bool) {
        self.focus = None;
        self.seek = Some((group.into(), i));
        self.keyboard = keys;
    }

    /// After every pass over the view. True if the view has to be passed over again.
    #[must_use]
    pub fn settle<A>(&mut self, rec: &Record<A>) -> bool {
        self.ranges = rec.strips.iter().map(|s| (s.id, (s.from, s.to))).collect();
        for s in &rec.strips {
            if let Some(y) = self.scroll.get_mut(&s.id) {
                *y = y.min(s.most());
            }
        }
        let open = rec.popup.as_ref().map(|p| p.id);
        if self.popup.map(|p| p.0) != open {
            let before = self.popup.and_then(|p| p.1);
            match open {
                Some(id) => {
                    self.popup = Some((id, if self.popup.is_some() { before } else { self.focus }));
                    self.current.retain(|_, c| rec.spot(c.1).is_none_or(|s| !s.popup));
                    self.focus = None;
                    if self.keyboard {
                        self.focus_stop(rec, 0);
                    }
                }
                None => {
                    self.popup = None;
                    self.focus = before;
                }
            }
            self.held = None;
        }
        for g in &rec.groups {
            match (self.current.get(&g.id).copied(), g.current) {
                (Some((i, id)), None) if matches!(g.kind, GroupKind::List | GroupKind::Grid) => {
                    // The row is gone; the one that took its place is the nearest to it.
                    self.current.remove(&g.id);
                    if self.focus == Some(id) {
                        self.focus = None;
                        self.seek = (g.count > 0).then(|| (g.id, i.min(g.count - 1)));
                    }
                }
                (Some(_), Some(c)) => {
                    self.current.insert(g.id, c);
                }
                _ => {}
            }
        }
        self.current.retain(|g, _| rec.group(*g).is_some());
        let mut again = false;
        if let Some((group, i)) = self.seek {
            match rec.member(group, i) {
                Some(s) => {
                    let id = s.id;
                    self.focus_on(rec, id);
                }
                None if rec.group(group).is_some_and(|g| i < g.count) => again = self.reveal_row(rec, group, i),
                None => self.seek = None,
            }
        }
        if let Some(f) = self.focus {
            let far = self.current.values().any(|c| c.1 == f);
            if rec.spot(f).is_none_or(|s| !s.can_act()) && !far && self.pin != Some(f) {
                self.focus = None;
                let n = self.stops(rec).len();
                if n > 0 && self.keyboard {
                    self.focus_stop(rec, self.order.min(n - 1));
                }
            }
        }
        let held = match self.held {
            Some(Held::Spot(id) | Held::Slider(id, _) | Held::Field(id, _)) => rec.spot(id).is_some_and(|s| s.can_act()),
            Some(Held::Bar(id, _)) => rec.strip(id).is_some(),
            Some(Held::Band(id, from, _)) => rec.strip(id).is_some_and(|s| {
                self.held = Some(Held::Band(id, from, s.view));
                true
            }),
            None => true,
        };
        if !held {
            self.held = None;
        }
        self.look(rec);
        again
    }
    fn look<A>(&mut self, rec: &Record<A>) {
        self.hover = self.pointer.and_then(|(x, y)| rec.hit(x, y, self)).filter(|s| s.can_act()).map(|s| s.id);
    }

    pub fn marks<A>(&self, rec: &Record<A>, t: &Tokens) -> Marks {
        let spot = |id: Option<Id>| id.and_then(|id| rec.spot(id));
        let mut out = Marks::default();
        let held = match self.held {
            Some(Held::Spot(id)) => Some(id),
            _ => None,
        };
        // While something is held, nothing else lights up.
        let lit = spot(self.hover).filter(|s| self.held.is_none() || held == Some(s.id));
        if let Some(s) = lit.filter(|s| matches!(s.role, Role::Button | Role::Row | Role::MenuLine | Role::Switch) || (s.role == Role::Option && s.on != Some(true))) {
            // An outline in the colour of the highlight needs some distance from what is filled with it.
            let by = if t.contrast.is_some() && matches!(s.role, Role::Button | Role::Switch) { 4.0 } else { 0.0 };
            out.glow = rec.seen(s, self).map(|r| (r.inset(-by, -by), s.radius + t.round(by)));
            out.pressed = held.is_some();
        }
        // A field says that it takes the keyboard no matter how it got it.
        if let Some(s) = spot(self.focus).filter(|s| !self.away && (self.keyboard || s.role == Role::Field)) {
            let out_by = if matches!(s.role, Role::Row | Role::MenuLine | Role::Option | Role::Field) { 0.0 } else { 4.0 };
            // Of a grip the way is not what has the focus.
            let on = if s.role == Role::Slider && s.reach.w < s.area.w { Some(s.reach) } else { rec.seen(s, self) };
            out.ring = on.map(|r| {
                (r.inset(-out_by, -out_by), {
                    // What is round at any setting keeps a ring that runs along it.
                    let radius = s.radius.min(r.h / 2.0).min(t.corner(Corner::Full));
                    radius + if s.radius >= r.h / 2.0 { out_by } else { t.round(out_by) }
                })
            });
        }
        out
    }

    fn act<A: Clone>(&self, s: &Spot<A>, value: Option<Value>) -> Step<A> {
        if !s.can_act() {
            return Step::used();
        }
        if s.frame.is_some() {
            return Step { frame: s.frame, ..Step::used() };
        }
        let value = value.or(match s.role {
            Role::Switch => Some(Value::On(s.on != Some(true))),
            Role::Option => Some(Value::Pick(s.index)),
            _ => None,
        });
        s.action.clone().map_or_else(Step::used, |a| Step::act(s.id, a, value))
    }
    /// As if it had been clicked. For screen readers.
    pub fn press<A: Clone>(&mut self, rec: &Record<A>, id: Id) -> Step<A> {
        self.way = Way::Other;
        rec.spot(id).map_or_else(Step::default, |s| self.act(s, None))
    }
    /// Choose one of an eager grid. For screen readers.
    pub fn choose<A: Clone>(&mut self, rec: &Record<A>, id: Id, how: Choose) -> Step<A> {
        self.way = Way::Other;
        let Some(s) = rec.spot(id).filter(|s| rec.is_eager(s)) else { return Step::default() };
        if how == Choose::Only {
            self.focus_on(rec, id);
        }
        self.act(s, Some(Value::Choose(how)))
    }
    /// Give a slider a value. For screen readers.
    pub fn slide<A: Clone>(&mut self, rec: &Record<A>, id: Id, v: f32) -> Step<A> {
        self.way = Way::Other;
        match rec.spot(id).and_then(|s| s.range.map(|r| (s, r))) {
            Some((s, r)) if s.role == Role::Slider && v.is_finite() => self.act(s, Some(Value::At(round(&r, v)))),
            _ => Step::default(),
        }
    }

    /// Replace what is in a field. For screen readers.
    pub fn write<A: Clone>(&self, rec: &Record<A>, id: Id, text: String) -> Step<A> {
        rec.spot(id).filter(|s| s.role == Role::Field).map_or_else(Step::default, |s| self.act(s, Some(Value::Text(text))))
    }

    pub fn pointer_move<A: Clone>(&mut self, rec: &Record<A>, x: f32, y: f32) -> Step<A> {
        self.pointer = Some((x, y));
        let step = match self.held {
            Some(Held::Slider(id, last)) => match rec.spot(id).map(|s| (s, at(s, rec.place(s, self), x))) {
                Some((s, v)) if v != last => {
                    self.held = Some(Held::Slider(id, v));
                    self.act(s, Some(Value::At(v)))
                }
                _ => Step::used(),
            },
            Some(Held::Field(id, last)) => match rec.spot(id).map(|s| (s, letter(s, self.along(rec, s, x)))) {
                Some((s, i)) if i != last => {
                    self.held = Some(Held::Field(id, i));
                    self.act(s, Some(Value::Letter(i, true)))
                }
                _ => Step::used(),
            },
            Some(Held::Bar(id, grip)) => {
                let Some(s) = rec.strip(id) else { return Step::used() };
                let room = s.view.h - s.thumb(0.0).map_or(0.0, |t| t.h);
                let to = if room > 0.0 { (y - grip - s.view.y) / room * s.most() } else { 0.0 };
                Step { paint: self.roll(s, to), ..Step::used() }
            }
            // A hand that shakes a little still clicks.
            Some(Held::Spot(id)) if (x - self.pressed.0).hypot(y - self.pressed.1) > 5.0 => match rec.spot(id).filter(|s| s.drags && self.gripped(rec, s)) {
                Some(s) => {
                    self.held = None;
                    Step { drag: s.action.clone().map(|a| (id, a)), ..Step::used() }
                }
                None => self.begin_band(rec, id),
            },
            Some(Held::Band(..)) => self.framed(rec, true),
            _ => Step::default(),
        };
        self.look(rec);
        step
    }
    /// Whether it was pressed where it can be taken.
    fn gripped<A>(&self, rec: &Record<A>, s: &Spot<A>) -> bool {
        s.grip.is_none_or(|g| {
            let r = rec.place(s, self);
            g.offset(r.x - s.area.x, r.y - s.area.y).contains(self.pressed.0, self.pressed.1)
        })
    }
    /// A place in the window as a place in what is scrolled.
    fn along<A>(&self, rec: &Record<A>, s: &Spot<A>, x: f32) -> f32 {
        x - (rec.place(s, self).x - s.area.x)
    }
    fn begin_band<A: Clone>(&mut self, rec: &Record<A>, id: Id) -> Step<A> {
        let list = rec.spot(id).and_then(|s| s.group).unwrap_or(id);
        let (Some(_), Some(s)) = (rec.group(list).filter(|g| g.eager), rec.strip(list)) else { return Step::default() };
        let from = (self.pressed.0 - s.view.x, self.pressed.1 - s.view.y + self.scroll(list));
        self.held = Some(Held::Band(list, from, s.view));
        self.framed(rec, true)
    }
    fn framed<A: Clone>(&self, rec: &Record<A>, more: bool) -> Step<A> {
        let Some((id, r)) = self.band() else { return Step::used() };
        rec.spot(id).map_or_else(Step::used, |s| self.act(s, Some(Value::Frame(r, more))))
    }
    pub fn pointer_gone(&mut self) {
        self.pointer = None;
        self.hover = None;
        // While the window has the mouse to itself this is not called, so nobody is dragging.
        self.held = None;
    }
    /// Something else took the mouse away.
    pub fn pointer_lost(&mut self) {
        self.held = None;
    }
    pub fn pointer_down<A: Clone>(&mut self, rec: &Record<A>, x: f32, y: f32, mods: Mods) -> Step<A> {
        self.pointer = Some((x, y));
        (self.pressed, self.way) = ((x, y), Way::Pointer(mods));
        self.keyboard = false;
        self.look(rec);
        let popup = rec.popup.is_some();
        let bar = rec.strips.iter().filter(|s| s.popup == popup).find_map(|s| s.thumb(self.scroll(s.id)).filter(|t| t.inset(-4.0, 0.0).contains(x, y)).map(|t| Held::Bar(s.id, y - t.y)));
        if let Some(b) = bar {
            self.held = Some(b);
            return Step::used();
        }
        let Some(s) = rec.hit(x, y, self) else {
            return match &rec.popup {
                Some(p) if !p.area.contains(x, y) => Step::act(p.id, p.dismiss.clone(), None),
                None if self.pin.is_some() && self.focus == self.pin => {
                    self.focus = None;
                    Step { paint: true, ..Step::used() }
                }
                _ => Step::default(),
            };
        };
        if !s.can_act() {
            return Step::used();
        }
        // A field paints its caret, so gaining and losing the focus there has to be painted.
        let typing = |id: Option<Id>| id.and_then(|id| rec.spot(id)).is_some_and(|s| s.role == Role::Field);
        let was = typing(self.focus);
        // A click beside the cells of a grid leaves the focus on one of them.
        if s.frame.is_none() && s.role != Role::List {
            self.focus_on(rec, s.id);
        } else if self.pin.is_some() && self.focus == self.pin {
            self.focus = None;
        }
        let mut step = match s.role {
            Role::Slider => {
                let v = at(s, rec.place(s, self), x);
                self.held = Some(Held::Slider(s.id, v));
                self.act(s, Some(Value::At(v)))
            }
            Role::Field => {
                let i = letter(s, self.along(rec, s, x));
                self.held = Some(Held::Field(s.id, i));
                self.act(s, Some(Value::Letter(i, mods.shift)))
            }
            _ => {
                self.held = Some(Held::Spot(s.id));
                Step::used()
            }
        };
        step.paint |= was != typing(self.focus);
        step
    }
    pub fn pointer_up<A: Clone>(&mut self, rec: &Record<A>, x: f32, y: f32) -> Step<A> {
        self.pointer = Some((x, y));
        let last = self.band().map(|_| self.framed(rec, false));
        let held = self.held.take();
        self.look(rec);
        if let Some(step) = last {
            return step;
        }
        match held {
            // Letting go somewhere else changes one's mind.
            Some(Held::Spot(id)) => rec.hit(x, y, self).filter(|s| s.id == id).map_or_else(Step::used, |s| self.act(s, None)),
            Some(_) => Step::used(),
            None => Step::default(),
        }
    }
    pub fn context<A: Clone>(&mut self, rec: &Record<A>, x: f32, y: f32) -> Step<A> {
        let Some((id, action)) = rec.hit(x, y, self).filter(|s| s.can_act()).and_then(|s| Some((s.id, s.action.clone()?))) else {
            // Beside a menu it closes that. Whoever has the window asks once more after it, for what is there then.
            return match &rec.popup {
                Some(p) if !p.area.contains(x, y) => Step::act(p.id, p.dismiss.clone(), None),
                _ => Step::default(),
            };
        };
        if let Some(g) = rec.group(id) {
            // Beside the cells. The focus stays on one of them.
            return if g.eager { Step { menu: Some((id, action, x, y)), paint: true, ..Step::used() } } else { Step::default() };
        }
        self.focus_on(rec, id);
        Step { menu: Some((id, action, x, y)), paint: true, ..Step::used() }
    }
    /// `by` in units of the view; positive goes down.
    pub fn wheel<A>(&mut self, rec: &Record<A>, x: f32, y: f32, by: f32) -> Step<A> {
        let popup = rec.popup.is_some();
        let Some(s) = rec.strips.iter().rev().find(|s| s.popup == popup && s.view.contains(x, y)) else { return Step::default() };
        let paint = self.roll(s, self.scroll(s.id) + by);
        self.look(rec);
        Step { paint, ..Step::used() }
    }
    /// True if what comes into view is not painted.
    fn roll(&mut self, s: &Strip, to: f32) -> bool {
        let to = to.clamp(0.0, s.most());
        self.scroll.insert(s.id, to);
        !s.covers(to)
    }

    pub fn key<A: Clone>(&mut self, rec: &Record<A>, key: Key, m: Mods) -> Step<A> {
        let typing = |id: Option<Id>| id.and_then(|id| rec.spot(id)).is_some_and(|s| s.role == Role::Field);
        let was = typing(self.focus);
        self.way = Way::Key(key, m);
        let mut step = self.key_inner(rec, key, m);
        if step.used {
            self.keyboard = true;
            step.paint |= was != typing(self.focus);
            self.look(rec);
        }
        step
    }
    fn key_inner<A: Clone>(&mut self, rec: &Record<A>, key: Key, m: Mods) -> Step<A> {
        if m.alt || (m.ctrl && key != Key::Tab) {
            return Step::default();
        }
        match (key, &rec.popup) {
            (Key::Escape, Some(p)) => return Step::act(p.id, p.dismiss.clone(), None),
            (Key::Escape, None) => return Step::default(),
            (Key::Tab, _) if m.ctrl => return Step::default(),
            (Key::Tab, _) => {
                let n = self.stops(rec).len();
                if n == 0 {
                    return Step::default();
                }
                let to = match (self.stop_of(rec), m.shift) {
                    (Some(i), false) => (i + 1) % n,
                    (Some(i), true) => (i + n - 1) % n,
                    (None, false) => 0,
                    (None, true) => n - 1,
                };
                return Step { paint: self.focus_stop(rec, to), ..Step::used() };
            }
            _ => {}
        }
        let group = self.current.iter().find(|(_, c)| Some(c.1) == self.focus).map(|(g, _)| *g);
        let spot = self.focus.and_then(|f| rec.spot(f));
        if let Some(g) = group.and_then(|g| rec.group(g)) {
            if let Some(step) = self.key_in_group(rec, g, key, m.shift) {
                return step;
            }
        }
        let Some(s) = spot else {
            // The first arrow in a menu opened with the mouse.
            let arrow = matches!(key, Key::Down | Key::Up | Key::Home | Key::End);
            let menu = rec.groups.iter().find(|g| g.kind == GroupKind::Menu && rec.spot(g.id).is_some_and(|s| s.popup));
            return match menu.filter(|_| arrow && self.focus.is_none()) {
                Some(g) => {
                    let back = matches!(key, Key::Up | Key::End);
                    self.step_in_menu(rec, g, if back { g.count } else { usize::MAX }, if back { -1 } else { 1 })
                }
                None => Step::default(),
            };
        };
        match (key, s.role) {
            (Key::Menu, _) => {
                let r = rec.place(s, self);
                s.action.clone().map_or_else(Step::default, |a| Step { menu: Some((s.id, a, r.x + 12.0, r.bottom())), paint: true, ..Step::used() })
            }
            (_, Role::Field) => Step::default(),
            // A held key would press again and again.
            (Key::Enter | Key::Space, _) if m.repeat => Step::used(),
            (Key::Enter | Key::Space, role) if !matches!(role, Role::Slider | Role::List) => self.act(s, None),
            (_, Role::Slider) => {
                let Some(r) = s.range else { return Step::default() };
                let one = if r.step > 0.0 { r.step } else { (r.max - r.min) / 50.0 };
                let v = match key {
                    Key::Left | Key::Down => r.value - one,
                    Key::Right | Key::Up => r.value + one,
                    Key::PageDown => r.value - one.max((r.max - r.min) / 10.0),
                    Key::PageUp => r.value + one.max((r.max - r.min) / 10.0),
                    Key::Home => r.min,
                    Key::End => r.max,
                    _ => return Step::default(),
                };
                self.act(s, Some(Value::At(round(&r, v))))
            }
            _ => Step::default(),
        }
    }
    fn key_in_group<A: Clone>(&mut self, rec: &Record<A>, g: &Group, key: Key, shift: bool) -> Option<Step<A>> {
        let i = self.current.get(&g.id)?.0;
        let last = g.count.checked_sub(1)?;
        match g.kind {
            GroupKind::List => {
                let page = rec.strip(g.id).map_or(1, |s| ((s.view.h / g.step) as usize).max(1));
                let to = match key {
                    Key::Up => i.saturating_sub(1),
                    Key::Down => (i + 1).min(last),
                    Key::PageUp => i.saturating_sub(page),
                    Key::PageDown => (i + page).min(last),
                    Key::Home => 0,
                    Key::End => last,
                    _ => return None,
                };
                Some(Step { paint: self.focus_row(rec, g.id, to), ..Step::used() })
            }
            GroupKind::Grid => {
                let to = g.cells.as_ref()?.step(i, key, rec.strip(g.id).map_or(0.0, |s| s.view.h))?;
                let paint = self.focus_row(rec, g.id, to);
                let mark = rec.spot(g.id).filter(|_| shift || g.eager).and_then(|s| s.action.clone());
                Some(mark.map_or_else(|| Step { paint, ..Step::used() }, |a| Step::act(g.id, a, Some(Value::Span(i, to)))))
            }
            GroupKind::Choice => {
                let to = match key {
                    Key::Left | Key::Up => i.saturating_sub(1),
                    Key::Right | Key::Down => (i + 1).min(last),
                    Key::Home => 0,
                    Key::End => last,
                    _ => return None,
                };
                let s = rec.member(g.id, to)?;
                self.focus_on(rec, s.id);
                Some(if s.on == Some(true) { Step::used() } else { self.act(s, None) })
            }
            GroupKind::Menu => match key {
                Key::Up => Some(self.step_in_menu(rec, g, i, -1)),
                Key::Down => Some(self.step_in_menu(rec, g, i, 1)),
                Key::Home => Some(self.step_in_menu(rec, g, usize::MAX, 1)),
                Key::End => Some(self.step_in_menu(rec, g, g.count, -1)),
                Key::Char(c) => {
                    let starts = |s: &&Spot<A>| s.can_act() && s.name.to_lowercase().starts_with(&c.to_lowercase().to_string());
                    let s = (1..=g.count).filter_map(|k| rec.member(g.id, (i + k) % g.count)).find(starts)?;
                    self.focus_on(rec, s.id);
                    Some(Step::used())
                }
                _ => None,
            },
        }
    }
    /// Round and round, past what cannot be chosen.
    fn step_in_menu<A>(&mut self, rec: &Record<A>, g: &Group, from: usize, by: isize) -> Step<A> {
        let n = g.count as isize;
        let from = if from == usize::MAX { -1 } else { from as isize };
        let next = (1..=n).filter_map(|k| rec.member(g.id, (from + by * k).rem_euclid(n) as usize)).find(|s| s.can_act()).map(|s| s.id);
        if let Some(id) = next {
            self.focus_on(rec, id);
        }
        Step::used()
    }

    /// Where the Tab key stops: every control, but only one part of each group, and only the controls of the current row.
    fn stops<A>(&self, rec: &Record<A>) -> Vec<Stop> {
        let popup = rec.popup.is_some();
        let mut out = vec![];
        let mut rows = vec![];
        for s in rec.spots.iter().filter(|s| s.popup == popup) {
            if let Some(g) = rec.group(s.id) {
                let chosen = || rec.spots.iter().find(|s| s.group == Some(g.id) && s.on == Some(true) && s.can_act()).map(|s| s.index);
                let able = |i: &usize| matches!(g.kind, GroupKind::List | GroupKind::Grid) || rec.member(g.id, *i).is_some_and(|s| s.can_act());
                let last = self.current.get(&g.id).map(|c| c.0).filter(|i| *i < g.count);
                let at = if g.kind == GroupKind::Choice { chosen().or(last) } else { last.or_else(chosen) };
                if let Some(i) = at.filter(able).or_else(|| (0..g.count).find(able)) {
                    let row = rec.member(g.id, i);
                    rows.extend(row.map(|s| s.id));
                    out.push(Stop::Row(g.id, i));
                }
            } else if s.group.is_none() && s.frame.is_none() && s.can_act() && s.within.is_none_or(|w| rows.contains(&w)) {
                out.push(Stop::Spot(s.id));
            }
        }
        out
    }
    fn stop_of<A>(&self, rec: &Record<A>) -> Option<usize> {
        let f = self.focus?;
        let group = self.current.iter().find(|(_, c)| c.1 == f).map(|(g, _)| *g);
        self.stops(rec).iter().position(|s| match s {
            Stop::Spot(id) => *id == f,
            Stop::Row(g, _) => Some(*g) == group,
        })
    }
    /// True if the view has to be painted for it.
    fn focus_stop<A>(&mut self, rec: &Record<A>, n: usize) -> bool {
        match self.stops(rec).get(n) {
            Some(Stop::Spot(id)) => self.focus_on(rec, *id),
            Some(Stop::Row(g, i)) => self.focus_row(rec, *g, *i),
            None => false,
        }
    }
    fn focus_row<A>(&mut self, rec: &Record<A>, group: Id, i: usize) -> bool {
        match rec.member(group, i).map(|s| s.id) {
            Some(id) => self.focus_on(rec, id),
            None => {
                self.seek = Some((group, i));
                self.reveal_row(rec, group, i);
                true
            }
        }
    }
    fn focus_on<A>(&mut self, rec: &Record<A>, id: Id) -> bool {
        self.focus = Some(id);
        self.seek = None;
        let Some(s) = rec.spot(id) else { return false };
        if let Some(g) = s.group {
            self.current.insert(g, (s.index, id));
        } else if let Some(row) = s.within.and_then(|w| rec.spot(w)) {
            // A click on a button in a row makes that row the current one.
            if let Some(g) = row.group {
                self.current.insert(g, (row.index, row.id));
            }
        }
        self.order = self.stop_of(rec).unwrap_or(0);
        s.strip.and_then(|v| rec.strip(v)).is_some_and(|v| self.reveal(v, s.area.y, s.area.bottom()))
    }
    fn reveal_row<A>(&mut self, rec: &Record<A>, group: Id, i: usize) -> bool {
        let (Some(g), Some(v)) = (rec.group(group), rec.strip(group)) else { return false };
        let (top, bottom) = g.span(i);
        self.reveal(v, top, bottom)
    }
    /// Scroll just far enough, with a little room, since the edges of a view fade.
    fn reveal(&mut self, v: &Strip, top: f32, bottom: f32) -> bool {
        let was = self.scroll(v.id);
        let room = SOFT.min(((v.view.h - (bottom - top)) / 2.0).max(0.0));
        let to = was.max(bottom + room - v.view.h).min((top - room).max(0.0));
        self.roll(v, to)
    }
    /// Go to something that is on the record. For screen readers.
    pub fn focus_at<A>(&mut self, rec: &Record<A>, id: Id) {
        if rec.spot(id).is_some_and(|s| s.can_act() && s.frame.is_none() && s.role != Role::List) {
            self.keyboard = true;
            self.focus_on(rec, id);
        }
    }
    /// Scroll something into view. For screen readers.
    pub fn show<A>(&mut self, rec: &Record<A>, id: Id) -> Step<A> {
        let paint = rec.spot(id).and_then(|s| Some((rec.strip(s.strip?)?, s.area))).is_some_and(|(v, r)| self.reveal(v, r.y, r.bottom()));
        Step { paint, ..Step::used() }
    }
}

fn round(r: &Range, v: f32) -> f32 {
    let v = if r.step > 0.0 { r.min + ((v - r.min) / r.step).round() * r.step } else { v };
    v.clamp(r.min.min(r.max), r.max.max(r.min))
}
/// The value of a slider with the pointer at `x`. Its round start is not part of the way.
fn at<A>(s: &Spot<A>, r: Rect, x: f32) -> f32 {
    let Some(range) = s.range else { return 0.0 };
    let way = (r.w - r.h).max(1.0);
    let v = ((x - r.x - r.h / 2.0) / way).clamp(0.0, 1.0);
    let v = round(&range, range.min + (range.max - range.min) * v);
    // Not a number would compare as different for ever.
    if v.is_finite() {
        v
    } else {
        range.min + share(&range)
    }
}
fn letter<A>(s: &Spot<A>, x: f32) -> usize {
    let Some(Letters(edges)) = &s.letters else { return 0 };
    let near = |i: &usize| (edges[*i] - x).abs();
    (0..edges.len()).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(0)
}
