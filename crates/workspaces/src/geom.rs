//! Screens and places, in pixels. Everything here is sums, so all of it can be tested.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    pub fn middle(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    /// How much of it lies in the other, in square pixels.
    pub fn shared(&self, o: &Area) -> i64 {
        let w = (self.right().min(o.right()) - self.x.max(o.x)).max(0) as i64;
        let h = (self.bottom().min(o.bottom()) - self.y.max(o.y)).max(0) as i64;
        w * h
    }
    pub fn within(&self, o: &Area) -> bool {
        self.x >= o.x && self.y >= o.y && self.right() <= o.right() && self.bottom() <= o.bottom()
    }
    pub fn near(&self, o: &Area, by: i32) -> bool {
        let d = |a: i32, b: i32| (a - b).abs() <= by;
        d(self.x, o.x) && d(self.y, o.y) && d(self.w, o.w) && d(self.h, o.h)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Tells this very screen from others, also when it is plugged in elsewhere. A number made from its name, not the name.
    pub key: u64,
    pub area: Area,
    /// Without the bar.
    pub work: Area,
    /// In percent.
    pub scale: u32,
    pub main: bool,
}

/// The screen that most of it lies on, or the nearest one.
pub fn screen_of(r: &Area, screens: &[Screen]) -> usize {
    let far = |s: &Screen| {
        let ((x, y), (a, b)) = (r.middle(), s.area.middle());
        ((x - a) as i64).pow(2) + ((y - b) as i64).pow(2)
    };
    (0..screens.len()).max_by_key(|i| (screens[*i].area.shared(r), -far(&screens[*i]))).unwrap_or(0)
}

/// For each screen of then the one of now that stands in for it: the same one, or else the one that is most like it in place and size,
/// or else the main one.
pub fn pair(then: &[Screen], now: &[Screen]) -> Vec<usize> {
    let mut out = vec![None; then.len()];
    let mut free: Vec<usize> = (0..now.len()).collect();
    for (i, t) in then.iter().enumerate() {
        if let Some(p) = free.iter().position(|j| now[*j].key == t.key) {
            out[i] = Some(free.remove(p));
        }
    }
    let home = |all: &[Screen]| all.iter().find(|s| s.main).map_or((0, 0), |s| (s.area.x, s.area.y));
    let (a, b) = (home(then), home(now));
    // How far apart their middles are, seen from the main screen, and how different their sizes.
    let unlike = |t: &Screen, n: &Screen| {
        let ((x, y), (u, v)) = (t.area.middle(), n.area.middle());
        let d = |a: i32, b: i32| (a - b).unsigned_abs() as u64;
        d(x - a.0, u - b.0) + d(y - a.1, v - b.1) + d(t.area.w, n.area.w) + d(t.area.h, n.area.h)
    };
    loop {
        let open = (0..then.len()).filter(|i| out[*i].is_none());
        let best = open.flat_map(|i| free.iter().map(move |j| (i, *j))).min_by_key(|(i, j)| (unlike(&then[*i], &now[*j]), *i, *j));
        let Some((i, j)) = best else { break };
        out[i] = Some(j);
        free.retain(|f| *f != j);
    }
    let main = now.iter().position(|s| s.main).unwrap_or(0);
    out.into_iter().map(|o| o.unwrap_or(main)).collect()
}

/// All screens lie as they did, so every place is good as it was, even one that hangs over an edge.
pub fn same(then: &[Screen], now: &[Screen]) -> bool {
    then.len() == now.len() && then.iter().all(|t| now.iter().any(|n| (n.area, n.work, n.scale) == (t.area, t.work, t.scale)))
}

const LEAST: (i32, i32) = (240, 160);

/// The same part of another screen: a left half stays a left half. Nothing of it lies outside.
pub fn moved(r: &Area, from: &Screen, to: &Screen) -> Area {
    let (f, t) = (from.work, to.work);
    let new = if (f.w, f.h, from.scale) == (t.w, t.h, to.scale) {
        area(r.x - f.x + t.x, r.y - f.y + t.y, r.w, r.h)
    } else {
        let k = |v: i32, a: i32, all: i32, b: i32, room: i32| b + ((v - a) as f64 / all.max(1) as f64 * room as f64).round() as i32;
        let (x, y) = (k(r.x, f.x, f.w, t.x, t.w), k(r.y, f.y, f.h, t.y, t.h));
        area(x, y, k(r.right(), f.x, f.w, t.x, t.w) - x, k(r.bottom(), f.y, f.h, t.y, t.h) - y)
    };
    let (w, h) = (new.w.max(LEAST.0).min(t.w), new.h.max(LEAST.1).min(t.h));
    area(new.x.clamp(t.x, t.right() - w), new.y.clamp(t.y, t.bottom() - h), w, h)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn screen(key: u64, x: i32, y: i32, w: i32, h: i32, main: bool) -> Screen {
        Screen { key, area: area(x, y, w, h), work: area(x, y + 40, w, h - 40), scale: 100, main }
    }
    /// The middle one is the main one.
    pub fn three() -> Vec<Screen> {
        vec![screen(1, -1920, 0, 1920, 1080, false), screen(2, 0, 0, 2560, 1440, true), screen(3, 2560, 0, 1920, 1080, false)]
    }

    #[test]
    fn every_screen_finds_its_like() {
        let then = three();
        assert_eq!(pair(&then, &then), [0, 1, 2]);
        // Plugged in the other way round: a screen is known by itself, not by its place.
        let mut turned = three();
        (turned[0].key, turned[2].key) = (3, 1);
        assert_eq!(pair(&then, &turned), [2, 1, 0]);
        // All of them new, as in another office.
        let mut other = three();
        other.iter_mut().for_each(|s| s.key += 10);
        other.reverse();
        assert_eq!(pair(&then, &other), [2, 1, 0], "left stays left");
        // The left one is gone: its windows go to the main one, not on top of those on the right.
        assert_eq!(pair(&then, &then[1..]), [0, 0, 1]);
        assert_eq!(pair(&then, &[screen(9, 0, 0, 1280, 800, true)]), [0, 0, 0]);
        assert_eq!(pair(&then[1..2], &then), [1]);
    }
    #[test]
    fn a_half_stays_a_half_and_nothing_lies_outside() {
        let (big, small) = (screen(1, 0, 0, 2560, 1440, true), screen(2, 100, 200, 1280, 760, true));
        let half = area(0, 40, 1280, 1400);
        assert_eq!(moved(&half, &big, &small), area(100, 240, 640, 720));
        assert_eq!(moved(&area(1280, 740, 1280, 700), &big, &small), area(740, 600, 640, 360));
        // From one of the same size it keeps every pixel, but comes in from the edge.
        let beside = screen(3, 2560, 0, 2560, 1440, false);
        assert_eq!(moved(&area(100, 100, 801, 603), &big, &beside), area(2660, 100, 801, 603));
        assert_eq!(moved(&area(-300, 1300, 801, 603), &big, &beside), area(2560, 837, 801, 603));
        for r in [area(-5000, -5000, 10, 10), area(9000, 9000, 9000, 9000), area(0, 0, 0, 0)] {
            assert!(moved(&r, &big, &small).within(&small.work), "{r:?}");
        }
        assert!(moved(&half, &big, &small).w >= LEAST.0);
    }
    #[test]
    fn a_window_belongs_to_the_screen_with_most_of_it() {
        let s = three();
        assert_eq!([area(-100, 0, 300, 300), area(-250, 0, 300, 300), area(9000, 0, 10, 10)].map(|r| screen_of(&r, &s)), [1, 0, 2]);
        assert!(same(&s, &three()) && !same(&s, &s[1..]));
    }
}
