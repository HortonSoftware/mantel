//! The frozen screens, and pictures cut out of them.
use crate::geom::{Area, Screen};
use crate::mark::{in_order, Kind, Mark};
use mantel_kit::compose::Gfx;
use std::rc::Rc;
use std::sync::Arc;
use windows::core::Result;

/// One screen as it was at one moment. BGRA, nothing in it is see-through.
pub struct Shot {
    pub screen: Screen,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Shots(pub Arc<Vec<Shot>>);

/// A finished picture: BGRA, nothing in it is see-through.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

impl Shots {
    pub fn new(shots: Vec<Shot>) -> Shots {
        for s in &shots {
            assert_eq!(s.bgra.len(), s.screen.area.w as usize * s.screen.area.h as usize * 4);
        }
        Shots(Arc::new(shots))
    }
    pub fn screens(&self) -> Vec<Screen> {
        self.0.iter().map(|s| s.screen).collect()
    }
    /// Red, green and blue at a point, if there is a screen.
    pub fn color(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        let s = self.0.iter().find(|s| s.screen.area.contains(x, y))?;
        let a = s.screen.area;
        let i = ((y - a.y) as usize * a.w as usize + (x - a.x) as usize) * 4;
        Some([s.bgra[i + 2], s.bgra[i + 1], s.bgra[i]])
    }
    /// The pixels of an area, whatever screens they are on. It is black where there is none.
    pub fn copy(&self, a: Area) -> Vec<u8> {
        let mut out = [0, 0, 0, 255].repeat(a.w as usize * a.h as usize);
        for s in self.0.iter() {
            let from = s.screen.area;
            let Some(c) = from.common(a) else { continue };
            for y in c.y..c.bottom() {
                let i = ((y - from.y) as usize * from.w as usize + (c.x - from.x) as usize) * 4;
                let o = ((y - a.y) as usize * a.w as usize + (c.x - a.x) as usize) * 4;
                let n = c.w as usize * 4;
                out[o..o + n].copy_from_slice(&s.bgra[i..i + n]);
            }
        }
        out
    }
    /// The area with its marks. A pixel without a mark is exactly what was on the screen, and under what hides nothing is left.
    pub fn finish(&self, gfx: &Gfx, a: Area, marks: &[Rc<Mark>]) -> Result<Picture> {
        let mut bgra = self.copy(a);
        let mut drawn: Option<Area> = None;
        for m in marks {
            match &m.kind {
                Kind::Hide { area, shown, .. } => put(&mut bgra, a, *area, &shown.bgra),
                _ => drawn = m.bounds().common(a).map(|b| drawn.map_or(b, |d| d.around(b))).or(drawn),
            }
        }
        if let Some(d) = drawn {
            let over = gfx.offscreen(d.w as u32, d.h as u32, 1.0, |p| {
                in_order(marks).iter().filter(|(_, m, _)| !matches!(m.kind, Kind::Hide { .. })).for_each(|(_, m, n)| m.draw(p, (d.x, d.y), *n));
            })?;
            blend(&mut bgra, a, d, &over);
        }
        Ok(Picture { w: a.w as u32, h: a.h as u32, bgra })
    }
}

fn rows(to: Area, from: Area) -> impl Iterator<Item = (usize, usize, usize)> {
    let c = to.common(from);
    c.into_iter().flat_map(move |c| {
        (c.y..c.bottom()).map(move |y| {
            let at = |a: Area| ((y - a.y) as usize * a.w as usize + (c.x - a.x) as usize) * 4;
            (at(to), at(from), c.w as usize * 4)
        })
    })
}
fn put(to: &mut [u8], ta: Area, from: Area, pixels: &[u8]) {
    for (o, i, n) in rows(ta, from) {
        to[o..o + n].copy_from_slice(&pixels[i..i + n]);
    }
}
/// Lay premultiplied pixels over opaque ones.
fn blend(to: &mut [u8], ta: Area, from: Area, pixels: &[u8]) {
    for (o, i, n) in rows(ta, from) {
        for (d, s) in to[o..o + n].chunks_exact_mut(4).zip(pixels[i..i + n].chunks_exact(4)).filter(|(_, s)| s[3] > 0) {
            let rest = 255 - s[3] as u32;
            (0..3).for_each(|c| d[c] = (s[c] as u32 + (d[c] as u32 * rest + 127) / 255).min(255) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::area;
    use crate::hide::{self, Style};
    use crate::mark::COLORS;

    /// Two screens beside each other, the right one lower and at another scale. Every pixel says where it is.
    fn two() -> Shots {
        let one = |a: Area, scale: f32| {
            let bgra = (0..a.h).flat_map(|y| (0..a.w).flat_map(move |x| [(a.x + x) as u8, (a.y + y) as u8, if a.x < 0 { 1 } else { 2 }, 255])).collect();
            Shot { screen: Screen { area: a, scale }, bgra }
        };
        Shots::new(vec![one(area(0, 0, 200, 150), 1.0), one(area(-100, 50, 100, 150), 1.5)])
    }

    #[test]
    fn a_picture_over_two_screens_has_the_pixels_of_both() {
        let s = two();
        let a = area(-10, 40, 20, 20);
        let p = s.copy(a);
        let at = |x: i32, y: i32| &p[(((y - a.y) * a.w + x - a.x) * 4) as usize..][..4];
        assert_eq!(at(-1, 50), [255, 50, 1, 255]);
        assert_eq!(at(0, 50), [0, 50, 2, 255]);
        assert_eq!(at(-1, 49), [0, 0, 0, 255], "there is no screen");
        assert_eq!(s.color(-1, 50), Some([1, 50, 255]));
        assert_eq!(s.color(-1, 49), None);
    }
    #[test]
    fn nothing_of_the_hidden_pixels_is_in_the_saved_file() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        // White, with a secret of black and red stripes in the middle.
        let (all, secret) = (area(0, 0, 160, 90), area(40, 30, 64, 24));
        let fill = |by: i32| {
            let bgra =
                (0..all.h).flat_map(|y| (0..all.w).flat_map(move |x| if secret.contains(x, y) && (x + by) % 2 == 0 { [0, 0, if y % 2 == 0 { 255 } else { 0 }, 255] } else { [255; 4] })).collect();
            Shots::new(vec![Shot { screen: Screen { area: all, scale: 1.0 }, bgra }])
        };
        for style in [Style::Blur, Style::Squares] {
            let done = |s: &Shots| {
                let m = |kind| Rc::new(Mark { kind, color: COLORS[3], level: 0, scale: 1.0 });
                let marks = [m(Kind::Line((0.0, 20.0), (159.0, 20.0))), m(hide::kind(s, secret, style))];
                let p = s.finish(&gfx, all, &marks).unwrap();
                // What counts is the file, so it is written and read again.
                let file = crate::png::encode(&p).unwrap();
                assert_eq!(crate::png::decode(&file).unwrap(), p);
                p
            };
            let (one, two) = (done(&fill(0)), done(&fill(1)));
            let at = |p: &Picture, x: i32, y: i32| p.bgra[((y * all.w + x) * 4) as usize..][..3].to_vec();
            for y in secret.y..secret.bottom() {
                for x in secret.x..secret.right() {
                    let c = at(&one, x, y);
                    assert!(c.iter().all(|v| (30..225).contains(v)), "{style:?}: {c:?} at {x}, {y} is a colour of the secret");
                    assert_eq!(c, at(&two, x, y), "{style:?}: another secret looks the same");
                }
            }
            assert_eq!(at(&one, 39, 30), [255; 3], "beside it nothing has changed");
            assert_ne!(at(&one, 80, 20), [255; 3], "the line is there");
        }
    }
    #[test]
    fn what_was_drawn_outside_the_area_is_not_in_the_picture() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let s = two();
        let marks = [Rc::new(Mark { kind: Kind::Line((0.0, 100.0), (199.0, 100.0)), color: COLORS[0], level: 0, scale: 1.0 })];
        let (a, b) = (area(-20, 60, 60, 60), area(20, 10, 50, 50));
        let p = s.finish(&gfx, a, &marks).unwrap();
        let red = |x: i32, y: i32| p.bgra[(((y - a.y) * a.w + x - a.x) * 4) as usize + 2] > 200;
        assert!(red(20, 100) && !red(-10, 100) && !red(20, 110));
        assert_eq!(s.finish(&gfx, b, &marks).unwrap().bgra, s.copy(b));
    }
}
