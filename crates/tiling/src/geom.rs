//! Places on the desktop, in pixels.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
pub const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    /// How far a point is outside, squared.
    pub fn away(&self, (x, y): (i32, i32)) -> i64 {
        let d = |v: i32, from: i32, to: i32| i64::from((from - v).max(v - to + 1).max(0));
        d(x, self.x, self.right()).pow(2) + d(y, self.y, self.bottom()).pow(2)
    }
    pub fn has(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inset(&self, d: i32) -> Rect {
        rect(self.x + d, self.y + d, (self.w - 2 * d).max(0), (self.h - 2 * d).max(0))
    }
    pub fn covers(&self, o: &Rect) -> bool {
        self.x <= o.x && self.y <= o.y && self.right() >= o.right() && self.bottom() >= o.bottom()
    }
    /// How much of two spans lies over each other. Below zero it is how far they are apart.
    fn over(a: (i32, i32), b: (i32, i32)) -> i32 {
        a.1.min(b.1) - a.0.max(b.0)
    }
    /// The part of it that another one lies over, in pixels.
    pub fn common(&self, o: &Rect) -> i64 {
        let of = |a, b| i64::from(Rect::over(a, b).max(0));
        of((self.x, self.right()), (o.x, o.right())) * of((self.y, self.bottom()), (o.y, o.bottom()))
    }
    /// Whether two others on one side of this one, the first of which is its neighbour, are both right beside it.
    pub fn as_near(&self, a: &Rect, b: &Rect, way: Way) -> bool {
        let (d, common) = match way {
            Way::Left => (a.right() - b.right(), Rect::over((self.y, self.bottom()), (b.y, b.bottom()))),
            Way::Right => (a.x - b.x, Rect::over((self.y, self.bottom()), (b.y, b.bottom()))),
            Way::Up => (a.bottom() - b.bottom(), Rect::over((self.x, self.right()), (b.x, b.right()))),
            Way::Down => (a.y - b.y, Rect::over((self.x, self.right()), (b.x, b.right()))),
        };
        d.abs() <= 2 && common > 0
    }
    /// Whether the person could still get hold of its title.
    pub fn reachable(&self, work: &Rect) -> bool {
        Rect::over((self.x, self.right()), (work.x, work.right())) >= self.w.min(100) && self.y >= work.y - 12 && self.y <= work.bottom() - 40
    }
    /// The same size, or as much of it as there is room for, in the middle.
    pub fn centred(&self, work: &Rect) -> Rect {
        let (w, h) = (self.w.min(work.w), self.h.min(work.h));
        rect(work.x + (work.w - w) / 2, work.y + (work.h - h) / 2, w, h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}
impl Way {
    pub fn read(s: &str) -> Option<Way> {
        Some(match s {
            "left" => Way::Left,
            "right" => Way::Right,
            "up" => Way::Up,
            "down" => Way::Down,
            _ => return None,
        })
    }
}

/// The nearest one on that side. One that lies beside goes before one that is only further over there; of several, the one with the
/// longest common edge, and then the first.
pub fn neighbour<T: Copy>(from: Rect, others: &[(T, Rect)], way: Way) -> Option<T> {
    let c = from.centre();
    others
        .iter()
        .enumerate()
        .filter_map(|(i, (id, r))| {
            let o = r.centre();
            // From the middle, because windows may lie a little over each other.
            let (there, gap, common) = match way {
                Way::Left => (o.0 < c.0 && r.x < from.x, from.x - r.right(), Rect::over((from.y, from.bottom()), (r.y, r.bottom()))),
                Way::Right => (o.0 > c.0 && r.right() > from.right(), r.x - from.right(), Rect::over((from.y, from.bottom()), (r.y, r.bottom()))),
                Way::Up => (o.1 < c.1 && r.y < from.y, from.y - r.bottom(), Rect::over((from.x, from.right()), (r.x, r.right()))),
                Way::Down => (o.1 > c.1 && r.bottom() > from.bottom(), r.y - from.bottom(), Rect::over((from.x, from.right()), (r.x, r.right()))),
            };
            // Somewhere else entirely, such as above when the way is left.
            (there && (common > 0 || gap >= 0)).then_some(((common <= 0, gap.max(0), -common, i), *id))
        })
        .min_by_key(|(k, _)| *k)
        .map(|(_, id)| id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Moved,
    /// How far the left, top, right and bottom edge went.
    Sized([i32; 4]),
}
/// What the person did with a window. Where the pointer let go matters, because Windows itself may change the size of a window that is
/// thrown at the edge of a screen.
pub fn gesture(was: Rect, now: Rect, pointer: (i32, i32), scale: f32) -> Gesture {
    let by = [now.x - was.x, now.y - was.y, now.right() - was.right(), now.bottom() - was.bottom()];
    let far = by.map(|d| d.abs() > 2);
    let sized = (now.w - was.w).abs() > 2 || (now.h - was.h).abs() > 2;
    let near = (40.0 * scale) as i32;
    let at = [(now.x - pointer.0).abs(), (now.y - pointer.1).abs(), (now.right() - pointer.0).abs(), (now.bottom() - pointer.1).abs()];
    let held = (0..4).any(|i| far[i] && at[i] <= near);
    if !sized || (far[0] && far[2]) || (far[1] && far[3]) || !held {
        return Gesture::Moved;
    }
    Gesture::Sized(std::array::from_fn(|i| if far[i] { by[i] } else { 0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_what_one_sees_beside() {
        // Main on the left, two on the right, and another screen further on.
        let all = [('a', rect(0, 0, 100, 100)), ('b', rect(110, 0, 50, 40)), ('c', rect(110, 50, 50, 50)), ('d', rect(200, 0, 100, 300))];
        let of = |c: char, way| neighbour(all.iter().find(|a| a.0 == c).unwrap().1, &all.iter().copied().filter(|a| a.0 != c).collect::<Vec<_>>(), way);
        assert_eq!(of('a', Way::Right), Some('c'), "the longer common edge");
        assert_eq!((of('b', Way::Left), of('c', Way::Left), of('b', Way::Down), of('c', Way::Up)), (Some('a'), Some('a'), Some('c'), Some('b')));
        assert_eq!((of('c', Way::Right), of('d', Way::Left)), (Some('d'), Some('c')));
        assert_eq!((of('a', Way::Left), of('a', Way::Up), of('d', Way::Right)), (None, None, None));
    }
    #[test]
    fn moving_and_sizing_are_told_apart() {
        let r = rect(100, 100, 400, 300);
        assert_eq!(gesture(r, rect(150, 120, 400, 300), (200, 125), 1.0), Gesture::Moved);
        assert_eq!(gesture(r, rect(100, 100, 460, 300), (561, 200), 1.0), Gesture::Sized([0, 0, 60, 0]));
        assert_eq!(gesture(r, rect(70, 60, 430, 340), (69, 59), 1.0), Gesture::Sized([-30, -40, 0, 0]), "a corner");
        // Thrown at the left edge: Windows makes it half as wide as the screen, and its left edge may even stay.
        assert_eq!(gesture(rect(8, 8, 400, 1000), rect(0, 0, 960, 1040), (0, 500), 1.0), Gesture::Moved);
        assert_eq!(gesture(rect(0, 0, 400, 1040), rect(0, 0, 960, 1040), (0, 500), 1.0), Gesture::Moved);
        // To a screen with another scale it changes its size on the way.
        assert_eq!(gesture(r, rect(2000, 100, 600, 450), (2300, 110), 1.5), Gesture::Moved);
    }
    #[test]
    fn nothing_goes_back_to_where_nobody_can_reach_it() {
        let work = rect(0, 0, 1000, 800);
        assert!(rect(-300, 0, 500, 300).reachable(&work) && !rect(-450, 0, 500, 300).reachable(&work));
        assert!(!rect(0, -40, 500, 300).reachable(&work) && !rect(0, 790, 500, 300).reachable(&work) && rect(-8, -8, 1016, 816).reachable(&work));
        assert_eq!(rect(5000, 0, 1400, 300).centred(&work), rect(0, 250, 1000, 300));
    }
}
