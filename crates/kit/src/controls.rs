//! The controls. Each is one function that paints and records in the same breath.
use crate::cells::Cells;
use crate::glyph::Glyph;
use crate::record::*;
use crate::tokens::*;
use crate::ui::Ui;
use smooth_compose::{Align, Bitmap, TextStyle};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// The one that is most likely wanted. One per window.
    Primary,
    #[default]
    Plain,
    /// Takes something away.
    Danger,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Button<'a> {
    pub label: &'a str,
    pub glyph: Option<Glyph>,
    pub kind: Kind,
    pub disabled: bool,
}
impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, ..Default::default() }
    }
    pub fn primary(label: &'a str) -> Self {
        Self { label, kind: Kind::Primary, ..Default::default() }
    }
    pub fn danger(label: &'a str) -> Self {
        Self { label, kind: Kind::Danger, ..Default::default() }
    }
    pub fn glyph(self, g: impl Into<Glyph>) -> Self {
        Self { glyph: Some(g.into()), ..self }
    }
    pub fn disabled(self, disabled: bool) -> Self {
        Self { disabled, ..self }
    }
}

/// The program edits; the field shows. `caret` and `select` count letters.
#[derive(Clone, Copy, Debug, Default)]
pub struct Field<'a> {
    /// For screen readers, and shown while the field is empty unless there is a `hint`.
    pub label: &'a str,
    pub hint: &'a str,
    pub text: &'a str,
    pub caret: usize,
    pub select: Option<(usize, usize)>,
    pub glyph: Option<Glyph>,
    /// Shown as dots, and kept from the record.
    pub secret: bool,
    pub disabled: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Row<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub glyph: Option<Glyph>,
    pub picture: Option<&'a Bitmap>,
    /// Small, at the end of the line.
    pub meta: &'a str,
    pub chosen: bool,
    pub disabled: bool,
    /// Room kept free at the end for controls.
    pub end: f32,
}
impl<'a> Row<'a> {
    pub fn new(title: &'a str) -> Self {
        Self { title, ..Default::default() }
    }
}

/// How many rows there are and which is which. The rows themselves are only asked for when they are near.
pub struct Rows<'a> {
    pub count: usize,
    pub height: f32,
    pub gap: f32,
    /// What stays the same about a row when others come and go, or the focus would end up on its neighbour.
    pub key: &'a dyn Fn(usize) -> u64,
}

/// It stands for the words of a menu line, and not beside them.
fn wide(p: &Bitmap) -> bool {
    p.w > 2 * p.h
}
#[derive(Clone, Default)]
pub struct MenuLine<'a> {
    pub label: &'a str,
    pub glyph: Option<Glyph>,
    /// In place of the glyph. One that is much wider than high stands in place of the label, which then is only its name. It is made for a
    /// light ground, so on a dark menu it gets one.
    pub picture: Option<&'a Bitmap>,
    /// The keys that do the same.
    pub keys: &'a str,
    pub checked: bool,
    pub danger: bool,
    pub disabled: bool,
    /// Begins a new group.
    pub apart: bool,
    /// What a double click would do.
    pub strong: bool,
    /// Another menu comes out of it.
    pub opens: bool,
}
impl<'a> MenuLine<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// From 0 to 1.
    Share(f32),
    /// Fills by itself between two times, in milliseconds since 1970.
    Span {
        from: u64,
        until: u64,
    },
    Busy,
}
impl Level {
    /// The share now, and when it is worth painting again if it is shown in `steps` steps.
    fn at(self, now: u64, steps: f32) -> (Option<f32>, Option<u64>) {
        match self {
            Level::Share(v) => (Some(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }), None),
            Level::Busy => (None, None),
            Level::Span { from, until } => {
                let all = until.saturating_sub(from).max(1);
                let v = now.saturating_sub(from) as f64 / all as f64;
                let step = (all as f64 / steps.max(1.0) as f64).ceil().max(100.0) as u64;
                (Some(v.min(1.0) as f32), (v < 1.0).then(|| now.max(from) + step))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Good,
    Warning,
    Bad,
}
impl Tone {
    fn look(self) -> (Glyph, Ink) {
        let (g, i) = match self {
            Tone::Neutral => ("info", Ink::Accent),
            Tone::Good => ("check", Ink::Good),
            Tone::Warning => ("warning", Ink::Warn),
            Tone::Bad => ("error", Ink::Bad),
        };
        (g.into(), i)
    }
}

const MENU_PAD: f32 = 6.0;
const MENU_APART: f32 = 9.0;

impl<A: Clone> Ui<'_, '_, A> {
    /// Glyph and word as one, in the middle of `r`.
    fn face(&mut self, r: Rect, label: &str, glyph: Option<Glyph>, col: Color) {
        let (size, gap) = (self.t.glyph(), self.t.space(Space::Tight));
        let lead = glyph.map_or(0.0, |_| size + gap);
        let w = self.width(label, Type::Strong).min(r.w - lead - 2.0 * gap);
        let x = r.cx() - (w + lead) / 2.0;
        if let Some(g) = glyph {
            self.draw_glyph(g, self.beside(rect(x, r.y, size, r.h)), size, col);
        }
        self.draw_text(label, rect(x + lead, r.y, w + 1.0, r.h), TextStyle { color: col, ..self.t.style(Type::Strong, Ink::Text) });
    }
    pub fn button_width(&self, b: &Button) -> f32 {
        self.width(b.label, Type::Strong) + b.glyph.map_or(0.0, |_| self.t.glyph() + self.t.space(Space::Tight)) + 2.0 * self.t.space(Space::Edge)
    }
    pub fn button(&mut self, id: impl Into<Id>, r: Rect, b: Button, action: A) {
        let (fill, ink) = match b.kind {
            _ if b.disabled => (Fill::Track, Ink::Disabled),
            Kind::Primary => (Fill::Accent, Ink::OnAccent),
            Kind::Plain => (Fill::Track, Ink::Text),
            Kind::Danger => (Fill::Danger, Ink::OnDanger),
        };
        let (mut col, edge) = (self.t.fill(fill), self.t.edge(fill).map(|_| self.t.ink(ink)));
        if b.disabled && edge.is_none() {
            col.a *= 0.5;
        }
        self.surface_as(r, Corner::Control, col, edge);
        self.face(r, b.label, b.glyph, self.t.ink(ink));
        let radius = self.t.corner(Corner::Control);
        let s = self.spot(id.into(), r, Role::Button, b.label);
        (s.action, s.disabled, s.radius) = (Some(action), b.disabled, radius);
    }
    /// Only a glyph, without a surface until the pointer is there. `name` is for screen readers.
    pub fn icon_button(&mut self, id: impl Into<Id>, r: Rect, g: impl Into<Glyph>, name: &str, disabled: bool, action: A) {
        self.draw_glyph(g.into(), r, self.t.glyph(), self.ink(if disabled { Ink::Disabled } else { Ink::Text }));
        let radius = self.t.corner(Corner::Inner);
        let s = self.spot(id.into(), r, Role::Button, name);
        (s.action, s.disabled, s.radius) = (Some(action), disabled, radius);
    }
    /// One of several tools. The chosen one lies on a slab that glides from tool to tool; `set` is the same for all of them.
    #[allow(clippy::too_many_arguments)]
    pub fn tool(&mut self, set: impl Into<Id>, id: impl Into<Id>, r: Rect, g: impl Into<Glyph>, name: &str, chosen: bool, action: A) {
        let radius = self.t.corner(Corner::Inner);
        if chosen {
            self.mover(set.into(), r, self.t.fill(Fill::Accent), Shape::Slab { radius, under: true });
        }
        self.draw_glyph(g.into(), r, self.t.glyph(), self.ink(if chosen { Ink::OnAccent } else { Ink::Text }));
        let s = self.spot(id.into(), r, Role::Button, name);
        (s.action, s.on, s.radius) = (Some(action), Some(chosen), radius);
    }
    /// One of the buttons in the title area.
    pub(crate) fn frame_button(&mut self, r: Rect, g: &str, name: &str, frame: Frame) {
        // The font has a heavier cross of its own that goes with the other two.
        let g = if frame == Frame::Close { Glyph(Some('\u{e8bb}')) } else { g.into() };
        self.draw_glyph(g, r, 10.0, self.t.ink(Ink::Text));
        let radius = self.t.corner(Corner::Inner);
        let s = self.spot(Id::from("frame").with(frame as u64), r, Role::Button, name);
        (s.frame, s.radius) = (Some(frame), radius);
    }

    /// How large a switch is.
    pub fn switch_size(&self) -> (f32, f32) {
        let k = self.t.text_scale.min(1.5);
        (40.0 * k, 22.0 * k)
    }
    /// At the right end of `r`, all of which can be clicked. Its new state comes as [`crate::Value::On`].
    pub fn switch(&mut self, id: impl Into<Id>, r: Rect, name: &str, on: bool, disabled: bool, action: A) {
        let id = id.into();
        let (w, h) = self.switch_size();
        let a = rect(r.right() - w, r.cy() - h / 2.0, w, h);
        let contrast = self.t.contrast.is_some();
        let fill = if on && !(disabled && contrast) { Fill::Accent } else { Fill::Track };
        let mut col = self.t.fill(fill);
        if disabled && !contrast {
            col.a *= 0.5;
        }
        let ink = match (disabled, on) {
            (true, true) if !contrast => Ink::OnAccent,
            (true, _) => Ink::Disabled,
            (_, true) => Ink::OnAccent,
            _ => Ink::Text,
        };
        self.surface_as(a, Corner::Full, col, self.t.edge(fill).map(|_| self.t.ink(ink)));
        let d = h - 6.0;
        let knob = rect(if on { a.right() - 3.0 - d } else { a.x + 3.0 }, a.y + 3.0, d, d);
        // Paler than text: the knob is large.
        let c = self.t.ink(ink);
        let weak = if contrast || (on && !disabled) { 1.0 } else { 0.8 };
        self.mover(id, knob, c.alpha(c.a * weak), Shape::Slab { radius: d / 2.0, under: false });
        let s = self.spot(id, a, Role::Switch, name);
        (s.action, s.disabled, s.radius, s.on, s.reach) = (Some(action), disabled, h / 2.0, Some(on), r);
    }

    /// The new value comes as [`crate::Value::At`], also while it is being dragged.
    pub fn slider(&mut self, id: impl Into<Id>, r: Rect, name: &str, glyph: Option<Glyph>, range: Range, action: A) {
        let v = share(&range);
        self.surface(r, Corner::Full, Fill::Track);
        // Never shorter than round, so the glyph always lies on the filled part.
        self.surface(rect(r.x, r.y, r.h + (r.w - r.h) * v, r.h), Corner::Full, Fill::Accent);
        if let Some(g) = glyph {
            self.draw_glyph(g, rect(r.x, r.y, r.h, r.h), self.t.glyph(), self.t.ink(Ink::OnAccent));
        }
        let s = self.spot(id.into(), r, Role::Slider, name);
        (s.action, s.radius, s.range) = (Some(action), r.h / 2.0, Some(range));
    }

    /// Something that is pulled along `way`, such as the end of a part that is marked there. It is painted by the program, in `grip`,
    /// and may lie on another one. Its value comes like that of a slider.
    pub fn grip(&mut self, id: impl Into<Id>, way: Rect, grip: Rect, name: &str, range: Range, action: A) {
        // The way of a slider begins and ends half its height within it.
        let h = 2.0;
        let s = self.spot(id.into(), rect(way.x - h / 2.0, way.cy() - h / 2.0, way.w + h, h), Role::Slider, name);
        (s.action, s.reach, s.radius, s.range) = (Some(action), grip, grip.w.min(grip.h) / 2.0, Some(range));
    }

    /// One of a few. The place of the chosen one comes as [`crate::Value::Pick`].
    pub fn choice(&mut self, id: impl Into<Id>, r: Rect, name: &str, options: &[&str], chosen: usize, action: A) {
        let id = id.into();
        // The chosen part lies under the picture, so a well that lets nothing through would hide it.
        let well = if self.t.contrast.is_some() { Color::BLACK.alpha(0.0) } else { self.t.fill(Fill::Well) };
        self.surface_as(r, Corner::Control, well, self.t.edge(Fill::Well));
        let (radius, count) = (self.t.corner(Corner::Inner), options.len());
        self.spot(id, r, Role::Choice, name);
        self.rec.groups.push(Group { id, kind: GroupKind::Choice, count, step: 0.0, current: None, cells: None, eager: false });
        let cells = r.inset(3.0, 3.0).columns(count.max(1), 0.0);
        if let Some(c) = cells.get(chosen).filter(|_| chosen < count) {
            self.mover(id, *c, self.t.fill(Fill::Raised), Shape::Slab { radius, under: true });
        }
        for (i, (label, cell)) in options.iter().zip(cells).enumerate() {
            let on = i == chosen;
            let (ty, ink) = if on { (Type::Strong, Ink::OnRaised) } else { (Type::Body, Ink::Dim) };
            self.draw_text(label, cell.inset(4.0, 0.0), TextStyle { align: Align::Center, ..self.t.style(ty, ink) });
            self.member(id, i, |ui| {
                let s = ui.spot(id.with(i as u64), cell, Role::Option, label);
                (s.action, s.on, s.radius) = (Some(action.clone()), Some(on), radius);
            });
        }
    }

    /// Signs that each have a place of their own in `r`, such as on a map, and are painted by the program: where, what a screen reader
    /// says, and whether it is the chosen one. The Tab key stops once, and the arrows go from one to the next. Which one it was comes as
    /// [`crate::Value::Pick`].
    pub fn signs(&mut self, id: impl Into<Id>, r: Rect, name: &str, all: &[(Rect, String, bool)], action: A) {
        let id = id.into();
        self.spot(id, r, Role::Choice, name);
        self.rec.groups.push(Group { id, kind: GroupKind::Choice, count: all.len(), step: 0.0, current: None, cells: None, eager: false });
        for (i, (r, name, on)) in all.iter().enumerate() {
            self.member(id, i, |ui| {
                let s = ui.spot(id.with(i as u64), *r, Role::Option, name);
                (s.action, s.on, s.radius) = (Some(action.clone()), Some(*on), r.h.min(r.w) / 2.0);
            });
        }
    }

    /// A click in it comes as [`crate::Value::Letter`]; the program moves its caret there.
    pub fn field(&mut self, id: impl Into<Id>, r: Rect, f: Field, action: A) {
        let id = id.into();
        self.surface(r, Corner::Control, Fill::Well);
        let mut a = r.inset(self.t.space(Space::Gap), 0.0);
        let ink = if f.disabled { Ink::Disabled } else { Ink::Text };
        if let Some(g) = f.glyph {
            let size = self.t.glyph();
            let at = a.cut_left(size + self.t.space(Space::Tight));
            self.draw_glyph(g, self.beside(rect(at.x, at.y, size, at.h)), size, self.t.ink(if f.disabled { Ink::Disabled } else { Ink::Dim }));
        }
        let shown = if f.secret { "\u{2022}".repeat(f.text.chars().count()) } else { f.text.to_string() };
        let ends = self.char_at(&shown, Type::Body).0;
        let end = |i: usize| ends[i.min(ends.len() - 1)];
        let focus = self.has_focus(id) && !f.disabled;
        // A text that is too long moves just far enough for the caret to be seen.
        let all = end(usize::MAX);
        let shift = if focus { (end(f.caret) - a.w + 12.0).clamp(0.0, (all - a.w + 2.0).max(0.0)) } else { 0.0 };
        let line = self.t.line(Type::Body) + 2.0;
        if shown.is_empty() {
            self.draw_text(if f.hint.is_empty() { f.label } else { f.hint }, a, self.t.style(Type::Body, Ink::Faint));
        } else {
            let select = f.select.filter(|(from, to)| focus && from != to);
            let contrast = self.t.contrast;
            let mark = contrast.map_or(self.t.fill(Fill::Accent).alpha(0.4), |c| c.highlight);
            let (style, round) = (self.t.style(Type::Body, ink), self.t.round(3.0));
            self.paint(|p| {
                p.clip(a);
                let whole = rect(a.x - shift, a.y, if focus { all + 4.0 } else { a.w }, a.h);
                let marked = select.map(|(from, to)| {
                    let (x0, x1) = (end(from.min(to)), end(from.max(to)));
                    rect(whole.x + x0, a.cy() - line / 2.0, x1 - x0, line)
                });
                // Under the letters, which are as easy to read on it as beside it.
                if let Some(r) = marked.filter(|_| contrast.is_none()) {
                    p.fill(r, round, mark);
                }
                p.text(&shown, whole, style);
                if let (Some(r), Some(c)) = (marked, contrast) {
                    p.fill(r, round, mark);
                    // The marked letters once more, in the colour that belongs on the mark.
                    p.clip(r);
                    p.text(&shown, whole, TextStyle { color: c.on_highlight, ..style });
                    p.unclip();
                }
                p.unclip();
            });
        }
        if focus {
            let x = (a.x + end(f.caret) - shift).min(a.right());
            self.mover(id.with(0), rect(x, a.cy() - line / 2.0, 1.5, line), self.t.ink(Ink::Accent), Shape::Caret);
        }
        let radius = self.t.corner(Corner::Control);
        let s = self.spot(id, r, Role::Field, if f.label.is_empty() { f.hint } else { f.label });
        (s.action, s.disabled, s.radius) = (Some(action), f.disabled, radius);
        s.secret = f.secret;
        s.value = Some(if f.secret { String::new() } else { f.text.into() });
        s.letters = Some(Letters(ends.iter().map(|e| a.x + e - shift).collect()));
    }

    pub fn row_height(&self, detail: bool) -> f32 {
        self.t.height(if detail { Height::TallRow } else { Height::Row })
    }
    /// Without an action it only holds things, as in settings. `end` draws into the room kept free by [`Row::end`].
    pub fn row(&mut self, id: impl Into<Id>, r: Rect, row: Row, action: Option<A>, end: impl FnOnce(&mut Self, Rect)) {
        let id = id.into();
        let t = self.t;
        let contrast = t.contrast.is_some();
        if row.chosen {
            self.surface(r, Corner::Control, if contrast { Fill::Accent } else { Fill::Track });
        }
        let ink = |i: Ink| match (row.disabled, row.chosen && contrast) {
            (true, _) => t.ink(Ink::Disabled),
            (_, true) => t.ink(Ink::OnAccent),
            _ => t.ink(i),
        };
        let mut a = r.inset(t.space(if row.glyph.is_some() || row.picture.is_some() { Space::Tight } else { Space::Gap }), 0.0);
        if row.glyph.is_some() || row.picture.is_some() {
            let d = (r.h - 10.0).min(34.0 * t.text_scale.min(1.5));
            let tile = rect(a.x, r.cy() - d / 2.0, d, d);
            a.cut_left(d + t.space(Space::Gap));
            match (row.picture, row.glyph) {
                (Some(b), _) => self.paint(|p| p.image(b, tile, t.corner(Corner::Inner), 1.0)),
                (_, Some(g)) => {
                    self.surface_as(tile, Corner::Inner, t.fill(Fill::Track), t.edge(Fill::Track).map(|_| ink(Ink::Text)));
                    self.draw_glyph(g, tile, t.glyph(), if contrast && row.chosen { t.ink(Ink::Text) } else { ink(Ink::Text) });
                }
                _ => {}
            }
        }
        let tail = a.cut_right(row.end);
        if row.end > 0.0 {
            a.cut_right(t.space(Space::Tight));
        }
        if !row.meta.is_empty() {
            let m = a.cut_right(self.width(row.meta, Type::Caption) + 1.0);
            self.draw_text(row.meta, m, TextStyle { color: ink(Ink::Dim), align: Align::Right, ..t.style(Type::Caption, Ink::Dim) });
            a.cut_right(t.space(Space::Tight));
        }
        let style = |ty: Type, i: Ink| TextStyle { color: ink(i), ..t.style(ty, i) };
        if row.detail.is_empty() {
            self.draw_text(row.title, a, style(Type::Body, Ink::Text));
        } else {
            let (one, two) = (t.line(Type::Strong), t.line(Type::Caption));
            let y = a.cy() - (one + two) / 2.0;
            self.draw_text(row.title, rect(a.x, y, a.w, one), style(Type::Strong, Ink::Text));
            self.draw_text(row.detail, rect(a.x, y + one, a.w, two), style(Type::Caption, Ink::Dim));
        }
        let more: Vec<&str> = [row.detail, row.meta].into_iter().filter(|s| !s.is_empty()).collect();
        let does = action.is_some();
        let s = self.spot(id, r, if self_is_row(does, &row) { Role::Row } else { Role::Text }, row.title);
        (s.action, s.disabled, s.radius) = (action, row.disabled, t.corner(Corner::Control));
        s.on = does.then_some(row.chosen);
        s.value = (!more.is_empty()).then(|| more.join(", "));
        if row.end > 0.0 {
            // What stands in a row is reached through the row, and is no row itself.
            let was = self.at;
            self.at.lit = row.chosen && contrast;
            if was.group.is_some() {
                (self.at.group, self.at.within) = (None, Some(id));
            }
            end(self, tail);
            self.at = was;
        }
    }

    /// A list that scrolls. Only rows near its view are asked for. `draw` gets the place of a row, the id for it and its area.
    pub fn list(&mut self, id: impl Into<Id>, view: Rect, name: &str, rows: Rows, mut draw: impl FnMut(&mut Ui<A>, usize, Id, Rect)) {
        let id = id.into();
        let step = rows.height + rows.gap;
        let total = (rows.count as f32 * step - rows.gap).max(0.0);
        let key = |i: usize| id.with((rows.key)(i));
        // The row with the focus may have moved. It is only looked for if it is not where it was.
        let current = self.st.current(id).and_then(|(i, k)| if i < rows.count && key(i) == k { Some(i) } else { (0..rows.count).find(|i| key(*i) == k) }.map(|i| (i, k)));
        self.spot(id, view, Role::List, name);
        self.rec.groups.push(Group { id, kind: GroupKind::List, count: rows.count, step, current, cells: None, eager: false });
        self.strip(id, view, Some(total), |ui, (from, to)| {
            let first = (from / step).floor().max(0.0) as usize;
            for i in (first..rows.count).take_while(|i| (*i as f32) * step < to) {
                ui.member(id, i, |ui| draw(ui, i, key(i), rect(0.0, i as f32 * step, view.w, rows.height)));
            }
            total
        });
    }

    /// Cells that scroll, with headings between them. Only what is near the view is asked for: `head` draws the heading of a part, and
    /// `cell` gets the place of a cell, the id for it and its area. `key` is that of [`Rows`]. Without a value, `action` is a click
    /// beside the cells; [`Value::Span`](crate::Value::Span) comes when the Shift key and an arrow mark them.
    #[allow(clippy::too_many_arguments)]
    pub fn grid(
        &mut self,
        id: impl Into<Id>,
        view: Rect,
        name: &str,
        cells: &Rc<Cells>,
        key: &dyn Fn(usize) -> u64,
        action: A,
        mut head: impl FnMut(&mut Ui<A>, usize, Rect),
        mut cell: impl FnMut(&mut Ui<A>, usize, Id, Rect),
    ) {
        let id = id.into();
        let count = cells.count();
        let of = |i: usize| id.with(key(i));
        let current = self.st.current(id).and_then(|(i, k)| if i < count && of(i) == k { Some(i) } else { (0..count).find(|i| of(*i) == k) }.map(|i| (i, k)));
        self.spot(id, view, Role::List, name).action = Some(action);
        self.rec.groups.push(Group { id, kind: GroupKind::Grid, count, step: 0.0, current, cells: Some(cells.clone()), eager: false });
        self.strip(id, view, Some(cells.total), |ui, (from, to)| {
            for (i, r) in cells.heads(from, to) {
                head(ui, i, r);
            }
            for i in cells.near(from, to) {
                ui.member(id, i, |ui| cell(ui, i, of(i), cells.place(i)));
            }
            // What is being drawn with the mouse lies over the cells.
            if let Some((_, r)) = ui.st.band().filter(|b| b.0 == id) {
                let (t, col, round) = (ui.t, ui.t.fill(Fill::Accent), ui.t.round(3.0));
                ui.paint(|p| match t.contrast {
                    None => {
                        p.fill(r, round, col.alpha(0.16));
                        p.stroke(r, round, 1.0, col.alpha(0.9));
                    }
                    // What is chosen has the other colour already.
                    Some(c) => p.stroke(r, round, 1.0, c.text),
                });
            }
            cells.total
        });
    }
    /// For a grid in which the arrows choose, as with files. Every arrow in it comes as [`Value::Span`](crate::Value::Span), and
    /// [`State::way`](crate::State::way) tells whether the Shift key was down; and a right click beside the cells asks for a menu with the
    /// action of the grid. Call it after the grid.
    pub fn eager(&mut self, id: impl Into<Id>) {
        let id = id.into();
        if let Some(g) = self.rec.groups.iter_mut().rev().find(|g| g.id == id) {
            g.eager = true;
        }
    }
    /// One of the cells of a grid. What is drawn there is up to the program.
    #[allow(clippy::too_many_arguments)]
    pub fn cell(&mut self, id: Id, r: Rect, radius: f32, name: &str, more: &str, chosen: bool, action: A) {
        let s = self.spot(id, r, Role::Row, name);
        (s.action, s.radius, s.on, s.drags) = (Some(action), radius, Some(chosen), true);
        s.value = (!more.is_empty()).then(|| more.into());
    }

    pub fn menu_size(&self, lines: &[MenuLine]) -> (f32, f32) {
        let t = self.t;
        let label = |l: &MenuLine| match l.picture.filter(|p| wide(p)) {
            Some(p) => (t.height(Height::MenuLine) - 8.0) * p.w as f32 / p.h as f32,
            None => self.width(l.label, if l.strong { Type::Strong } else { Type::Body }),
        };
        let text = lines.iter().map(|l| label(l) + if l.opens { t.space(Space::Edge) } else { 0.0 } + if l.keys.is_empty() { 0.0 } else { self.width(l.keys, Type::Caption) + t.space(Space::Wide) });
        let w = text.fold(0.0, f32::max) + t.glyph() + 2.0 * MENU_PAD + 3.0 * t.space(Space::Tight) + 4.0;
        let apart = lines.iter().skip(1).filter(|l| l.apart).count() as f32;
        (w.max(180.0), lines.len() as f32 * t.height(Height::MenuLine) + apart * MENU_APART + 2.0 * MENU_PAD)
    }
    /// The lines of a menu; put it into a [`Ui::popup`] of its [`Ui::menu_size`].
    pub fn menu(&mut self, id: impl Into<Id>, r: Rect, name: &str, lines: &[MenuLine], action: impl Fn(usize) -> A) {
        let id = id.into();
        let t = self.t;
        self.spot(id, r, Role::Menu, name);
        self.rec.groups.push(Group { id, kind: GroupKind::Menu, count: lines.len(), step: 0.0, current: self.st.current(id), cells: None, eager: false });
        let mut a = r.inset(MENU_PAD, MENU_PAD);
        for (i, l) in lines.iter().enumerate() {
            if l.apart && i > 0 {
                let gap = a.cut_top(MENU_APART);
                self.surface_as(rect(gap.x + 8.0, gap.cy() - 0.5, gap.w - 16.0, 1.0), Corner::Full, t.palette.line, None);
            }
            let line = a.cut_top(t.height(Height::MenuLine));
            let ink = |i: Ink| if l.disabled { Ink::Disabled } else { i };
            let main = ink(if l.danger { Ink::Bad } else { Ink::Text });
            let mut b = line.inset(t.space(Space::Tight), 0.0);
            let lead = b.cut_left(t.glyph());
            let wide = l.picture.filter(|p| wide(p));
            if let Some(p) = l.picture.filter(|_| wide.is_none() && !l.checked) {
                self.paint(|to| to.image_fit(p, lead.center(16.0, 16.0), if l.disabled { 0.4 } else { 1.0 }));
            } else if let Some(g) = l.checked.then(|| "check".into()).or(l.glyph) {
                self.draw_glyph(g, self.beside(lead), t.glyph(), t.ink(main));
            }
            b.cut_left(t.space(Space::Tight) + 2.0);
            if l.opens {
                let end = b.cut_right(t.space(Space::Edge));
                self.draw_glyph("chevron-right".into(), rect(end.right() - 10.0, end.y, 10.0, end.h), 9.0 * t.text_scale.min(1.75), t.ink(ink(Ink::Dim)));
            }
            self.draw_text(l.keys, b, TextStyle { align: Align::Right, ..t.style(Type::Caption, ink(Ink::Dim)) });
            match wide {
                Some(p) => {
                    let r = rect(b.x, b.y + 4.0, b.w.min((b.h - 8.0) * p.w as f32 / p.h as f32), b.h - 8.0);
                    if t.palette.dark {
                        self.surface_as(r.inset(-4.0, -2.0), Corner::Inner, rgb(0xf0f0f0), None);
                    }
                    self.paint(|to| to.image_fit(p, r, if l.disabled { 0.4 } else { 1.0 }))
                }
                None => self.draw_text(l.label, b, t.style(if l.strong { Type::Strong } else { Type::Body }, main)),
            }
            self.member(id, i, |ui| {
                let s = ui.spot(id.with(i as u64), line, Role::MenuLine, l.label);
                (s.action, s.disabled, s.radius) = (Some(action(i)), l.disabled, t.corner(Corner::Inner));
                s.on = l.checked.then_some(true);
                s.opens = l.opens.then_some(false);
                s.value = (!l.keys.is_empty()).then(|| l.keys.into());
            });
        }
    }

    /// Something to know, with a glyph for its tone. Cut off the top of `area`.
    pub fn note(&mut self, area: &mut Rect, tone: Tone, s: &str) {
        let id = self.unnamed(s);
        self.note_with(id, area, tone, s, 0.0);
    }
    /// How high a note in this width is. `end` as in [`Ui::note_with`].
    pub fn note_height(&self, s: &str, w: f32, end: f32) -> f32 {
        let (t, pad) = (self.t, self.t.space(Space::Gap));
        let aside = if end > 0.0 { end + pad } else { 0.0 };
        self.lines(s, Type::Body, w - 3.0 * pad - t.glyph() - aside).max(t.line(Type::Body)) + 2.0 * pad - 4.0
    }
    /// The same with room for buttons at its end, which it gives back.
    pub fn note_with(&mut self, id: impl Into<Id>, area: &mut Rect, tone: Tone, s: &str, end: f32) -> Rect {
        let t = self.t;
        let (glyph, ink) = tone.look();
        let (pad, size) = (t.space(Space::Gap), t.glyph());
        let lead = size + pad;
        let aside = if end > 0.0 { end + pad } else { 0.0 };
        let r = area.cut_top(self.note_height(s, area.w, end));
        let tint = if t.contrast.is_some() || tone == Tone::Neutral { t.fill(Fill::Card) } else { t.ink(ink).alpha(0.14) };
        self.surface_as(r, Corner::Control, tint, t.edge(Fill::Card));
        let a = r.inset(pad, pad - 2.0);
        self.draw_glyph(glyph, self.beside(rect(a.x, a.y, size, t.line(Type::Body))), size, t.ink(ink));
        self.draw_text(s, rect(a.x + lead, a.y, a.w - lead - aside, a.h + 1.0), TextStyle { wrap: true, ..t.style(Type::Body, Ink::Text) });
        self.spot(id.into(), r, Role::Note, s);
        rect(r.right() - pad + 4.0 - end, r.y, end, r.h)
    }

    /// `id` lets the bar glide on when its level changes.
    pub fn progress(&mut self, id: impl Into<Id>, r: Rect, name: &str, level: Level) {
        let id = id.into();
        let r = rect(r.x, r.cy() - 3.0, r.w, 6.0);
        self.surface(r, Corner::Full, Fill::Track);
        let (v, wake) = level.at(self.now, r.w);
        let col = self.t.fill(Fill::Accent);
        match v {
            Some(v) if v > 0.0 => self.mover(id, rect(r.x, r.y, r.h + (r.w - r.h) * v, r.h), col, Shape::Slab { radius: r.h / 2.0, under: false }),
            Some(_) => {}
            // Whoever wants no movement sees a part of it filled instead.
            None if self.t.motion.reduced => self.mover(id, rect(r.x + r.w * 0.3, r.y, r.w * 0.3, r.h), col, Shape::Slab { radius: r.h / 2.0, under: false }),
            None => self.mover(id, r, col, Shape::Busy),
        }
        self.level(id, r, name, v, wake);
    }
    /// `middle` is a short text, such as a number.
    pub fn ring(&mut self, id: impl Into<Id>, r: Rect, name: &str, level: Level, middle: &str) {
        let id = id.into();
        let d = r.w.min(r.h);
        let r = r.center(d, d);
        let width = (d * 0.1).clamp(2.5, 6.0);
        let (v, wake) = level.at(self.now, d * 3.0);
        let (col, track, contrast) = (self.t.fill(Fill::Accent), self.t.fill(Fill::Track), self.t.contrast);
        self.paint(|p| match contrast {
            Some(c) => {
                p.arc(r.cx(), r.cy(), (d - width) / 2.0, 1.0, 0.0, 1.0, c.text);
                p.arc(r.cx(), r.cy(), (d - width) / 2.0, width, 0.0, v.unwrap_or(0.0), col);
            }
            None => p.ring(r.cx(), r.cy(), (d - width) / 2.0, width, v.unwrap_or(0.0), col, track),
        });
        if v.is_none() {
            self.mover(id, r, col, Shape::BusyRing(width));
        }
        self.draw_text(middle, r.inset(width, 0.0), TextStyle { align: Align::Center, ..self.t.style(Type::Strong, Ink::Text) });
        self.level(id, r, name, v, wake);
    }
    fn level(&mut self, id: Id, r: Rect, name: &str, v: Option<f32>, wake: Option<u64>) {
        if let Some(w) = wake {
            self.wake(w);
        }
        let s = self.spot(id, r, Role::Progress, name);
        s.range = v.map(|value| Range { value, min: 0.0, max: 1.0, step: 0.0 });
        s.value = v.map(|v| format!("{:.0}%", v * 100.0));
    }
}

fn self_is_row(does: bool, row: &Row) -> bool {
    does || row.chosen
}
pub(crate) fn share(r: &Range) -> f32 {
    let v = (r.value - r.min) / (r.max - r.min);
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_level_that_fills_by_itself_wakes_up_as_often_as_it_shows() {
        let hour = 3_600_000;
        let l = Level::Span { from: 1000, until: 1000 + hour };
        assert_eq!(l.at(1000 + hour / 2, 100.0), (Some(0.5), Some(1000 + hour / 2 + hour / 100)));
        assert_eq!(l.at(1000 + hour, 100.0), (Some(1.0), None), "full: nothing to wake up for");
        assert_eq!(Level::Share(f32::NAN).at(0, 10.0), (Some(0.0), None));
        assert_eq!(Level::Share(7.0).at(0, 10.0).0, Some(1.0));
        assert_eq!(Level::Busy.at(5, 10.0), (None, None));
    }
}
