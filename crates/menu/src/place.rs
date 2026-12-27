//! Where menus go. Pixels of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}
fn within(v: i32, size: i32, from: i32, to: i32) -> i32 {
    v.min(to - size).max(from)
}

/// One that is larger than the screen scrolls.
fn fit((w, h): (i32, i32), work: Area) -> (i32, i32) {
    (w.min(work.w), h.min(work.h))
}

/// A menu at the pointer. It opens to the right and down, and to the other sides where there is no room.
pub fn at_point(size: (i32, i32), (x, y): (i32, i32), work: Area) -> Area {
    let (w, h) = fit(size, work);
    let left = if x + w > work.right() && x - w >= work.x { x - w } else { x };
    let top = if y + h > work.bottom() && y - h >= work.y { y - h } else { y };
    Area::new(within(left, w, work.x, work.right()), within(top, h, work.y, work.bottom()), w, h)
}
/// A menu that comes out of a line of another one, whose first line then lies beside that line. `over` is how far it laps over.
pub fn beside(size: (i32, i32), line: Area, parent: Area, work: Area, over: i32) -> Area {
    let (w, h) = fit(size, work);
    let (right, left) = (parent.right() - over, parent.x - w + over);
    let x = if right + w <= work.right() || left < work.x { right } else { left };
    Area::new(within(x, w, work.x, work.right()), within(line.y - over, h, work.y, work.bottom()), w, h)
}
/// Whether the pointer is on its way to `to`: it lies between where it was and the two near corners. Lines it crosses then do not count.
pub fn on_the_way(was: (i32, i32), now: (i32, i32), to: Area) -> bool {
    let near = if was.0 <= to.x { to.x } else { to.right() };
    let (far, gone) = ((near - was.0) as f32, (now.0 - was.0) as f32);
    if far == 0.0 || gone / far <= 0.0 || gone / far > 1.0 {
        return false;
    }
    let edge = |corner: i32| was.1 as f32 + (corner - was.1) as f32 * gone / far;
    (edge(to.y)..=edge(to.bottom())).contains(&(now.1 as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORK: Area = Area { x: -1920, y: 0, w: 1920, h: 1040 };

    #[test]
    fn a_menu_stays_on_the_screen_of_the_pointer() {
        let at = |x, y| at_point((300, 500), (x, y), WORK);
        assert_eq!(at(-1000, 100), Area::new(-1000, 100, 300, 500));
        assert_eq!(at(-100, 100).x, -400, "to the left of the pointer");
        assert_eq!(at(-1000, 900).y, 400, "above it");
        assert_eq!(at(-1000, 499).y, 499);
        let low = at_point((300, 700), (-1000, 600), WORK);
        assert_eq!(low.y, 340, "room neither above nor below");
        assert_eq!(at_point((300, 2000), (-1000, 600), WORK), Area::new(-1000, 0, 300, 1040), "no higher than the screen");
    }
    #[test]
    fn the_next_menu_lies_beside_its_line() {
        let parent = Area::new(-1000, 100, 300, 500);
        let line = Area::new(-994, 300, 288, 32);
        assert_eq!(beside((250, 400), line, parent, WORK, 4), Area::new(-704, 296, 250, 400));
        let parent = Area::new(-300, 100, 300, 500);
        assert_eq!(beside((250, 400), line, parent, WORK, 4).x, -546);
        assert_eq!(beside((250, 900), line, parent, WORK, 4).y, 140);
        assert_eq!(beside((250, 3000), line, parent, WORK, 4), Area::new(-546, 0, 250, 1040));
        let slim = Area::new(-400, 0, 400, 1040);
        assert_eq!(beside((300, 100), line, Area::new(-300, 0, 250, 300), slim, 4).x, -300, "no room on either side");
    }
    #[test]
    fn a_slanting_way_to_the_next_menu_counts() {
        let next = Area::new(300, 200, 250, 400);
        assert!(on_the_way((200, 216), (240, 260), next));
        assert!(!on_the_way((200, 216), (205, 260), next), "that is down");
        assert!(!on_the_way((200, 216), (190, 216), next), "that is away");
        assert!(!on_the_way((200, 216), (200, 230), next));
        let left = Area::new(-300, 200, 250, 400);
        assert!(on_the_way((100, 216), (50, 260), left));
    }
}
