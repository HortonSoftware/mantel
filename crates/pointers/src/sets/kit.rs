//! What several sets draw the same way, each with measures of its own. All in units.
use crate::draw::{Ink, Part};
use crate::form::{rounded, Form};
use crate::shapes::{line, Shape, Sketch, Stand};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

pub type Lit = Box<dyn Fn(f32) -> Form>;

pub struct Kit {
    pub stand: Stand,
    /// How thick lines are.
    pub wide: f32,
    /// How round corners are: 1 is a unit or so.
    pub soft: f32,
    /// How long a head is, and half of how wide. An open one is only two lines.
    pub head: (f32, f32),
    pub open: bool,
    /// How far things that point both ways go.
    pub reach: f32,
}
impl Kit {
    /// Heads on both ends of a stem that is `w` thick, lying flat.
    fn heads(&self, w: f32, reach: f32, head: (f32, f32)) -> Form {
        if self.open {
            let side = |k: f32, s: f32| line([k * reach, 0.0], [k * (reach - head.0), s * head.1], w);
            return Form::Join(0.0, vec![line([-reach, 0.0], [reach, 0.0], w), side(1.0, 1.0), side(1.0, -1.0), side(-1.0, 1.0), side(-1.0, -1.0)]);
        }
        let (s, d, r) = (w / 2.0, reach - head.0, self.soft);
        let one = |k: f32| [(k * reach, 0.0, 0.8 * r), (k * d, k * head.1, r), (k * d, k * s, 0.2 * r), (-k * d, k * s, 0.2 * r), (-k * d, k * head.1, r)];
        rounded(&[one(1.0), one(-1.0)].concat())
    }
    pub fn double(&self, turns: f32) -> Sketch {
        // What is slanted never fills its pixels, so a thin line has to be a little thicker to be seen as well.
        let flat = turns.rem_euclid(0.25) == 0.0;
        let w = if flat { self.stand.g.odd(self.wide) } else { self.wide.max(1.9) };
        self.stand.centred(vec![Part::new(self.heads(w, self.reach, self.head).turned(turns))])
    }
    pub fn all_ways(&self) -> Sketch {
        let one = self.heads(self.stand.g.odd(self.wide), self.reach + 1.0, (self.head.0 * 0.78, self.head.1 * 0.72));
        self.stand.centred(vec![Part::new(Form::Join(0.0, vec![one.clone(), one.turned(0.25)]))])
    }
    pub fn up(&self) -> Sketch {
        let w = self.stand.g.odd(self.wide);
        let (s, (l, h), end) = (w / 2.0, self.head, 18.5);
        let form = if self.open {
            // Its lines are round, so they begin half their width further down.
            Form::Join(0.0, vec![line([0.0, s], [0.0, end], w), line([0.0, s], [h, l + s], w), line([0.0, s], [-h, l + s], w)])
        } else {
            let r = self.soft;
            rounded(&[(0.0, 0.0, 0.6 * r), (h, l, r), (s, l, 0.2 * r), (s, end, 0.8 * r), (-s, end, 0.8 * r), (-s, l, 0.2 * r), (-h, l, r)])
        };
        self.stand.up(16.0, w, vec![Part::new(form)])
    }
    /// Four arms, from `from` to `to`.
    pub fn cross(&self, from: f32, to: f32) -> Sketch {
        let w = self.stand.g.odd(self.wide);
        let arm = |i: usize| line([0.0, -from], [0.0, -to], w).turned(i as f32 / 4.0);
        self.stand.centred(vec![Part::new(Form::Join(0.0, (0..4).map(arm).collect()))])
    }
    /// The bars at its ends stick out by `bar`.
    pub fn text(&self, tall: f32, bar: f32) -> Sketch {
        let g = self.stand.g;
        let (w, y) = (g.odd(self.wide), g.whole(tall));
        let mut all = vec![line([0.0, -y], [0.0, y], w)];
        if bar > 0.0 {
            all.extend([-y, y].map(|y| line([-bar, y], [bar, y], w)));
        }
        self.stand.centred(vec![Part::new(Form::Join(0.4 * self.soft, all))])
    }
    pub fn no(&self, r: f32, wide: f32) -> Sketch {
        let a = r * FRAC_1_SQRT_2;
        self.stand.centred(vec![Part::new(Form::Join(0.0, vec![Form::Arc([0.0, 0.0], r, wide / 2.0, 0.0, 1.0), line([-a, -a], [a, a], wide)]))])
    }
    /// Lies like a pen in the right hand.
    pub fn pen(&self, half: f32, long: f32) -> Sketch {
        let (w, r) = (half, self.soft);
        let form = rounded(&[(0.0, 0.0, (0.3 * r).max(0.5)), (w, 2.4 * w, 0.4 * r), (w, long, r), (-w, long, r), (-w, 2.4 * w, 0.4 * r)]).turned(-0.125);
        let across = (line([-w, 2.5 * w], [w, 2.5 * w], 0.9).turned(-0.125), Ink::Edge);
        self.stand.corner(vec![Part { marks: vec![across], ..Part::new(form) }])
    }
    /// So many fingers beside each other, of which the first points, and a thumb.
    pub fn hand(&self, fingers: usize, wide: f32, palm: f32, creases: bool) -> Sketch {
        let (g, k) = (self.stand.g, self.stand.k);
        let w = g.whole(wide);
        let (r, step) = (w / 2.0, g.whole(wide * 0.95));
        let tops = [0.0, 7.8, 8.6, 9.8];
        let x = |i: usize| i as f32 * step;
        let mut all: Vec<Form> = (0..fingers).map(|i| line([x(i), tops[i] + r], [x(i), 16.0], w)).collect();
        let (left, right, end) = (-r, x(fingers - 1) + r, g.whole(23.0));
        all.push(Form::Line([left - 2.6, 13.4], [left + 2.2, 19.4], r * 0.92));
        let body = rounded(&[(left, 12.0, 0.1), (right, 13.0, 0.1), (right, end - 4.0, 1.6 * palm), (right - 1.8, end, palm), (left + 2.2, end, palm), (left + 0.4, end - 3.0, palm)]);
        let form = Form::Join(0.0, vec![Form::Join(0.5, all), body]);
        let mut marks = vec![];
        if creases {
            let line_wide = g.whole(0.9);
            // Between two fingers, on whole pixels.
            let half = |v: f32| if (v * k).round() as i32 % 2 != 0 { 0.5 } else { 0.0 };
            let shift = half(line_wide) - half(w);
            for i in 1..fingers {
                let at = (((x(i) - step / 2.0) * k - shift).round() + shift) / k;
                marks.push((line([at, tops[i] + 1.0], [at, 15.2], line_wide), Ink::Edge));
            }
        }
        self.stand.up(12.0, w, vec![Part { marks, ..Part::new(form) }])
    }
    /// A pointer with something beside it.
    pub fn with(&self, arrow: Form, mut more: Vec<Part>) -> Sketch {
        more.insert(0, Part::new(arrow));
        self.stand.corner(more)
    }
    /// The shapes that only differ by the measures above.
    pub fn plain(&self, shape: Shape) -> Sketch {
        match shape {
            Shape::UpDown => self.double(0.25),
            Shape::Falling => self.double(0.125),
            Shape::Rising => self.double(-0.125),
            Shape::Move => self.all_ways(),
            Shape::Up => self.up(),
            _ => self.double(0.0),
        }
    }
}

/// `at` is the middle of its bow.
pub fn question(at: [f32; 2], wide: f32) -> Part {
    let ([x, y], w) = (at, wide / 2.0);
    let hook = vec![Form::Arc([x, y], 3.1, w, -0.27, 0.66), line([x + 1.97, y + 2.39], [x, y + 4.1], wide), line([x, y + 4.1], [x, y + 5.4], wide), Form::Disc([x, y + 9.4], w * 1.3)];
    Part::new(Form::Join(0.0, hook))
}
/// `at` is the middle of the head.
pub fn person(at: [f32; 2], k: f32, soft: f32) -> Vec<Part> {
    let [x, y] = at;
    let (w, end) = (4.8 * k, y + 9.6 * k);
    let body = rounded(&[(x - w, end, soft), (x - w, y + 4.4 * k, 4.2 * k), (x + w, y + 4.4 * k, 4.2 * k), (x + w, end, soft)]);
    vec![Part::new(body), Part::new(Form::Disc(at, 3.0 * k))]
}
/// `at` is the middle of its round part.
pub fn pin(at: [f32; 2], k: f32) -> Part {
    let [x, y] = at;
    let drop = Form::Join(0.0, vec![Form::Disc(at, 4.6 * k), rounded(&[(x - 4.2 * k, y + 1.9 * k, 0.2), (x + 4.2 * k, y + 1.9 * k, 0.2), (x, y + 9.2 * k, 0.7)])]);
    Part { marks: vec![(Form::Disc(at, 1.75 * k), Ink::Edge)], ..Part::new(drop) }
}
/// A ring on which a part is lit.
pub fn ring(at: [f32; 2], r: f32, half: f32, long: f32) -> (Part, Lit) {
    let track = Part { ink: Ink::Track, ..Part::new(Form::Arc(at, r, half, 0.0, 1.0)) };
    (track, Box::new(move |t| Form::Arc(at, r, half, t - long / 2.0, long)))
}
/// A disc with a part of it lit, like a clock whose hand is a slice.
pub fn clock(at: [f32; 2], r: f32, long: f32) -> (Part, Lit) {
    let lit = move |t: f32| {
        let on = |i: i32| {
            let (s, c) = ((t + long * i as f32 / 12.0) * TAU).sin_cos();
            [at[0] + s * r, at[1] - c * r]
        };
        Form::Poly(std::iter::once(at).chain((0..=12).map(on)).collect())
    };
    (Part { ink: Ink::Track, ..Part::new(Form::Disc(at, r)) }, Box::new(lit))
}
/// A ring with a dot that goes around on it.
pub fn orbit(r: f32, half: f32, dot: f32) -> (Part, Lit) {
    let track = Part { ink: Ink::Track, ..Part::new(Form::Arc([0.0, 0.0], r, half, 0.0, 1.0)) };
    let lit = move |t: f32| {
        let (s, c) = (t * TAU).sin_cos();
        Form::Disc([s * r, -c * r], dot)
    };
    (track, Box::new(lit))
}
pub fn moving(mut s: Sketch, lit: Lit) -> Sketch {
    s.moving = Some(lit);
    s
}
