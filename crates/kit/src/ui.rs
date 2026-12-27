//! The pass: draws and records at the same time. The first pass over a view paints what lies still and fills the record; each strip
//! of scrolled content and an open popup get a pass of their own, because each has its own surface.
use crate::glyph::Glyph;
use crate::record::*;
use crate::state::State;
use crate::tokens::*;
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pass {
    Main,
    Strip(Strip),
    Popup,
}

/// Where in the view the pass is right now.
#[derive(Clone, Copy, Default)]
pub(crate) struct At {
    pub strip: Option<Id>,
    pub group: Option<(Id, usize)>,
    pub within: Option<Id>,
    pub popup: bool,
    /// Lies on the highlight of a contrast theme, where only one colour can be read.
    pub lit: bool,
}

pub struct Ui<'u, 'd, A> {
    p: &'u mut Painter<'d>,
    pub t: &'u Tokens,
    pub(crate) st: &'u State,
    pub(crate) rec: &'u mut Record<A>,
    /// Milliseconds since 1970.
    pub now: u64,
    pass: Pass,
    pub(crate) at: At,
    /// This part is painted by another pass, so now it is only recorded.
    quiet: bool,
}

/// Paint one part of a view into `p`. The record of any but the main part is a copy nobody needs.
pub(crate) fn run<A>(p: &mut Painter, t: &Tokens, st: &State, now: u64, pass: Pass, view: &mut dyn FnMut(&mut Ui<A>)) -> Record<A> {
    let mut rec = Record::default();
    let quiet = pass != Pass::Main;
    view(&mut Ui { p, t, st, rec: &mut rec, now, pass, at: At::default(), quiet });
    rec
}

impl<A> Ui<'_, '_, A> {
    /// Paint something of your own. Skipped in a pass that has no use for it, so nothing may be decided in there.
    pub fn paint(&mut self, draw: impl FnOnce(&mut Painter)) {
        if !self.quiet {
            draw(self.p)
        }
    }
    /// The picture changes by itself at this time. The earliest one counts.
    pub fn wake(&mut self, at: u64) {
        self.rec.wake = Some(self.rec.wake.map_or(at, |w| w.min(at)));
    }
    /// Pixels to one unit, for pictures that are made to fit.
    pub fn scale(&self) -> f32 {
        self.p.scale
    }
    pub fn has_focus(&self, id: impl Into<Id>) -> bool {
        !self.st.away && self.st.focus() == Some(id.into())
    }
    /// This slider or grip is being pulled right now. Whoever wants to know when it is let go has to [`Ui::wake`].
    pub fn holds(&self, id: impl Into<Id>) -> bool {
        self.st.holds(id)
    }
    /// What a screen reader says about something that is on the view already, when a number alone says too little.
    pub fn say(&mut self, id: impl Into<Id>, words: &str) {
        let id = id.into();
        if let Some(s) = self.rec.spots.iter_mut().rev().find(|s| s.id == id) {
            s.value = Some(words.into());
        }
    }
    /// This cell is pulled out by this part of it only. Pulling at the rest of it draws a frame, as beside the cells.
    pub fn taken_by(&mut self, id: Id, part: Rect) {
        if let Some(s) = self.rec.spots.iter_mut().rev().find(|s| s.id == id) {
            s.grip = Some(part);
        }
    }
    /// What `draw` puts on the record belongs to this cell, such as a field in it. Call it after the cell.
    pub fn inside(&mut self, cell: Id, draw: impl FnOnce(&mut Self)) {
        let was = self.at;
        (self.at.group, self.at.within) = (None, Some(cell));
        draw(self);
        self.at = was;
    }
    /// A line that is read out when it appears.
    pub fn news(&mut self, id: impl Into<Id>, r: Rect, s: &str, t: Type, i: Ink) {
        self.draw_text(s, r, TextStyle { color: self.ink(i), ..self.t.style(t, i) });
        self.spot(id.into(), r, Role::Note, s);
    }
    pub fn width(&self, s: &str, t: Type) -> f32 {
        let (size, weight) = self.t.font(t);
        self.p.measure(s, size, weight).ceil()
    }
    pub(crate) fn char_at(&self, s: &str, t: Type) -> Letters {
        // One measurement per letter; fields are short, and lines are remembered.
        let mut ends = vec![0.0];
        ends.extend(s.char_indices().map(|(i, c)| {
            let (size, weight) = self.t.font(t);
            self.p.measure(&s[..i + c.len_utf8()], size, weight)
        }));
        Letters(ends)
    }
    /// How high a text gets in lines of this width.
    pub fn lines(&self, s: &str, t: Type, w: f32) -> f32 {
        let (size, weight) = self.t.font(t);
        self.p.height(s, size, weight, w).ceil()
    }

    /// The colour of a text or glyph at this place.
    pub fn ink(&self, i: Ink) -> Color {
        self.t.ink(if self.at.lit { Ink::OnAccent } else { i })
    }
    /// The letters of a line lie a little below its middle, and a glyph beside them follows.
    pub(crate) fn beside(&self, r: Rect) -> Rect {
        r.offset(0.0, (self.t.glyph() * 0.05 * self.p.scale).round() / self.p.scale)
    }

    /// Edges on whole pixels, or they look soft at 150 percent.
    fn snap(&self, r: Rect) -> Rect {
        let k = self.p.scale;
        let f = |v: f32| (v * k).round() / k;
        rect(f(r.x), f(r.y), f(r.right()) - f(r.x), f(r.bottom()) - f(r.y))
    }
    pub(crate) fn draw_text(&mut self, s: &str, r: Rect, style: TextStyle) {
        if !self.quiet {
            self.p.text(s, r, style)
        }
    }
    pub(crate) fn draw_glyph(&mut self, g: Glyph, r: Rect, size: f32, col: Color) {
        if self.quiet {
            return;
        }
        match g.0 {
            Some(c) => self.p.icon(c, r, size, col),
            None => self.p.circle(r.cx(), r.cy(), size * 0.2, col),
        }
    }
    /// A surface, with the line around it that a contrast theme needs.
    pub fn surface(&mut self, r: Rect, c: Corner, f: Fill) {
        self.surface_as(r, c, self.t.fill(f), self.t.edge(f))
    }
    pub(crate) fn surface_as(&mut self, r: Rect, c: Corner, fill: Color, edge: Option<Color>) {
        if self.quiet {
            return;
        }
        let (r, radius) = (self.snap(r), self.t.corner(c));
        self.p.fill(r, radius, fill);
        if let Some(e) = edge.filter(|_| self.p.sees(r)) {
            self.p.stroke(r, radius, 1.0, e);
        }
    }
    /// Something that glides when it changes place. Scrolled content cannot hold any, so there it is painted.
    pub(crate) fn mover(&mut self, id: Id, area: Rect, color: Color, shape: Shape) {
        let area = self.snap(area);
        if self.at.strip.is_none() {
            return self.rec.movers.push(Mover { id, area, color, shape, popup: self.at.popup });
        }
        if !self.quiet && self.p.sees(area) {
            draw_mover(self.p, &Mover { id, area, color, shape, popup: false });
        }
    }
    /// Puts something on the record, with the place in the view added.
    pub(crate) fn spot(&mut self, id: Id, area: Rect, role: Role, name: &str) -> &mut Spot<A> {
        let mut at = self.at;
        // Words and pictures drawn into a row are not another row.
        if matches!(role, Role::Heading | Role::Picture | Role::Note | Role::Progress) || (role == Role::Text && at.within.is_some()) {
            at.group = None;
        }
        self.rec.spots.push(Spot {
            id,
            area,
            reach: area,
            radius: 0.0,
            action: None,
            frame: None,
            name: name.into(),
            role,
            value: None,
            range: None,
            on: None,
            opens: None,
            disabled: false,
            secret: false,
            drags: false,
            grip: None,
            group: at.group.map(|g| g.0),
            index: at.group.map_or(0, |g| g.1),
            within: at.within,
            strip: at.strip,
            popup: at.popup,
            letters: None,
        });
        self.rec.spots.last_mut().unwrap()
    }
    pub(crate) fn unnamed(&self, s: &str) -> Id {
        // Texts do nothing, so two with the same words may only differ by their order.
        Id::from(s).with(self.rec.spots.len() as u64)
    }

    /// A single line of text, centred from top to bottom.
    pub fn text(&mut self, r: Rect, s: &str, t: Type, i: Ink) {
        self.text_as(r, s, t, i, Align::Left)
    }
    pub fn text_as(&mut self, r: Rect, s: &str, t: Type, i: Ink, align: Align) {
        self.draw_text(s, r, TextStyle { align, color: self.ink(i), ..self.t.style(t, i) });
        let role = if matches!(t, Type::Title | Type::Heading | Type::Label) { Role::Heading } else { Role::Text };
        self.spot(self.unnamed(s), r, role, s);
    }
    /// Text in as many lines as it takes, cut off the top of `area`.
    pub fn paragraph(&mut self, area: &mut Rect, s: &str, t: Type, i: Ink) {
        let r = area.cut_top(self.lines(s, t, area.w));
        self.draw_text(s, r, TextStyle { wrap: true, color: self.ink(i), ..self.t.style(t, i) });
        self.spot(self.unnamed(s), r, Role::Text, s);
    }
    /// A glyph with a meaning of its own; `name` says it.
    pub fn glyph(&mut self, r: Rect, g: impl Into<Glyph>, i: Ink, name: &str) {
        self.draw_glyph(g.into(), r, self.t.glyph(), self.ink(i));
        if !name.is_empty() {
            self.spot(self.unnamed(name), r, Role::Picture, name);
        }
    }
    /// Something the program has painted itself; `name` says what.
    pub fn picture(&mut self, id: impl Into<Id>, r: Rect, name: &str) {
        self.spot(id.into(), r, Role::Picture, name);
    }
    /// The name of a group of things, cut off the top of `area` with the room around it.
    pub fn heading(&mut self, area: &mut Rect, s: &str) {
        let r = area.cut_top(self.t.line(Type::Label) + 8.0);
        self.text(rect(r.x + 6.0, r.y, r.w - 6.0, r.h - 4.0), s, Type::Label, Ink::Dim);
    }
    /// A card of a given inner height under its name. Returns the inside, and cuts it all off `area`.
    pub fn section(&mut self, area: &mut Rect, name: &str, height: f32) -> Rect {
        if !name.is_empty() {
            self.heading(area, name);
        }
        let pad = self.t.space(Space::Hair);
        let r = area.cut_top(height + 2.0 * pad);
        self.surface(r, Corner::Card, Fill::Card);
        area.cut_top(self.t.space(Space::Edge));
        r.inset(pad, pad)
    }

    /// Content that may be higher than its `view`. `draw` lays it out from (0, 0), as wide as the view, and returns its height.
    /// The scroll bar needs some 8 units free on the right of the view.
    pub fn scroll(&mut self, id: impl Into<Id>, view: Rect, draw: impl FnOnce(&mut Ui<A>) -> f32) {
        self.strip(id.into(), view, None, |ui, _| draw(ui))
    }
    /// `total` if it is known before drawing. `draw` is told which part is wanted.
    pub(crate) fn strip(&mut self, id: Id, view: Rect, total: Option<f32>, draw: impl FnOnce(&mut Ui<A>, (f32, f32)) -> f32) {
        debug_assert!(self.at.strip.is_none(), "scrolled content cannot scroll inside");
        match self.pass {
            Pass::Main => {
                let (at, quiet) = (self.at, self.quiet);
                (self.at.strip, self.quiet) = (Some(id), true);
                let range = |total: f32| Strip::range(self.st.scroll(id).min((total - view.h).max(0.0)), view.h, total, self.st.range(id));
                let near = total.map_or((0.0, f32::INFINITY), range);
                let found = draw(self, near);
                (self.at, self.quiet) = (at, quiet);
                let total = total.unwrap_or(found);
                let (from, to) = Strip::range(self.st.scroll(id).min((total - view.h).max(0.0)), view.h, total, self.st.range(id));
                self.rec.strips.push(Strip { id, view, from, to, total, popup: at.popup });
            }
            Pass::Strip(s) if s.id == id => {
                let Ui { p, t, st, rec, now, pass, at, .. } = self;
                let at = At { strip: Some(id), ..*at };
                p.inner(rect(0.0, -s.from, view.w, s.total), |p| {
                    draw(&mut Ui { p, t, st, rec, now: *now, pass: *pass, at, quiet: false }, (s.from, s.to));
                });
            }
            _ => {}
        }
    }
    /// Something that lies over the rest until it is dismissed. Call it last. `area` counts from the window, not from a strip.
    pub fn popup(&mut self, id: impl Into<Id>, area: Rect, dismiss: A, draw: impl FnOnce(&mut Ui<A>)) {
        debug_assert!(self.at.strip.is_none() && !self.at.popup, "a popup belongs to the window");
        let id = id.into();
        let at = At { popup: true, ..At::default() };
        match self.pass {
            Pass::Popup => {
                let Ui { p, t, st, rec, now, pass, .. } = self;
                p.inner(rect(-area.x, -area.y, area.w, area.h), |p| draw(&mut Ui { p, t, st, rec, now: *now, pass: *pass, at, quiet: false }));
            }
            _ => {
                let was = (self.at, self.quiet);
                (self.at, self.quiet) = (at, true);
                draw(self);
                (self.at, self.quiet) = was;
            }
        }
        self.rec.popup = Some(Popup { id, area, dismiss });
    }
    /// Everything `draw` puts on the record is a part of `group`.
    pub(crate) fn member(&mut self, group: Id, index: usize, draw: impl FnOnce(&mut Self)) {
        let was = self.at.group.replace((group, index));
        draw(self);
        self.at.group = was;
    }
}

/// Movers as they are at rest, for scrolled content and for pictures.
pub(crate) fn draw_mover(p: &Painter, m: &Mover) {
    let r = m.area;
    match m.shape {
        Shape::Slab { radius, .. } => p.fill(r, radius, m.color),
        Shape::Caret => p.fill(r, 0.0, m.color),
        Shape::Busy => p.fill(rect(r.x + r.w * 0.3, r.y, r.w * 0.3, r.h), r.h / 2.0, m.color),
        Shape::BusyRing(width) => p.arc(r.cx(), r.cy(), (r.w.min(r.h) - width) / 2.0, width, 0.1, 0.4, m.color),
    }
}
