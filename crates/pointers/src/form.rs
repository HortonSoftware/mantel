//! Outlines as distances: how far a point is from the edge of a form, negative inside. From that come the body, an even line around it and
//! the shadow, sharp at any size, because nothing is ever a picture that is made larger.

pub type P = [f32; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: P) -> f32 {
    a[0].hypot(a[1])
}
fn unit(a: P) -> P {
    let l = len(a).max(1e-6);
    [a[0] / l, a[1] / l]
}
/// Distance to the line between two points.
fn to_line(p: P, a: P, b: P) -> f32 {
    let (ap, ab) = (sub(p, a), sub(b, a));
    let t = (dot(ap, ab) / dot(ab, ab).max(1e-9)).clamp(0.0, 1.0);
    len([ap[0] - ab[0] * t, ap[1] - ab[1] * t])
}

#[derive(Clone, Debug)]
pub enum Form {
    /// Closed, either way round.
    Poly(Vec<P>),
    /// A line with round ends, and half its width.
    Line(P, P, f32),
    /// A part of a circle with round ends: centre, radius, half the width, where it begins and how far it goes. In turns, clockwise from the top.
    Arc(P, f32, f32, f32, f32),
    Disc(P, f32),
    /// Together, with corners between them filled this far.
    Join(f32, Vec<Form>),
}

impl Form {
    pub fn distance(&self, p: P) -> f32 {
        match self {
            Form::Poly(all) => {
                let (mut d, mut inside) = (f32::MAX, false);
                for (i, &a) in all.iter().enumerate() {
                    let b = all[(i + 1) % all.len()];
                    d = d.min(to_line(p, a, b));
                    if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                        inside = !inside;
                    }
                }
                if inside {
                    -d
                } else {
                    d
                }
            }
            Form::Line(a, b, r) => to_line(p, *a, *b) - r,
            Form::Arc(c, r, half, from, sweep) => {
                let v = sub(p, *c);
                let ring = (len(v) - r).abs() - half;
                if *sweep >= 1.0 {
                    return ring;
                }
                let turn = v[0].atan2(-v[1]) / std::f32::consts::TAU;
                if (turn - from).rem_euclid(1.0) <= *sweep {
                    return ring;
                }
                let end = |t: f32| {
                    let (s, co) = (t * std::f32::consts::TAU).sin_cos();
                    len(sub(v, [s * r, -co * r])) - half
                };
                end(*from).min(end(from + sweep))
            }
            Form::Disc(c, r) => len(sub(p, *c)) - r,
            Form::Join(k, all) => all.iter().map(|f| f.distance(p)).reduce(|a, b| soft_min(a, b, *k)).unwrap_or(f32::MAX),
        }
    }
    pub fn turned(self, turns: f32) -> Form {
        let (s, c) = (turns * std::f32::consts::TAU).sin_cos();
        self.map(turns, &|p| [p[0] * c - p[1] * s, p[0] * s + p[1] * c])
    }
    pub fn moved(self, x: f32, y: f32) -> Form {
        self.map(0.0, &|p| [p[0] + x, p[1] + y])
    }
    fn map(self, turns: f32, f: &dyn Fn(P) -> P) -> Form {
        match self {
            Form::Poly(all) => Form::Poly(all.into_iter().map(f).collect()),
            Form::Line(a, b, r) => Form::Line(f(a), f(b), r),
            Form::Arc(c, r, h, from, sweep) => Form::Arc(f(c), r, h, from + turns, sweep),
            Form::Disc(c, r) => Form::Disc(f(c), r),
            Form::Join(k, all) => Form::Join(k, all.into_iter().map(|a| a.map(turns, f)).collect()),
        }
    }
}
fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    let h = if k > 0.0 { (k - (a - b).abs()).max(0.0) / k } else { 0.0 };
    a.min(b) - h * h * k * 0.25
}

/// A polygon whose corners are rounded with a radius each, or as far as its sides allow.
pub fn rounded(points: &[(f32, f32, f32)]) -> Form {
    let n = points.len();
    let at = |i: usize| [points[i % n].0, points[i % n].1];
    let mut out = vec![];
    for (i, corner) in points.iter().enumerate() {
        let (a, b, c) = (at(i + n - 1), at(i), at(i + 1));
        let (u, v) = (unit(sub(a, b)), unit(sub(c, b)));
        let half = dot(u, v).clamp(-1.0, 1.0).acos() / 2.0;
        // Half of a side at most, so that two corners never meet.
        let most = len(sub(a, b)).min(len(sub(c, b))) * 0.5 * half.tan();
        let r = corner.2.min(most);
        if r < 0.02 || half > 1.55 {
            out.push(b);
            continue;
        }
        let mid = unit([u[0] + v[0], u[1] + v[1]]);
        let o = [b[0] + mid[0] * r / half.sin(), b[1] + mid[1] * r / half.sin()];
        let cut = r / half.tan();
        let (s, e) = ([b[0] + u[0] * cut, b[1] + u[1] * cut], [b[0] + v[0] * cut, b[1] + v[1] * cut]);
        let angle = |p: P| (p[1] - o[1]).atan2(p[0] - o[0]);
        let from = angle(s);
        let mut by = angle(e) - from;
        by -= (by / std::f32::consts::TAU).round() * std::f32::consts::TAU;
        let steps = (by.abs() / 0.12).ceil().max(2.0);
        out.extend((0..=steps as usize).map(|i| {
            let (y, x) = (from + by * i as f32 / steps).sin_cos();
            [o[0] + x * r, o[1] + y * r]
        }));
    }
    Form::Poly(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_are_those_of_the_outline() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.02, "{a} is not {b}");
        let square = Form::Poly(vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]);
        near(square.distance([2.0, 1.0]), -1.0);
        near(square.distance([7.0, 8.0]), 5.0);
        let soft = rounded(&[(0.0, 0.0, 2.0), (4.0, 0.0, 2.0), (4.0, 4.0, 2.0), (0.0, 4.0, 2.0)]);
        near(soft.distance([2.0, 2.0]), -2.0);
        near(soft.distance([0.0, 0.0]), 8f32.sqrt() - 2.0);
        // A quarter, from the top to the right.
        let arc = Form::Arc([0.0, 0.0], 5.0, 1.0, 0.0, 0.25);
        near(arc.distance([3.0, -4.0]), -1.0);
        near(arc.distance([0.0, 5.0]), 50f32.sqrt() - 1.0);
        near(arc.clone().turned(0.5).distance([0.0, 5.0]), -1.0);
        near(Form::Line([0.0, 0.0], [2.0, 0.0], 0.5).turned(0.25).distance([0.0, 2.5]), 0.0);
    }
}
