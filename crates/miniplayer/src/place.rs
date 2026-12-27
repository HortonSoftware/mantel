//! Where the picture is on the screen, in pixels, and what of it is remembered, in units that look the same on every screen.
use serde::{Deserialize, Serialize};

/// The distance from the corner of the screen, once it has snapped there.
const MARGIN: f32 = 16.0;
/// So near a corner it goes there by itself.
const REACH: f32 = 56.0;
const ROOM: f32 = 0.9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    /// Part of the way to another one.
    pub fn towards(&self, to: &Rect, share: f32) -> Rect {
        let f = |a: i32, b: i32| a + ((b - a) as f32 * share).round() as i32;
        Rect { x: f(self.x, to.x), y: f(self.y, to.y), w: f(self.w, to.w), h: f(self.h, to.h) }
    }
}

/// One screen: what is free of the taskbar, and how many pixels make a unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub free: Rect,
    pub scale: f32,
}

/// Kept for each screen. How large is the side of a square with as much picture, so a video of another shape is neither tiny nor huge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub size: f32,
    pub right: bool,
    pub bottom: bool,
    /// From that corner.
    pub x: f32,
    pub y: f32,
}
impl Default for Kept {
    fn default() -> Self {
        Kept { size: 360.0, right: true, bottom: true, x: MARGIN, y: MARGIN }
    }
}

/// The least and the most width for this shape. The browser itself allows nothing below 162 pixels.
fn widths(ratio: f32, s: &Screen) -> (f32, f32) {
    let least = (240.0 * ratio.min(1.0).max(0.7) * s.scale).max(170.0);
    let most = (s.free.w as f32 * ROOM).min(s.free.h as f32 * ROOM * ratio);
    (least.min(most), most)
}
fn shaped(w: f32, ratio: f32) -> (i32, i32) {
    (w.round() as i32, (w / ratio).round() as i32)
}

/// Where a video of this shape goes.
pub fn put(k: &Kept, ratio: f32, s: &Screen) -> Rect {
    let (least, most) = widths(ratio, s);
    let (w, h) = shaped((k.size * ratio.sqrt() * s.scale).clamp(least, most), ratio);
    let (x, y) = ((k.x * s.scale).round() as i32, (k.y * s.scale).round() as i32);
    inside(Rect { x: if k.right { s.free.right() - w - x } else { s.free.x + x }, y: if k.bottom { s.free.bottom() - h - y } else { s.free.y + y }, w, h }, s)
}
/// Nothing hangs over the edge, or it could not be reached any more.
pub fn inside(r: Rect, s: &Screen) -> Rect {
    let f = &s.free;
    Rect { x: r.x.min(f.right() - r.w).max(f.x), y: r.y.min(f.bottom() - r.h).max(f.y), ..r }
}
/// What to remember of it.
pub fn keep(r: &Rect, s: &Screen) -> Kept {
    let (f, k) = (&s.free, s.scale);
    let (left, right, top, bottom) = (r.x - f.x, f.right() - r.right(), r.y - f.y, f.bottom() - r.bottom());
    Kept { size: ((r.w as f32 * r.h as f32).sqrt()) / k, right: right <= left, bottom: bottom <= top, x: left.min(right) as f32 / k, y: top.min(bottom) as f32 / k }
}
/// Where it comes to rest after it was let go: in the corner if that is near, else where it is.
pub fn settle(r: Rect, s: &Screen) -> Rect {
    let r = inside(r, s);
    let k = keep(&r, s);
    if k.x.max(k.y) > MARGIN + REACH {
        return r;
    }
    let (m, f) = ((MARGIN * s.scale).round() as i32, &s.free);
    Rect { x: if k.right { f.right() - r.w - m } else { f.x + m }, y: if k.bottom { f.bottom() - r.h - m } else { f.y + m }, ..r }
}

/// Which edges are pulled: "n", "se" and so on. The others stay, and so does the shape.
pub fn pull(from: Rect, way: &str, by: (i32, i32), ratio: f32, s: &Screen) -> Rect {
    let has = |c| way.contains(c);
    let along = |more: bool, less: bool, d: i32| {
        if more {
            d as f32
        } else if less {
            -d as f32
        } else {
            0.0
        }
    };
    let (dx, dy) = (along(has('e'), has('w'), by.0), along(has('s'), has('n'), by.1));
    let wider = match (has('e') || has('w'), has('s') || has('n')) {
        // The part of the way that goes along the diagonal.
        (true, true) => (dx * ratio + dy) / (ratio * ratio + 1.0) * ratio,
        (true, false) => dx,
        _ => dy * ratio,
    };
    let (least, most) = widths(ratio, s);
    let (w, h) = shaped((from.w as f32 + wider).clamp(least, most), ratio);
    Rect { x: if has('w') { from.right() - w } else { from.x }, y: if has('n') { from.bottom() - h } else { from.y }, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WIDE: f32 = 16.0 / 9.0;

    fn screen(scale: f32) -> Screen {
        Screen { name: "one".into(), free: Rect { x: -1000, y: 40, w: 2560, h: 1400 }, scale }
    }
    fn near(r: &Rect, ratio: f32) -> bool {
        (r.w as f32 / r.h as f32 - ratio).abs() < 0.02
    }

    #[test]
    fn it_comes_back_to_where_it_was_on_each_screen() {
        for scale in [1.0, 1.5] {
            let s = screen(scale);
            let first = put(&Kept::default(), WIDE, &s);
            assert_eq!((first.w, s.free.right() - first.right(), s.free.bottom() - first.bottom()), ((480.0 * scale) as i32, (16.0 * scale) as i32, (16.0 * scale) as i32));
            for r in [first, Rect { x: -900, y: 300, w: 640, h: 360 }] {
                let again = put(&keep(&r, &s), WIDE, &s);
                assert!((again.x - r.x).abs() < 2 && (again.y - r.y).abs() < 2 && (again.w - r.w).abs() < 2, "{r:?} {again:?}");
            }
            // Of an upright video there is as much to see, in the same corner.
            let tall = put(&Kept::default(), 9.0 / 16.0, &s);
            assert!(near(&tall, 9.0 / 16.0) && tall.right() == first.right() && (tall.w * tall.h - first.w * first.h).abs() < 2000 * scale as i32);
        }
        let lost = put(&Kept { size: 9000.0, right: false, bottom: false, x: 9000.0, y: -50.0 }, WIDE, &screen(1.0));
        assert_eq!(lost, inside(lost, &screen(1.0)));
    }
    #[test]
    fn pulling_an_edge_keeps_the_shape_and_the_other_side() {
        let (s, r) = (screen(1.0), Rect { x: 100, y: 200, w: 480, h: 270 });
        for (way, by) in [("e", (90, 5)), ("w", (-90, 5)), ("n", (0, -60)), ("s", (0, 60)), ("se", (80, 45)), ("nw", (-80, -45)), ("ne", (80, -45)), ("sw", (-80, 45))] {
            let p = pull(r, way, by, WIDE, &s);
            assert!(near(&p, WIDE) && p.w > r.w, "{way} {p:?}");
            assert_eq!((way.contains('w') && p.right() != r.right(), way.contains('n') && p.bottom() != r.bottom()), (false, false), "{way}");
            assert!((way.contains('w') || p.x == r.x) && (way.contains('n') || p.y == r.y), "{way}");
        }
        assert_eq!(pull(r, "se", (80, 45), WIDE, &s).w, 560, "a corner follows the pointer");
        assert_eq!(pull(r, "e", (-9000, 0), WIDE, &s).w, 240);
        assert!(pull(r, "e", (9000, 0), WIDE, &s).h <= 1260);
    }
    #[test]
    fn it_snaps_only_near_a_corner() {
        let s = screen(1.0);
        let at = |x, y| settle(Rect { x, y, w: 480, h: 270 }, &s);
        assert_eq!((at(-960, 80).x, at(-960, 80).y), (-984, 56));
        assert_eq!((at(-960, 500).x, at(-960, 500).y), (-960, 500), "an edge alone does not pull");
        assert_eq!((at(5000, 5000).x, at(5000, 5000).y), (1560 - 480 - 16, 1440 - 270 - 16));
    }
}
