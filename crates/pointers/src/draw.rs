//! From forms to pixels: a soft shadow, an even line around each part, the body, and marks on it.
use crate::form::{Form, P};
use crate::shapes::{sketch, Shape, Style};

pub type Rgb = [u8; 3];

/// The two colours of a pointer. Wherever one cannot be seen, the other can.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Colours {
    pub body: Rgb,
    pub edge: Rgb,
}
const DARK: Rgb = [0x17, 0x17, 0x1a];
const LIGHT: Rgb = [0xff; 3];

impl Colours {
    pub const WHITE: Colours = Colours { body: LIGHT, edge: DARK };
    pub const BLACK: Colours = Colours { body: DARK, edge: LIGHT };
    /// With the edge that stands out more.
    pub fn of(body: Rgb) -> Colours {
        Colours { body, edge: if contrast(body, DARK) >= contrast(body, LIGHT) { DARK } else { LIGHT } }
    }
}
fn luminance(c: Rgb) -> f32 {
    let f = |v: u8| ((v as f32 / 255.0 + 0.055) / 1.055).powf(2.4);
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Body,
    Edge,
    /// The part of a ring that is not lit.
    Track,
}
/// One thing with its line around it.
#[derive(Clone, Debug)]
pub struct Part {
    pub form: Form,
    pub ink: Ink,
    pub marks: Vec<(Form, Ink)>,
}
impl Part {
    pub fn new(form: Form) -> Part {
        Part { form, ink: Ink::Body, marks: vec![] }
    }
}

/// `size` pixels wide and high. BGRA from the top, not multiplied by its alpha, as files of pointers have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub size: u32,
    pub hot: (u32, u32),
    pub bgra: Vec<u8>,
}
impl Image {
    pub fn alpha(&self, x: i32, y: i32) -> u8 {
        let n = self.size as i32;
        if (0..n).contains(&x) && (0..n).contains(&y) {
            self.bgra[(y * n + x) as usize * 4 + 3]
        } else {
            0
        }
    }
    pub fn multiplied(&self) -> Vec<u8> {
        self.bgra.chunks_exact(4).flat_map(|p| [0, 1, 2, 3].map(|i| if i == 3 { p[3] } else { (p[i] as u32 * p[3] as u32 / 255) as u8 })).collect()
    }
}

/// So many small squares to a side of a pixel, where an edge runs through it.
const FINE: i32 = 6;
const TILE: u32 = 8;

/// Pixels multiplied by their alpha, from 0 to 1.
type Sheet = Vec<[f32; 4]>;

fn over(to: &mut [f32; 4], c: Rgb, a: f32) {
    for i in 0..3 {
        to[i] = c[i] as f32 / 255.0 * a + to[i] * (1.0 - a);
    }
    to[3] = a + to[3] * (1.0 - a);
}
/// Where the pixels lie: how many there are to a side, where the units begin, and how many pixels there are to one.
#[derive(Clone, Copy)]
struct Place {
    size: u32,
    hot: P,
    k: f32,
    sharp: bool,
}
impl Place {
    fn at(&self, x: f32, y: f32) -> P {
        [(x - self.hot[0]) / self.k, (y - self.hot[1]) / self.k]
    }
    /// How much of the pixel is within `by` of the form.
    fn covered(&self, f: &Form, x: u32, y: u32, by: f32) -> f32 {
        let d = f.distance(self.at(x as f32 + 0.5, y as f32 + 0.5));
        if self.sharp || (d - by).abs() > 0.75 / self.k {
            return if d < by { 1.0 } else { 0.0 };
        }
        let sub = |i: i32| (i as f32 + 0.5) / FINE as f32;
        let n = (0..FINE * FINE).filter(|i| f.distance(self.at(x as f32 + sub(i % FINE), y as f32 + sub(i / FINE))) < by).count();
        n as f32 / (FINE * FINE) as f32
    }
    /// The pixels that may be within `by` of the form. Most of the sheet is empty, and a look at the middle of a tile is enough to know.
    fn near(&self, f: &Form, by: f32) -> Vec<(u32, u32)> {
        let reach = by + (TILE as f32 * 0.7072 + 1.0) / self.k;
        let (n, tiles) = (self.size, self.size.div_ceil(TILE));
        let middle = |v: u32| (v * TILE) as f32 + TILE as f32 / 2.0;
        let seen = (0..tiles * tiles).map(|i| (i % tiles, i / tiles)).filter(|t| f.distance(self.at(middle(t.0), middle(t.1))) < reach);
        let all = |v: u32| v * TILE..((v + 1) * TILE).min(n);
        seen.flat_map(|(a, b)| all(b).flat_map(move |y| all(a).map(move |x| (x, y)))).collect()
    }
    fn index(&self, x: u32, y: u32) -> usize {
        (y * self.size + x) as usize
    }
}
fn color(i: Ink, c: Colours) -> Rgb {
    match i {
        Ink::Body => c.body,
        Ink::Edge => c.edge,
        Ink::Track => [0, 1, 2].map(|i| (c.edge[i] as f32 * 0.68 + c.body[i] as f32 * 0.32) as u8),
    }
}
/// The darkest that the shadow gets.
const SHADE: f32 = 0.28;
/// One for all parts, and under all of them: none of them darkens another. Falls a little down, and is gone after some units.
fn shade(sheet: &mut Sheet, g: Place, line: f32, parts: &[Part]) {
    let all = Form::Join(0.0, parts.iter().map(|p| p.form.clone()).collect());
    for (x, y) in g.near(&all, line + 0.8 + 2.0) {
        let p = g.at(x as f32 + 0.5, y as f32 + 0.5);
        let s = all.distance([p[0], p[1] - 0.8]) - line;
        let t = (1.0 - (s + 0.6) / 2.6).clamp(0.0, 1.0);
        over(&mut sheet[g.index(x, y)], [0; 3], SHADE * t * t);
    }
}
/// `line` is how thick the edge is, in units.
fn paint(sheet: &mut Sheet, g: Place, line: f32, part: &Part, c: Colours) {
    for (x, y) in g.near(&part.form, line) {
        let edge = g.covered(&part.form, x, y, line);
        if edge > 0.0 {
            let to = &mut sheet[g.index(x, y)];
            over(to, c.edge, edge);
            over(to, color(part.ink, c), g.covered(&part.form, x, y, 0.0));
            for (f, ink) in &part.marks {
                over(to, color(*ink, c), g.covered(f, x, y, 0.0));
            }
        }
    }
}

fn finish(sheet: &Sheet, size: u32, hot: (u32, u32)) -> Image {
    let one = |p: &[f32; 4]| {
        let v = |i: usize| (p[i] / p[3].max(1e-6) * 255.0).round().clamp(0.0, 255.0) as u8;
        match (p[3] * 255.0).round() as u8 {
            0 => [0; 4],
            a => [v(2), v(1), v(0), a],
        }
    };
    Image { size, hot, bgra: sheet.iter().flat_map(one).collect() }
}

/// The pictures of one pointer: one, or all steps of its movement.
pub fn draw(style: Style, shape: Shape, size: u32, c: Colours, still: bool) -> Vec<Image> {
    let steps = if still { 1 } else { shape.steps(size) };
    let k = size as f32 / 32.0;
    let s = sketch(style, shape, k);
    let g = Place { size, hot: [s.origin.0, s.origin.1], k, sharp: s.sharp };
    let mut under = vec![[0.0; 4]; (size * size) as usize];
    shade(&mut under, g, s.line, &s.parts);
    s.parts.iter().for_each(|p| paint(&mut under, g, s.line, p, c));
    (0..steps)
        .map(|i| {
            let mut sheet = under.clone();
            if let Some(f) = &s.moving {
                let lit = f(i as f32 / steps as f32);
                for (x, y) in g.near(&lit, 0.0) {
                    over(&mut sheet[g.index(x, y)], c.body, g.covered(&lit, x, y, 0.0));
                }
            }
            finish(&sheet, size, s.hot)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::{ALL, STYLES};

    /// Every shape of every set. The sets are looked at side by side, because it is a lot to draw.
    fn each(f: impl Fn(Style, Shape) + Sync) {
        std::thread::scope(|t| {
            for s in STYLES {
                let f = &f;
                t.spawn(move || ALL.iter().for_each(|shape| f(s.0, *shape)));
            }
        });
    }

    /// From the smallest pointer of Windows on a screen at 100 percent to a large one, with some that only a scaling of one's own gives.
    const SIZES: [u32; 14] = [32, 34, 36, 38, 40, 48, 50, 51, 56, 64, 72, 96, 128, 256];

    /// The same on both sides of the pixel that points, but for its shadow.
    fn even(i: &Image, off: i32, what: &str) {
        let (n, x, y) = (i.size as i32, i.hot.0 as i32, i.hot.1 as i32);
        for (a, b) in (0..n).flat_map(|b| (0..n).map(move |a| (a, b))) {
            // A pixel that is half covered may fall on either side.
            let other = i.alpha(2 * x + off - a, 2 * y + off - b);
            assert!(i.alpha(a, b) < 170 || other > 85, "{what}: {a}, {b}");
        }
    }
    #[test]
    fn hot_spots_are_where_the_shape_points() {
        use Shape::*;
        each(|style, shape| {
            for size in SIZES {
                let i = &draw(style, shape, size, Colours::WHITE, true)[0];
                let (x, y) = (i.hot.0 as i32, i.hot.1 as i32);
                let what = format!("{style:?} {shape:?} at {size}");
                let solid = |x, y| i.alpha(x, y) >= 128;
                // A square of the large ones has no pixel in its middle if it is an even number wide.
                let square = if style == Style::Pixel { size as i32 / 16 } else { 1 };
                let off = (square + 1) % 2;
                match shape {
                    // It points with the middle of its dot.
                    Help | Starting | Person | Pin if style == Style::Dot => {
                        assert_eq!(i.hot, draw(style, Arrow, size, Colours::WHITE, true)[0].hot, "{what}");
                        let far = size as i32 / 10;
                        assert!([(far, 0), (-far, 0), (0, far), (0, -far)].iter().all(|d| solid(x + d.0, y + d.1)), "{what}: the dot is around it");
                    }
                    Arrow | Hand if style == Style::Dot => even(i, off, &what),
                    Arrow | Help | Starting | Person | Pin | Pen => {
                        assert!(solid(x, y), "{what}: the tip is seen, {}", i.alpha(x, y));
                        // Nothing lies further out on the way that it points.
                        let first = (0..size as i32).flat_map(|b| (0..size as i32).map(move |a| (a, b))).filter(|p| solid(p.0, p.1)).map(|p| p.0 + p.1).min().unwrap();
                        assert!(x + y - first <= square, "{what}: {first}");
                    }
                    Hand | Up => {
                        assert!(solid(x, y), "{what}: the tip is seen, {}", i.alpha(x, y));
                        assert!((0..y).all(|b| (0..size as i32).all(|a| i.alpha(a, b) < 170)), "{what}: nothing is above it");
                        // In the middle of the top.
                        let row: Vec<i32> = (0..size as i32).filter(|a| solid(*a, y)).collect();
                        assert!((row[0] + row[row.len() - 1] - 2 * x).abs() <= 1, "{what}: {row:?}, {x}");
                    }
                    _ => even(i, off, &what),
                }
            }
        });
    }
    #[test]
    fn nothing_is_cut_off_and_all_sizes_have_the_same_form() {
        each(|style, shape| {
            let share = |size: u32| {
                let i = &draw(style, shape, size, Colours::BLACK, true)[0];
                let n = size as i32;
                for e in 0..n {
                    let rim = [i.alpha(e, 0), i.alpha(0, e), i.alpha(e, n - 1), i.alpha(n - 1, e)];
                    assert!(rim.iter().all(|a| *a < 128), "{style:?} {shape:?} at {size} touches the rim at {e}: {rim:?}");
                }
                i.bgra.chunks_exact(4).map(|p| p[3] as f32 / 255.0).sum::<f32>() / (size * size) as f32
            };
            let large = share(256);
            for size in SIZES {
                // Lines have to be at least a pixel, so small ones are a little heavier.
                let k = share(size) / large;
                assert!((0.55..1.5).contains(&k), "{style:?} {shape:?} at {size}: {k}");
            }
        });
    }
    #[test]
    fn it_is_seen_on_white_on_black_and_in_every_accent() {
        for h in 0..36 {
            for l in 1..10 {
                let c = mantel_kit::shapes::color::Color::from_hsl(h as f32 * 10.0, 0.8, l as f32 / 10.0);
                let body = [c.r, c.g, c.b].map(|v| (v * 255.0) as u8);
                let c = Colours::of(body);
                assert!(contrast(c.body, c.edge) >= 3.9, "{c:?}");
                for ground in [[0; 3], [255; 3]] {
                    assert!(contrast(c.body, ground).max(contrast(c.edge, ground)) >= 3.9, "{c:?}");
                }
            }
        }
        // And both colours are really there, also at the smallest size.
        each(|style, shape| {
            let i = &draw(style, shape, 32, Colours::WHITE, true)[0];
            let like = |v: u8| i.bgra.chunks_exact(4).filter(|p| p[3] > 230 && p[1].abs_diff(v) < 60).count();
            assert!(like(255) >= 8 && like(0x17) >= 8, "{style:?} {shape:?}: {} and {}", like(255), like(0x17));
        });
    }
    /// Around a part there is only the shadow, once, and nothing on a part is darkened by that of another.
    #[test]
    fn the_shadow_is_one_and_under_everything() {
        each(|style, shape| {
            let k = 3.0;
            let s = sketch(style, shape, k);
            let i = &draw(style, shape, 96, Colours::WHITE, true)[0];
            for (x, y) in (0..96).flat_map(|y| (0..96).map(move |x| (x, y))) {
                let p = [(x as f32 + 0.5 - s.origin.0) / k, (y as f32 + 0.5 - s.origin.1) / k];
                let d = |by: f32| s.parts.iter().map(|a| a.form.distance(p) - by).fold(f32::MAX, f32::min);
                if d(s.line) > 0.75 / k {
                    assert!(i.alpha(x, y) <= (SHADE * 255.0) as u8 + 1, "{style:?} {shape:?} at {x}, {y}: {}", i.alpha(x, y));
                }
                if (style, shape) == (Style::Soft, Shape::Person) && d(0.0) < -0.75 / k && s.parts.iter().filter(|a| a.form.distance(p) < s.line + 0.75 / k).count() == 1 {
                    let at = (y * 96 + x) as usize * 4;
                    assert_eq!(i.bgra[at..at + 4], [255; 4], "{x}, {y}");
                }
            }
        });
    }
    #[test]
    fn what_moves_does_so_evenly_and_begins_anew_without_a_jump() {
        each(|style, shape| {
            if shape.steps(48) == 1 {
                return;
            }
            let all = draw(style, shape, 48, Colours::WHITE, false);
            assert!(all.len() >= 30);
            let far = |a: &Image, b: &Image| a.multiplied().iter().zip(b.multiplied()).map(|(a, b)| a.abs_diff(b) as f32).sum::<f32>();
            let steps: Vec<f32> = (0..all.len()).map(|i| far(&all[i], &all[(i + 1) % all.len()])).collect();
            let (least, most) = (steps.iter().cloned().fold(f32::MAX, f32::min), steps.iter().cloned().fold(0.0, f32::max));
            if style == Style::Pixel {
                // From square to square.
                assert!(steps.iter().filter(|s| **s > 0.0).count() >= 12, "{shape:?}: {steps:?}");
            } else {
                assert!(least > 0.0 && most < least * 2.5, "{style:?} {shape:?}: {least} to {most}");
            }
            assert!(all.iter().all(|i| i.hot == all[0].hot));
        });
        assert_eq!(draw(Style::Soft, Shape::Wait, 48, Colours::WHITE, true).len(), 1);
        assert_eq!(draw(Style::Soft, Shape::Arrow, 48, Colours::WHITE, false).len(), 1);
    }
}
