//! The edge that a hidden bar comes from, where another screen begins right behind it. The pointer does not stop
//! there, as it does at the end of the desktop: it goes on, and may not be on a single one of the last pixels on its way.

/// A screen on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: isize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brink {
    of: Place,
    bottom: bool,
}
impl Brink {
    /// Only if some part of the edge has a screen behind it.
    pub fn of(me: Place, all: &[Place], bottom: bool) -> Option<Brink> {
        let behind = |o: &Place| {
            let meets = if bottom { o.y == me.y + me.h } else { o.y + o.h == me.y };
            meets && o.x < me.x + me.w && o.x + o.w > me.x
        };
        all.iter().any(behind).then_some(Brink { of: me, bottom })
    }
    pub fn screen(&self) -> isize {
        self.of.id
    }
    /// Whether the pointer is behind the edge, and not beside the screen.
    pub fn beyond(&self, (x, y): (i32, i32)) -> bool {
        let s = &self.of;
        x >= s.x && x < s.x + s.w && if self.bottom { y >= s.y + s.h } else { y < s.y }
    }
    /// Where the pointer left the screen over this edge, on its way from `a` to `b`.
    pub fn crossed(&self, a: (i32, i32), b: (i32, i32)) -> Option<i32> {
        let s = &self.of;
        let inside = a.0 >= s.x && a.0 < s.x + s.w && a.1 >= s.y && a.1 < s.y + s.h;
        let out = if self.bottom { b.1 >= s.y + s.h } else { b.1 < s.y };
        // A hand does not get that far from one look to the next. A program has put the pointer elsewhere.
        if !inside || !out || (b.0 - a.0).abs().max((b.1 - a.1).abs()) > s.h / 2 {
            return None;
        }
        let line = if self.bottom { s.y + s.h } else { s.y };
        let x = a.0 + ((b.0 - a.0) as i64 * (line - a.1) as i64 / (b.1 - a.1) as i64) as i32;
        (x >= s.x && x < s.x + s.w).then_some(x)
    }
}

/// Follows the pointer over all of them.
#[derive(Default)]
pub struct Follow {
    brinks: Vec<Brink>,
    last: Option<(i32, i32)>,
}
impl Follow {
    pub fn over(brinks: Vec<Brink>) -> Follow {
        Follow { brinks, last: None }
    }
    /// The pointer is here now: the screen whose edge it went over, and where. `held`: a button is down, so something
    /// is being taken to the other screen.
    pub fn at(&mut self, p: (i32, i32), held: bool) -> Option<(isize, i32)> {
        let a = self.last.replace(p)?;
        if held || a == p {
            return None;
        }
        self.brinks.iter().find_map(|b| Some((b.of.id, b.crossed(a, p)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ABOVE: Place = Place { id: 1, x: 0, y: 0, w: 2560, h: 1440 };
    const BELOW: Place = Place { id: 2, x: 320, y: 1440, w: 1920, h: 1080 };
    const BESIDE: Place = Place { id: 3, x: 2560, y: 200, w: 1920, h: 1080 };
    const ALL: [Place; 3] = [ABOVE, BELOW, BESIDE];

    #[test]
    fn only_an_edge_with_a_screen_behind_it_is_open() {
        let open = |p, bottom| Brink::of(p, &ALL, bottom).is_some();
        assert!(open(ABOVE, true) && open(BELOW, false), "one above the other");
        assert!(!open(ABOVE, false) && !open(BELOW, true), "the ends of the desktop");
        assert!(!open(BESIDE, true) && !open(BESIDE, false), "side by side");
        let corner = Place { id: 4, x: 2560, y: 1440, w: 800, h: 600 };
        assert!(Brink::of(ABOVE, &[ABOVE, corner], true).is_none(), "they only touch at a corner");
    }
    #[test]
    fn no_speed_gets_past_the_edge_unseen() {
        for step in [1, 3, 7, 24, 60, 150, 400] {
            for start in 0..step {
                let mut f = Follow::over(vec![Brink::of(ABOVE, &ALL, true).unwrap()]);
                let mut y = 1000 + start;
                let mut hits = vec![];
                while y < 1900 {
                    hits.extend(f.at((900, y), false));
                    y += step;
                }
                assert_eq!(hits, [(1, 900)], "{step} pixels at a time from {start}");
            }
        }
    }
    #[test]
    fn it_works_the_other_way_round_for_a_bar_at_the_top() {
        let mut f = Follow::over(vec![Brink::of(BELOW, &ALL, false).unwrap()]);
        assert_eq!([f.at((900, 1470), false), f.at((910, 1410), false)], [None, Some((2, 905))]);
        assert_eq!(f.at((910, 1470), false), None, "coming in is not calling");
    }
    #[test]
    fn what_is_not_a_hand_going_there_is_left_alone() {
        let b = Brink::of(ABOVE, &ALL, true).unwrap();
        let went = |a, z, held| {
            let mut f = Follow::over(vec![b]);
            f.at(a, held);
            f.at(z, held)
        };
        assert_eq!(went((900, 1430), (900, 1450), false), Some((1, 900)));
        assert_eq!(went((900, 1430), (900, 1450), true), None, "something is dragged there");
        assert_eq!(went((900, 1450), (900, 1430), false), None, "from below");
        assert_eq!(went((900, 300), (900, 1500), false), None, "put there by a program");
        assert_eq!(went((2550, 1300), (2650, 1450), false), None, "out at the side first");
        assert_eq!(went((900, 1430), (900, 1439), false), None, "still on it");
        assert_eq!(Follow::over(vec![b]).at((900, 1500), false), None, "nothing is known of before");
    }
    #[test]
    fn beyond_is_behind_the_edge_and_not_beside_it() {
        let b = Brink::of(ABOVE, &ALL, true).unwrap();
        assert!(b.beyond((900, 1440)) && !b.beyond((900, 1439)) && !b.beyond((3000, 1500)));
    }
}
