//! What can be drawn on a picture. A mark is kept as what it is, not as pixels, so it can be moved, coloured and taken back. All
//! places are pixels of the desktop, so a mark stays on what it marks when the area changes.
use crate::geom::{area, Area};
use crate::hide::{self, Style};
use crate::shots::Shots;
use mantel_kit::compose::{Align, Bitmap, Painter, TextStyle};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::{rect, Rect};
use std::rc::Rc;

pub type Point = (f32, f32);

pub const COLORS: [Color; 6] = [rgb(0xff3b30), rgb(0xffb020), rgb(0x30c060), rgb(0x2f8dff), rgb(0xffffff), rgb(0x16161a)];
pub const COLOR_NAMES: [&str; 6] = ["Red", "Yellow", "Green", "Blue", "White", "Black"];
/// Thin, middle and thick, at 100 percent.
const WIDTHS: [f32; 3] = [2.5, 4.5, 8.0];
const TEXTS: [f32; 3] = [16.0, 24.0, 38.0];
const STEPS: [f32; 3] = [11.0, 15.0, 21.0];
/// Light enough for the text below, whether that is dark or light. No line covers itself twice.
const MARKER: f32 = 0.42;
pub const TEXT_WEIGHT: u16 = 600;

#[derive(Clone)]
pub enum Kind {
    Pen(Vec<Point>),
    Marker(Vec<Point>),
    Line(Point, Point),
    Arrow(Point, Point),
    Box(Point, Point),
    Ellipse(Point, Point),
    /// `size` is what the text was measured to be.
    Text {
        at: Point,
        text: String,
        size: (f32, f32),
    },
    /// Its number is its place among the steps.
    Step(Point),
    /// Holds what is shown instead, never what was there.
    Hide {
        area: Area,
        style: Style,
        shown: Rc<Bitmap>,
    },
}

#[derive(Clone)]
pub struct Mark {
    pub kind: Kind,
    pub color: Color,
    /// 0 to 2: thin, middle, thick.
    pub level: usize,
    /// Of the screen it was drawn on, so that a line is as thick there as on any other.
    pub scale: f32,
}

fn between(a: Point, b: Point) -> Rect {
    rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}
fn apart(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

impl Mark {
    pub fn width(&self) -> f32 {
        let w = WIDTHS[self.level] * self.scale;
        if matches!(self.kind, Kind::Marker(_)) {
            w * 4.5
        } else {
            w
        }
    }
    pub fn text_size(&self) -> f32 {
        TEXTS[self.level] * self.scale
    }
    pub fn line_height(size: f32) -> f32 {
        (size * 1.3).round()
    }
    fn radius(&self) -> f32 {
        STEPS[self.level] * self.scale
    }
    fn head(&self) -> f32 {
        self.width() * 2.6 + 7.0 * self.scale
    }

    /// Without the thickness of its lines.
    fn frame(&self) -> Rect {
        match &self.kind {
            Kind::Pen(p) | Kind::Marker(p) => {
                let first = p.first().copied().unwrap_or_default();
                let (mut lo, mut hi) = (first, first);
                for q in p {
                    lo = (lo.0.min(q.0), lo.1.min(q.1));
                    hi = (hi.0.max(q.0), hi.1.max(q.1));
                }
                between(lo, hi)
            }
            Kind::Line(a, b) | Kind::Arrow(a, b) | Kind::Box(a, b) | Kind::Ellipse(a, b) => between(*a, *b),
            Kind::Text { at, size, .. } => rect(at.0, at.1, size.0, size.1),
            Kind::Step(c) => rect(c.0, c.1, 0.0, 0.0).inset(-self.radius(), -self.radius()),
            Kind::Hide { area, .. } => area.rect(),
        }
    }
    /// Every pixel it may touch.
    pub fn bounds(&self) -> Area {
        let by = match self.kind {
            Kind::Hide { .. } => 0.0,
            Kind::Text { .. } | Kind::Step(_) => 2.0 * self.scale,
            Kind::Arrow(..) => self.head(),
            _ => self.width() / 2.0 + 1.0,
        };
        Area::touched(self.frame().inset(-by, -by))
    }
    /// Whether a click means this mark. What is hollow is taken by its line.
    pub fn hit(&self, x: i32, y: i32, reach: f32) -> bool {
        let p = (x as f32 + 0.5, y as f32 + 0.5);
        let by = self.width() / 2.0 + reach;
        match &self.kind {
            Kind::Pen(v) | Kind::Marker(v) if v.len() == 1 => apart(p, v[0], v[0]) <= by,
            Kind::Pen(v) | Kind::Marker(v) => v.windows(2).any(|w| apart(p, w[0], w[1]) <= by),
            Kind::Line(a, b) | Kind::Arrow(a, b) => apart(p, *a, *b) <= by,
            Kind::Box(..) => {
                let r = self.frame();
                r.inset(-by, -by).contains(p.0, p.1) && !r.inset(by, by).contains(p.0, p.1)
            }
            Kind::Ellipse(..) => {
                let r = self.frame();
                let (a, b) = ((r.w / 2.0).max(0.5), (r.h / 2.0).max(0.5));
                let (dx, dy) = (p.0 - r.cx(), p.1 - r.cy());
                let k = (dx / a).hypot(dy / b);
                // How far it is to the line, measured from the middle.
                k > 0.0 && (dx.hypot(dy) * (1.0 - 1.0 / k)).abs() <= by
            }
            Kind::Step(c) => apart(p, *c, *c) <= self.radius() + reach,
            Kind::Text { .. } | Kind::Hide { .. } => self.frame().inset(-reach, -reach).contains(p.0, p.1),
        }
    }
    /// Moved. What hides something looks anew at what is there now.
    pub fn moved(&self, dx: i32, dy: i32, shots: &Shots) -> Mark {
        let (fx, fy) = (dx as f32, dy as f32);
        let go = |p: &Point| (p.0 + fx, p.1 + fy);
        let kind = match &self.kind {
            Kind::Pen(p) => Kind::Pen(p.iter().map(go).collect()),
            Kind::Marker(p) => Kind::Marker(p.iter().map(go).collect()),
            Kind::Line(a, b) => Kind::Line(go(a), go(b)),
            Kind::Arrow(a, b) => Kind::Arrow(go(a), go(b)),
            Kind::Box(a, b) => Kind::Box(go(a), go(b)),
            Kind::Ellipse(a, b) => Kind::Ellipse(go(a), go(b)),
            Kind::Text { at, text, size } => Kind::Text { at: go(at), text: text.clone(), size: *size },
            Kind::Step(c) => Kind::Step(go(c)),
            Kind::Hide { area, style, .. } => hide::kind(shots, area.offset(dx, dy), *style, self.scale),
        };
        Mark { kind, ..*self }
    }

    /// `from` is the pixel of the desktop at the top left of the painter, which must have a scale of 1.
    pub fn draw(&self, p: &Painter, from: (i32, i32), number: usize) {
        let (ox, oy) = (from.0 as f32, from.1 as f32);
        let at = |q: Point| (q.0 - ox, q.1 - oy);
        let (w, col) = (self.width(), self.color);
        let own = || self.frame().offset(-ox, -oy);
        match &self.kind {
            Kind::Pen(v) => p.line(&v.iter().map(|q| at(*q)).collect::<Vec<_>>(), true, w, col),
            Kind::Marker(v) => p.line(&v.iter().map(|q| at(*q)).collect::<Vec<_>>(), true, w, col.alpha(MARKER)),
            Kind::Line(a, b) => p.line(&[at(*a), at(*b)], false, w, col),
            Kind::Arrow(a, b) => {
                let (a, b) = (at(*a), at(*b));
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                if len < 1.0 {
                    return;
                }
                let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                // A short arrow has a smaller head, not one that is longer than itself.
                let h = self.head().min(len);
                let (back, half) = ((b.0 - dx * h, b.1 - dy * h), h * 0.46);
                p.line(&[a, (b.0 - dx * h * 0.8, b.1 - dy * h * 0.8)], false, w.min(h * 0.4), col);
                let round = w * 0.4;
                p.polygon(
                    &[(b.0 - dx * round, b.1 - dy * round), (back.0 - dy * half, back.1 + dx * half), (back.0 + dx * h * 0.14, back.1 + dy * h * 0.14), (back.0 + dy * half, back.1 - dx * half)],
                    round,
                    col,
                );
            }
            Kind::Box(..) => p.stroke(own().inset(-w / 2.0, -w / 2.0), w * 0.9, w, col),
            Kind::Ellipse(..) => p.ellipse(own().inset(-w / 2.0, -w / 2.0), w, col),
            Kind::Text { text, .. } => {
                let (r, size) = (own(), self.text_size());
                let line = Mark::line_height(size);
                for (i, s) in text.split('\n').enumerate() {
                    let style = TextStyle { size, weight: TEXT_WEIGHT, align: Align::Left, color: col, wrap: false };
                    p.text(s, rect(r.x, r.y + i as f32 * line, r.w + size, line), style);
                }
            }
            Kind::Step(_) => {
                let r = own();
                let ink = if col.luminance() > 0.45 { rgb(0x16161a) } else { Color::WHITE };
                p.circle(r.cx(), r.cy(), r.w / 2.0 + self.scale * 1.5, ink.alpha(0.9));
                p.circle(r.cx(), r.cy(), r.w / 2.0, col);
                let size = r.w * if number > 9 { 0.48 } else { 0.56 };
                p.text(&number.to_string(), r, TextStyle { size, weight: 700, align: Align::Center, color: ink, wrap: false });
            }
            Kind::Hide { area, shown, .. } => p.pixels(shown.w, shown.h, &shown.bgra, (area.x - from.0, area.y - from.1)),
        }
    }
}

/// Every mark with its number, in the order they are painted: what hides lies under all that was drawn.
pub fn in_order(marks: &[Rc<Mark>]) -> Vec<(usize, &Rc<Mark>, usize)> {
    let mut steps = 0;
    let mut all: Vec<_> = marks
        .iter()
        .enumerate()
        .map(|(i, m)| {
            steps += matches!(m.kind, Kind::Step(_)) as usize;
            (i, m, steps)
        })
        .collect();
    all.sort_by_key(|(_, m, _)| !matches!(m.kind, Kind::Hide { .. }));
    all
}

/// The end of a line that keeps to steps of 45 degrees, or the corner of a square.
pub fn even(from: Point, to: Point, square: bool) -> Point {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if square {
        let d = dx.abs().max(dy.abs());
        return (from.0 + d.copysign(dx), from.1 + d.copysign(dy));
    }
    let step = std::f32::consts::FRAC_PI_4;
    let turn = (dy.atan2(dx) / step).round() * step;
    let len = dx.hypot(dy);
    (from.0 + turn.cos() * len, from.1 + turn.sin() * len)
}
pub fn pixels_between(a: Point, b: Point) -> Area {
    let r = between(a, b);
    let t = Area::touched(r);
    area(t.x, t.y, t.w.max(1), t.h.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(kind: Kind) -> Mark {
        Mark { kind, color: COLORS[0], level: 1, scale: 1.0 }
    }

    #[test]
    fn marks_are_hit_where_they_can_be_seen() {
        let b = mark(Kind::Box((100.0, 100.0), (300.0, 200.0)));
        assert!(b.hit(100, 150, 4.0) && b.hit(200, 203, 4.0));
        assert!(!b.hit(200, 150, 4.0), "a box is hollow");
        let e = mark(Kind::Ellipse((100.0, 100.0), (300.0, 200.0)));
        assert!(e.hit(200, 100, 4.0) && e.hit(299, 150, 4.0));
        assert!(!e.hit(200, 150, 4.0) && !e.hit(105, 105, 4.0));
        let l = mark(Kind::Arrow((0.0, 0.0), (100.0, 100.0)));
        assert!(l.hit(50, 53, 4.0) && !l.hit(50, 70, 4.0) && !l.hit(120, 120, 4.0));
        let p = mark(Kind::Pen(vec![(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]));
        assert!(p.hit(50, 25, 4.0) && !p.hit(25, 25, 4.0));
        assert!(mark(Kind::Pen(vec![(9.0, 9.0)])).hit(10, 10, 4.0), "a dot");
        let s = mark(Kind::Step((50.0, 50.0)));
        assert!(s.hit(60, 50, 0.0) && !s.hit(70, 50, 0.0));
    }
    #[test]
    fn marks_know_how_far_they_reach() {
        let l = Mark { level: 2, scale: 2.0, ..mark(Kind::Line((100.0, 100.0), (200.0, 100.0))) };
        assert_eq!(l.bounds(), area(91, 91, 118, 18));
        let far = mark(Kind::Line((0.0, 0.0), (10.0, 0.0))).moved(-40, 5, &Shots::default());
        assert!(matches!(far.kind, Kind::Line((x, y), _) if (x, y) == (-40.0, 5.0)));
    }
    #[test]
    fn shift_makes_squares_and_even_angles() {
        assert_eq!(even((0.0, 0.0), (30.0, -50.0), true), (50.0, -50.0));
        let (x, y) = even((0.0, 0.0), (100.0, 8.0), false);
        assert!((x - 100.3).abs() < 0.1 && y.abs() < 0.01);
    }
    #[test]
    fn what_hides_lies_under_all_and_steps_count_among_themselves() {
        let hide = Kind::Hide { area: area(0, 0, 1, 1), style: Style::Blur, shown: Bitmap::new(1, 1, vec![0; 4]) };
        let all: Vec<Rc<Mark>> = [Kind::Step((0.0, 0.0)), hide, Kind::Pen(vec![]), Kind::Step((1.0, 1.0))].into_iter().map(|k| Rc::new(mark(k))).collect();
        let order: Vec<_> = in_order(&all).iter().map(|(i, _, n)| (*i, *n)).collect();
        assert_eq!(order, [(1, 1), (0, 1), (2, 1), (3, 2)]);
    }
}
