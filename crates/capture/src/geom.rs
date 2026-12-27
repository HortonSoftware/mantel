//! Places on the desktop, in the pixels of the screens. The main screen begins at (0, 0); those to the left of it or above have
//! negative numbers. Nothing here is scaled, so one area can reach over two screens of different scale.
use mantel_kit::shapes::{rect, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
    Area { x, y, w, h }
}

impl Area {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn common(&self, o: Area) -> Option<Area> {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let a = area(x, y, self.right().min(o.right()) - x, self.bottom().min(o.bottom()) - y);
        (a.w > 0 && a.h > 0).then_some(a)
    }
    pub fn around(&self, o: Area) -> Area {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        area(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn grow(&self, by: i32) -> Area {
        area(self.x - by, self.y - by, self.w + 2 * by, self.h + 2 * by)
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Area {
        Area { x: self.x + dx, y: self.y + dy, ..*self }
    }
    /// Moved as little as needed to lie in `o`, and cut only if it is larger.
    pub fn within(&self, o: Area) -> Area {
        let (w, h) = (self.w.min(o.w), self.h.min(o.h));
        area(self.x.clamp(o.x, o.right() - w), self.y.clamp(o.y, o.bottom() - h), w, h)
    }
    pub fn rect(&self) -> Rect {
        rect(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }
    /// All pixels that `r` touches.
    pub fn touched(r: Rect) -> Area {
        let (x, y) = (r.x.floor() as i32, r.y.floor() as i32);
        area(x, y, r.right().ceil() as i32 - x, r.bottom().ceil() as i32 - y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub area: Area,
    /// Pixels per unit: 1.5 at 150 percent.
    pub scale: f32,
}

/// The screen at a point. Beside all of them it is the nearest one.
pub fn screen_at(screens: &[Screen], x: i32, y: i32) -> usize {
    let far = |a: Area| {
        let d = |v: i32, from: i32, to: i32| (from - v).max(v - (to - 1)).max(0) as i64;
        d(x, a.x, a.right()).pow(2) + d(y, a.y, a.bottom()).pow(2)
    };
    (0..screens.len()).min_by_key(|i| far(screens[*i].area)).unwrap_or(0)
}
/// The screen that has most of an area.
pub fn screen_of(screens: &[Screen], a: Area) -> usize {
    let share = |i: usize| screens[i].area.common(a).map_or(0, |c| c.w as i64 * c.h as i64);
    let best = (0..screens.len()).rev().max_by_key(|i| share(*i)).unwrap_or(0);
    if share(best) > 0 {
        best
    } else {
        screen_at(screens, a.x + a.w / 2, a.y + a.h / 2)
    }
}
/// The smallest area with all screens in it. Parts of it may be on none.
pub fn desktop(screens: &[Screen]) -> Area {
    screens.iter().map(|s| s.area).reduce(|a, b| a.around(b)).unwrap_or_default()
}
/// The window that is seen at a point. `windows` are in order, the front one first.
pub fn window_at(windows: &[Area], x: i32, y: i32) -> Option<Area> {
    windows.iter().find(|w| w.contains(x, y)).copied()
}

/// The edge of an area that is being pulled: -1, 0 or 1 to the left and right, to the top and bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grip(pub i8, pub i8);

pub const GRIPS: [Grip; 8] = [Grip(-1, -1), Grip(0, -1), Grip(1, -1), Grip(1, 0), Grip(1, 1), Grip(0, 1), Grip(-1, 1), Grip(-1, 0)];

impl Grip {
    /// Where its handle is drawn.
    pub fn at(self, a: Area) -> (f32, f32) {
        let along = |g: i8, from: i32, len: i32| from as f32 + len as f32 * (g + 1) as f32 / 2.0;
        (along(self.0, a.x, a.w), along(self.1, a.y, a.h))
    }
}
/// The grip at a point: anywhere along the edges, `reach` pixels to both sides, and corners reach a little further.
pub fn grip_at(a: Area, x: i32, y: i32, reach: i32) -> Option<Grip> {
    if !a.grow(reach).contains(x, y) {
        return None;
    }
    // In something small the edges leave the middle free, or it could not be moved any more.
    let side = |v: i32, from: i32, to: i32, by: i32| {
        let inside = by.min((to - from) / 4);
        if v < from + inside {
            -1
        } else if v >= to - inside {
            1
        } else {
            0
        }
    };
    let (gx, gy) = (side(x, a.x, a.right(), reach), side(y, a.y, a.bottom(), reach));
    let far = reach * 2;
    let grip = Grip(if gy != 0 { side(x, a.x, a.right(), far) } else { gx }, if gx != 0 { side(y, a.y, a.bottom(), far) } else { gy });
    (grip != Grip(0, 0)).then_some(grip)
}
/// `a` with the pulled edges on new lines. An edge pulled over the opposite one takes its place.
pub fn pull(a: Area, g: Grip, x: i32, y: i32) -> Area {
    let one = |g: i8, from: i32, to: i32, at: i32| {
        let (p, q) = match g {
            -1 => (at, to),
            1 => (from, at),
            _ => (from, to),
        };
        (p.min(q), p.max(q).max(p.min(q) + 1))
    };
    let ((l, r), (t, b)) = (one(g.0, a.x, a.right(), x), one(g.1, a.y, a.bottom(), y));
    area(l, t, r - l, b - t)
}

/// Where a new area began: a pixel, and the lines it stuck to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub at: (i32, i32),
    pub lines: (Option<i32>, Option<i32>),
}
/// From one pixel to another, both of them in it, however it is drawn.
pub fn span(from: Start, to: (i32, i32), lines: (Option<i32>, Option<i32>)) -> Area {
    let one = |a: i32, stuck: Option<i32>, b: i32, line: Option<i32>| {
        let (lo, hi) = if b >= a { (stuck.unwrap_or(a), line.unwrap_or(b + 1)) } else { (line.unwrap_or(b), stuck.unwrap_or(a + 1)) };
        (lo, hi.max(lo + 1))
    };
    let ((l, r), (t, b)) = (one(from.at.0, from.lines.0, to.0, lines.0), one(from.at.1, from.lines.1, to.1, lines.1));
    area(l, t, r - l, b - t)
}

/// The upright and the level edge that a point is close enough to: of a screen, or of a window where it is not covered.
pub fn snap(windows: &[Area], screens: &[Screen], x: i32, y: i32, reach: i32) -> (Option<i32>, Option<i32>) {
    let mut best = [(reach + 1, None), (reach + 1, None)];
    let mut offer = |axis: usize, line: i32, v: i32| {
        let far = (line - v).abs();
        if far < best[axis].0 {
            best[axis] = (far, Some(line));
        }
    };
    for (i, w) in windows.iter().enumerate() {
        let seen = |x: i32, y: i32| !windows[..i].iter().any(|o| o.contains(x, y));
        if y >= w.y - reach && y < w.bottom() + reach {
            let at = y.clamp(w.y, w.bottom() - 1);
            [(w.x, w.x), (w.right(), w.right() - 1)].into_iter().filter(|(_, inside)| seen(*inside, at)).for_each(|(line, _)| offer(0, line, x));
        }
        if x >= w.x - reach && x < w.right() + reach {
            let at = x.clamp(w.x, w.right() - 1);
            [(w.y, w.y), (w.bottom(), w.bottom() - 1)].into_iter().filter(|(_, inside)| seen(at, *inside)).for_each(|(line, _)| offer(1, line, y));
        }
    }
    for s in screens.iter().filter(|s| s.area.grow(reach).contains(x, y)) {
        [s.area.x, s.area.right()].into_iter().for_each(|l| offer(0, l, x));
        [s.area.y, s.area.bottom()].into_iter().for_each(|l| offer(1, l, y));
    }
    (best[0].1, best[1].1)
}

/// Where the tools go: under the area, else over it, else into its lower end. `block` is all that has to fit; `gap` is around it.
/// The second value says that the block begins at its lower end, because it lies over something.
pub fn beside(a: Area, block: (i32, i32), screen: Area, gap: i32) -> (Area, bool) {
    let (w, h) = block;
    let here = a.common(screen).unwrap_or(screen);
    let x = (here.x + (here.w - w) / 2).clamp(screen.x + gap, (screen.right() - gap - w).max(screen.x + gap));
    if here.bottom() + gap + h + gap <= screen.bottom() {
        (area(x, here.bottom() + gap, w, h), false)
    } else if here.y - gap - h - gap >= screen.y {
        (area(x, here.y - gap - h, w, h), true)
    } else {
        (area(x, here.bottom() - gap - h, w, h), true)
    }
}
/// Something small that keeps its distance from the pointer and stays on the screen.
pub fn near(x: i32, y: i32, size: (i32, i32), screen: Area, gap: i32) -> Area {
    let one = |v: i32, len: i32, from: i32, to: i32| if v + gap + len <= to { v + gap } else { (v - gap - len).max(from) };
    area(one(x, size.0, screen.x, screen.right()), one(y, size.1, screen.y, screen.bottom()), size.0, size.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A main screen at 100 percent, one at 150 to its left and a little higher, one at 200 below.
    fn three() -> Vec<Screen> {
        vec![Screen { area: area(0, 0, 1920, 1080), scale: 1.0 }, Screen { area: area(-2560, -200, 2560, 1440), scale: 1.5 }, Screen { area: area(0, 1080, 3840, 2160), scale: 2.0 }]
    }

    #[test]
    fn screens_are_found_by_points_and_by_the_larger_share() {
        let s = three();
        assert_eq!(desktop(&s), area(-2560, -200, 6400, 3440));
        assert_eq!([(0, 0), (-1, 0), (0, 1080), (1919, 1079)].map(|(x, y)| screen_at(&s, x, y)), [0, 1, 2, 0]);
        assert_eq!(screen_at(&s, 2500, 400), 0, "there is no screen, and the first is nearest");
        assert_eq!(screen_of(&s, area(-300, 100, 500, 100)), 1);
        assert_eq!(screen_of(&s, area(-200, 100, 500, 100)), 0);
        assert_eq!(screen_of(&s, area(-100, 100, 200, 100)), 0, "the same share: the first");
        assert_eq!(screen_of(&s, area(2200, 0, 100, 900)), 0, "on none: the nearest");
    }
    #[test]
    fn an_area_has_both_pixels_it_was_drawn_between() {
        let from = |x, y| Start { at: (x, y), lines: (None, None) };
        assert_eq!(span(from(10, 10), (10, 10), (None, None)), area(10, 10, 1, 1));
        assert_eq!(span(from(10, 10), (19, 14), (None, None)), area(10, 10, 10, 5));
        assert_eq!(span(from(19, 14), (10, 10), (None, None)), area(10, 10, 10, 5), "the same from the other end");
        assert_eq!(span(from(-50, 20), (49, 29), (None, None)), area(-50, 20, 100, 10), "over the edge between two screens");
        // Stuck to the right edge of a window at 100, drawn to the left: pixel 100 is not in it.
        let stuck = Start { at: (102, 0), lines: (Some(100), Some(0)) };
        assert_eq!(span(stuck, (40, 50), (Some(38), None)), area(38, 0, 62, 51));
    }
    #[test]
    fn edges_are_pulled_and_change_places() {
        let a = area(100, 100, 200, 100);
        assert_eq!(pull(a, Grip(1, 1), 350, 260), area(100, 100, 250, 160));
        assert_eq!(pull(a, Grip(-1, 0), 90, 999), area(90, 100, 210, 100));
        assert_eq!(pull(a, Grip(-1, 0), 340, 0), area(300, 100, 40, 100), "over the other edge");
        assert_eq!(pull(a, Grip(0, 1), 0, 100), area(100, 100, 200, 1), "never nothing");
    }
    #[test]
    fn grips_lie_along_the_edges() {
        let a = area(100, 100, 200, 100);
        let g = |x, y| grip_at(a, x, y, 6);
        assert_eq!(g(95, 150), Some(Grip(-1, 0)));
        assert_eq!(g(105, 150), Some(Grip(-1, 0)));
        assert_eq!(g(111, 102), Some(Grip(-1, -1)), "a corner reaches further along the edge");
        assert_eq!(g(200, 203), Some(Grip(0, 1)));
        assert_eq!(g(200, 150), None);
        assert_eq!(g(93, 150), None);
        assert_eq!(grip_at(area(0, 0, 8, 8), 4, 4, 6), None, "the middle of something small still moves it");
        assert_eq!(Grip(1, -1).at(a), (300.0, 100.0));
    }
    #[test]
    fn points_stick_to_edges_that_can_be_seen() {
        let s = three();
        // The second window lies behind the first, which covers its left edge from 200 to 400.
        let w = [area(300, 200, 400, 200), area(500, 100, 600, 600)];
        assert_eq!(snap(&w, &s, 304, 300, 8), (Some(300), None));
        assert_eq!(snap(&w, &s, 309, 300, 8), (None, None));
        assert_eq!(snap(&w, &s, 502, 300, 8), (None, None), "covered");
        assert_eq!(snap(&w, &s, 502, 500, 8), (Some(500), None));
        assert_eq!(snap(&w, &s, 1097, 703, 8), (Some(1100), Some(700)), "a corner");
        assert_eq!(snap(&w, &s, -3, 1076, 8), (Some(0), Some(1080)), "the edges of the screens");
        assert_eq!(window_at(&w, 600, 300), Some(w[0]));
        assert_eq!(window_at(&w, 800, 300), Some(w[1]));
    }
    #[test]
    fn tools_find_room_on_the_screen_of_the_area() {
        let screen = area(-2560, -200, 2560, 1440);
        let b = (600, 100);
        assert_eq!(beside(area(-2000, 0, 800, 400), b, screen, 10), (area(-1900, 410, 600, 100), false));
        assert_eq!(beside(area(-2000, 700, 800, 500), b, screen, 10), (area(-1900, 590, 600, 100), true), "no room below");
        assert_eq!(beside(screen, b, screen, 10).0, area(-1580, 1130, 600, 100), "none above either");
        assert_eq!(beside(area(-60, 0, 500, 100), b, screen, 10).0.x, -610, "half of it is on the next screen");
        assert_eq!(near(-5, 1230, (100, 100), screen, 20), area(-125, 1110, 100, 100));
    }
}
