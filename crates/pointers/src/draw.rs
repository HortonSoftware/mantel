//! From forms to pixels: a soft shadow, an even line around each part, the body, and marks on it.
use crate::form::{Form, P};
use crate::shapes::{sketch, Shape};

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
/// `line` is how thick the edge is; both are in units, of which there are `k` pixels to one.
fn paint(sheet: &mut Sheet, size: u32, hot: P, k: f32, line: f32, part: &Part, c: Colours) {
    let color = |i: Ink| match i {
        Ink::Body => c.body,
        Ink::Edge => c.edge,
        Ink::Track => [0, 1, 2].map(|i| (c.edge[i] as f32 * 0.68 + c.body[i] as f32 * 0.32) as u8),
    };
    // Where the middle of a pixel is, in units from the hot spot.
    let at = |x: f32, y: f32| [(x - hot[0]) / k, (y - hot[1]) / k];
    let pixel = 1.0 / k;
    // How much of the pixel is within `by` of the form.
    let covered = |f: &Form, x: u32, y: u32, d: f32, by: f32| {
        if (d - by).abs() > 0.75 * pixel {
            return if d < by { 1.0 } else { 0.0 };
        }
        let sub = |i: i32| (i as f32 + 0.5) / FINE as f32;
        let n = (0..FINE * FINE).filter(|i| f.distance(at(x as f32 + sub(i % FINE), y as f32 + sub(i / FINE))) < by).count();
        n as f32 / (FINE * FINE) as f32
    };
    // Most of the sheet is empty, and a look at the middle of a tile is enough to know.
    let reach = line + 0.8 + 2.0 + TILE as f32 * 0.7072 * pixel;
    let tiles = size.div_ceil(TILE);
    let near: Vec<bool> = (0..tiles * tiles)
        .map(|i| {
            let middle = |v: u32| (v * TILE) as f32 + TILE as f32 / 2.0;
            part.form.distance(at(middle(i % tiles), middle(i / tiles))) < reach
        })
        .collect();
    for y in 0..size {
        for x in 0..size {
            if !near[(y / TILE * tiles + x / TILE) as usize] {
                continue;
            }
            let p = at(x as f32 + 0.5, y as f32 + 0.5);
            let d = part.form.distance(p);
            let to = &mut sheet[(y * size + x) as usize];
            // Falls a little down, and is gone after some units.
            let s = part.form.distance([p[0], p[1] - 0.8]) - line;
            let t = (1.0 - (s + 0.6) / 2.6).clamp(0.0, 1.0);
            over(to, [0; 3], 0.28 * t * t);
            let edge = covered(&part.form, x, y, d, line);
            if edge > 0.0 {
                over(to, c.edge, edge);
                over(to, color(part.ink), covered(&part.form, x, y, d, 0.0));
                for (f, ink) in &part.marks {
                    over(to, color(*ink), covered(f, x, y, f.distance(p), 0.0));
                }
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
pub fn draw(shape: Shape, size: u32, c: Colours, still: bool) -> Vec<Image> {
    let steps = if still { 1 } else { shape.steps(size) };
    let k = size as f32 / 32.0;
    let s = sketch(shape, k);
    let hot = [s.origin.0, s.origin.1];
    let mut under = vec![[0.0; 4]; (size * size) as usize];
    s.parts.iter().for_each(|p| paint(&mut under, size, hot, k, s.line, p, c));
    (0..steps)
        .map(|i| {
            let mut sheet = under.clone();
            if let Some(f) = &s.moving {
                paint(&mut sheet, size, hot, k, s.line, &f(i as f32 / steps as f32), c);
            }
            finish(&sheet, size, s.hot)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::ALL;

    /// Every size from the smallest pointer of Windows on a screen at 100 percent to the largest.
    const SIZES: [u32; 9] = [32, 40, 48, 56, 64, 72, 96, 128, 256];

    #[test]
    fn hot_spots_are_where_the_shape_points() {
        use Shape::*;
        for shape in ALL {
            for size in SIZES {
                let i = &draw(shape, size, Colours::WHITE, true)[0];
                let (x, y) = (i.hot.0 as i32, i.hot.1 as i32);
                let what = format!("{shape:?} at {size}");
                let solid = |x, y| i.alpha(x, y) >= 128;
                match shape {
                    Arrow | Help | Starting | Person | Pin | Pen => {
                        assert!(solid(x, y), "{what}: the tip is seen, {}", i.alpha(x, y));
                        // Nothing lies further out on the way that it points.
                        let first = (0..size as i32).flat_map(|b| (0..size as i32).map(move |a| (a, b))).filter(|p| solid(p.0, p.1)).map(|p| p.0 + p.1).min().unwrap();
                        assert!(x + y - first <= 1, "{what}: {first}");
                    }
                    Hand | Up => {
                        assert!(solid(x, y), "{what}: the tip is seen, {}", i.alpha(x, y));
                        assert!((0..y).all(|b| (0..size as i32).all(|a| i.alpha(a, b) < 170)), "{what}: nothing is above it");
                        // In the middle of the top.
                        let row: Vec<i32> = (0..size as i32).filter(|a| solid(*a, y)).collect();
                        assert!((row[0] + row[row.len() - 1] - 2 * x).abs() <= 1, "{what}: {row:?}, {x}");
                    }
                    // The rest is the same on both sides of the pixel, but for its shadow.
                    _ => {
                        let n = size as i32;
                        for (a, b) in (0..n).flat_map(|b| (0..n).map(move |a| (a, b))) {
                            // A pixel that is half covered may fall on either side.
                            let other = i.alpha(2 * x - a, 2 * y - b);
                            assert!(i.alpha(a, b) < 170 || other > 85, "{what}: {a}, {b}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn nothing_is_cut_off_and_all_sizes_have_the_same_form() {
        for shape in ALL {
            let share = |size: u32| {
                let i = &draw(shape, size, Colours::BLACK, true)[0];
                let n = size as i32;
                for e in 0..n {
                    let rim = [i.alpha(e, 0), i.alpha(0, e), i.alpha(e, n - 1), i.alpha(n - 1, e)];
                    assert!(rim.iter().all(|a| *a < 128), "{shape:?} at {size} touches the rim at {e}: {rim:?}");
                }
                i.bgra.chunks_exact(4).map(|p| p[3] as f32 / 255.0).sum::<f32>() / (size * size) as f32
            };
            let large = share(256);
            for size in SIZES {
                // Lines have to be at least a pixel, so small ones are a little heavier.
                let k = share(size) / large;
                assert!((0.55..1.5).contains(&k), "{shape:?} at {size}: {k}");
            }
        }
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
        for shape in ALL {
            let i = &draw(shape, 32, Colours::WHITE, true)[0];
            let like = |v: u8| i.bgra.chunks_exact(4).filter(|p| p[3] > 230 && p[1].abs_diff(v) < 60).count();
            assert!(like(255) >= 8 && like(0x17) >= 8, "{shape:?}: {} and {}", like(255), like(0x17));
        }
    }
    #[test]
    fn what_moves_does_so_evenly_and_begins_anew_without_a_jump() {
        for shape in [Shape::Wait, Shape::Starting] {
            let all = draw(shape, 48, Colours::WHITE, false);
            assert!(all.len() >= 30);
            let far = |a: &Image, b: &Image| a.multiplied().iter().zip(b.multiplied()).map(|(a, b)| a.abs_diff(b) as f32).sum::<f32>();
            let steps: Vec<f32> = (0..all.len()).map(|i| far(&all[i], &all[(i + 1) % all.len()])).collect();
            let (least, most) = (steps.iter().cloned().fold(f32::MAX, f32::min), steps.iter().cloned().fold(0.0, f32::max));
            assert!(least > 0.0 && most < least * 2.5, "{least} to {most}");
            assert!(all.iter().all(|i| i.hot == all[0].hot));
        }
        assert_eq!(draw(Shape::Wait, 48, Colours::WHITE, true).len(), 1);
        assert_eq!(draw(Shape::Arrow, 48, Colours::WHITE, false).len(), 1);
    }
}
