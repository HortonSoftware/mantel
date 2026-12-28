//! The first set: round corners, a wide arrow without a tail, and one even line around everything.
use crate::draw::{Ink, Part};
use crate::form::{rounded, Form};
use crate::shapes::{line, Grid, Shape, Sketch, Stand};

/// Half the angle of the tip. The left side stands upright.
const LEAN: f32 = 23.5 / 360.0;
fn arrow() -> Form {
    let (s, c) = (LEAN * std::f32::consts::TAU).sin_cos();
    let long = 19.4;
    let (x, y) = (long * s, long * c);
    rounded(&[(0.0, 0.0, 0.35), (x, y, 1.9), (0.0, y - 4.1, 1.5), (-x, y, 1.9)]).turned(-LEAN)
}
/// Two heads and a stem, lying flat.
fn double(g: Grid, long: f32, head: f32, half: f32) -> Form {
    let s = g.odd(2.3) / 2.0;
    let (l, d) = (long, long - head);
    let one = |k: f32| [(k * l, 0.0, 0.7), (k * d, k * half, 1.0), (k * (d + 0.7), k * s, 0.3), (-k * (d + 0.7), k * s, 0.3), (-k * d, k * half, 1.0)];
    rounded(&[one(1.0), one(-1.0)].concat())
}
/// A ring with a part that is lit, which runs around once and grows and shrinks on the way.
fn ring(at: [f32; 2], r: f32, half: f32) -> (Part, impl Fn(f32) -> Form) {
    let track = Part { ink: Ink::Track, ..Part::new(Form::Arc(at, r, half, 0.0, 1.0)) };
    (track, move |t: f32| {
        let breath = (t * std::f32::consts::TAU).cos();
        let sweep = 0.34 - 0.1 * breath;
        Form::Arc(at, r, half, t - sweep / 2.0, sweep)
    })
}

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let stand = Stand::new(k, 1.12);
    let g = stand.g;
    let with_arrow = |mut more: Vec<Part>| {
        more.insert(0, Part::new(arrow()));
        stand.corner(more)
    };
    // The sides of a head that is turned by an eighth stand upright and lie flat, and these end on whole pixels too.
    let slant = ((11.4 * std::f32::consts::FRAC_1_SQRT_2 * k - 0.5).round() + 0.5) / k * std::f32::consts::SQRT_2;
    match shape {
        Shape::Arrow => with_arrow(vec![]),
        Shape::Help => {
            let (x, y, w) = (19.4, 12.6, 1.15);
            let hook = vec![Form::Arc([x, y], 3.1, w, -0.27, 0.66), line([x + 1.97, y + 2.39], [x, y + 4.1], 2.0 * w), line([x, y + 4.1], [x, y + 5.7], 2.0 * w), Form::Disc([x, y + 9.9], 1.55)];
            with_arrow(vec![Part::new(Form::Join(0.0, hook))])
        }
        Shape::Starting => {
            let (track, lit) = ring([19.4, 19.4], 5.0, 1.15);
            let mut s = with_arrow(vec![track]);
            s.moving = Some(Box::new(lit));
            s
        }
        Shape::Wait => {
            let (track, lit) = ring([0.0, 0.0], 8.6, 1.65);
            let mut s = stand.centred(vec![track]);
            s.moving = Some(Box::new(lit));
            s
        }
        Shape::Person => {
            let (x, y) = (19.6, 13.4);
            let (left, right, end) = (g.whole(x - 5.0), g.whole(x + 5.0), g.whole(y + 10.0));
            let x = (left + right) / 2.0;
            let body = rounded(&[(left, end, 1.6), (left, y + 4.4, 4.4), (right, y + 4.4, 4.4), (right, end, 1.6)]);
            with_arrow(vec![Part::new(body), Part::new(Form::Disc([x, y], 3.1))])
        }
        Shape::Pin => {
            let (x, y) = (19.6, 14.6);
            let drop = Form::Join(0.0, vec![Form::Disc([x, y], 4.7), rounded(&[(x - 4.3, y + 1.9, 0.2), (x + 4.3, y + 1.9, 0.2), (x, y + 9.4, 0.8)])]);
            with_arrow(vec![Part { marks: vec![(Form::Disc([x, y], 1.75), Ink::Edge)], ..Part::new(drop) }])
        }
        Shape::Cross => {
            let w = g.odd(1.7);
            let arms = (0..4).map(|i| line([0.0, -3.6], [0.0, -11.2], w).turned(i as f32 / 4.0)).collect();
            stand.centred(vec![Part::new(Form::Join(0.0, arms))])
        }
        Shape::Text => {
            let (w, y) = (g.odd(1.7), g.whole(8.6));
            let (h, x, o) = (w / 2.0, 3.4, w / 2.0);
            // A quarter of it, from the end of a bar to the stem.
            let q = |a: f32, b: f32| [(a * x, b * (y + h), o), (a * x, b * (y - h), o), (a * h, b * (y - h), 0.9)];
            let mut all = q(1.0, 1.0).to_vec();
            all.extend(q(1.0, -1.0).iter().rev());
            all.extend(q(-1.0, -1.0));
            all.extend(q(-1.0, 1.0).iter().rev());
            stand.centred(vec![Part::new(rounded(&all))])
        }
        Shape::No => {
            let (r, w) = (8.2, 2.9);
            let across = r * std::f32::consts::FRAC_1_SQRT_2;
            stand.centred(vec![Part::new(Form::Join(0.0, vec![Form::Arc([0.0, 0.0], r, w / 2.0, 0.0, 1.0), line([-across, -across], [across, across], w)]))])
        }
        Shape::LeftRight => stand.centred(vec![Part::new(double(g, 11.2, 5.3, 5.1))]),
        Shape::UpDown => stand.centred(vec![Part::new(double(g, 11.2, 5.3, 5.1).turned(0.25))]),
        Shape::Falling => stand.centred(vec![Part::new(double(g, slant, 5.2, 5.2).turned(0.125))]),
        Shape::Rising => stand.centred(vec![Part::new(double(g, slant, 5.2, 5.2).turned(-0.125))]),
        Shape::Move => stand.centred(vec![Part::new(Form::Join(0.0, vec![double(g, 12.2, 4.2, 3.7), double(g, 12.2, 4.2, 3.7).turned(0.25)]))]),
        Shape::Up => {
            let s = g.odd(2.6) / 2.0;
            let form = rounded(&[(0.0, 0.0, 0.5), (6.3, 8.6, 1.3), (s, 7.4, 0.4), (s, 19.5, 1.0), (-s, 19.5, 1.0), (-s, 7.4, 0.4), (-6.3, 8.6, 1.3)]);
            stand.up(16.0, 2.0 * s, vec![Part::new(form)])
        }
        Shape::Hand => {
            let w = g.whole(4.1);
            let r = w / 2.0;
            let finger = |x: f32, y: f32, to: f32, r: f32| Form::Line([x, y + r], [x, to], r);
            let (left, end) = (0.2 - r, g.whole(24.4));
            let thumb = Form::Line([-4.9, 14.2], [0.6, 20.6], 1.95);
            // The palm goes on where the thumb and the last finger end, without a dent.
            let under = |y: f32| -0.88 + (y - 21.87) * 5.5 / 6.4;
            let palm = rounded(&[(left, 12.0, 0.1), (13.45, 13.0, 0.1), (13.45, 19.6, 6.5), (10.2, end, 3.4), (under(end), end, 3.4), (left, 21.87 + (left + 0.88) * 6.4 / 5.5, 0.5)]);
            let fingers = vec![finger(0.0, 0.0, 14.0, r), finger(4.0, 8.2, 16.0, 2.0), finger(7.9, 9.0, 16.0, 1.95), finger(11.6, 10.4, 14.0, 1.85), thumb];
            let all = Form::Join(0.0, vec![Form::Join(0.6, fingers), palm]);
            // Creases stand on whole pixels as well.
            let wide = g.whole(0.95);
            let half = |v: f32| if (v * k).round() as i32 % 2 != 0 { 0.5 } else { 0.0 };
            let shift = half(wide) - half(w);
            let crease = |x: f32, from: f32, to: f32| (line([((x * k - shift).round() + shift) / k, from], [((x * k - shift).round() + shift) / k, to], wide), Ink::Edge);
            stand.up(12.0, w, vec![Part { marks: vec![crease(2.02, 8.8, 14.9), crease(5.95, 9.5, 15.1), crease(9.8, 10.7, 15.3)], ..Part::new(all) }])
        }
        Shape::Pen => {
            let w = 2.75;
            let form = rounded(&[(0.0, 0.0, 0.4), (w, 6.6, 0.6), (w, 24.0, 1.6), (-w, 24.0, 1.6), (-w, 6.6, 0.6)]).turned(-0.125);
            let across = |y: f32, wide: f32| (line([-w, y], [w, y], wide).turned(-0.125), Ink::Edge);
            stand.corner(vec![Part { marks: vec![across(6.9, 0.9), across(19.6, 0.9)], ..Part::new(form) }])
        }
    }
}
