//! A saved picture to draw on. It lies on an empty screen as if that had been frozen with it, so all the tools are the same. What is
//! too large for the screen is shown smaller, but every place still counts pixels of the picture, and so nothing is lost in the copy.
use crate::front::Front;
use crate::geom::*;
use crate::session::{Measure, Session};
use crate::shots::{Picture, Shot, Shots};
use mantel_kit::compose::Gfx;
use mantel_kit::Tokens;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::E_INVALIDARG;
use windows_numerics::Vector3;

/// What is kept free around it, in units of the screen: the size stands above, the tools and their options below.
const SIDE: f32 = 32.0;
const TOP: f32 = 44.0;
const BOTTOM: f32 = 138.0;
/// No surface can be larger.
pub const MOST: u32 = 16_384;

/// How the pixels of a picture lie on a real screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub screen: Screen,
    /// Pixels of the screen for one of the picture, 1 at most.
    pub k: f32,
}
impl View {
    pub fn inside(&self, x: i32, y: i32) -> (i32, i32) {
        let one = |v: i32, from: i32| ((v - from) as f32 / self.k).floor() as i32;
        (one(x, self.screen.area.x), one(y, self.screen.area.y))
    }
    /// The middle of a pixel of the picture on the desktop.
    pub fn outside(&self, x: i32, y: i32) -> (i32, i32) {
        let one = |v: i32, from: i32| from + ((v as f32 + 0.5) * self.k) as i32;
        (one(x, self.screen.area.x), one(y, self.screen.area.y))
    }
    /// The screen in pixels of the picture. Seen through the view, bars and lines are as large on it as ever.
    pub fn screen(&self) -> Screen {
        let one = |v: i32| (v as f32 / self.k).ceil() as i32;
        Screen { area: area(0, 0, one(self.screen.area.w), one(self.screen.area.h)), scale: self.screen.scale / self.k }
    }
}

/// Where a picture of this size goes, in the pixels of the view.
pub fn place(screen: Screen, w: u32, h: u32) -> (View, Area) {
    let (left, top, bottom) = (SIDE * screen.scale, TOP * screen.scale, BOTTOM * screen.scale);
    let room = |all: i32, less: f32| (all as f32 - less).max(all as f32 / 3.0);
    let (rw, rh) = (room(screen.area.w, 2.0 * left), room(screen.area.h, top + bottom));
    let k = (rw / w as f32).min(rh / h as f32).min(1.0);
    let view = View { screen, k };
    let all = view.screen().area;
    let y = (top.min(screen.area.h as f32 / 3.0) + (rh - h as f32 * k) / 2.0) / k;
    (view, area((all.w - w as i32) / 2, y as i32, w as i32, h as i32))
}

/// All of it is chosen, and nothing beside it can be. `pointer` is on the desktop.
pub fn session(p: Picture, screen: Screen, measure: Measure, pointer: (i32, i32)) -> Result<(Session, View)> {
    if p.w > MOST || p.h > MOST {
        return Err(Error::new(E_INVALIDARG, "It is too large to draw on."));
    }
    let (view, at) = place(screen, p.w, p.h);
    let on = view.screen();
    let shots = Shots::new(vec![Shot { screen: Screen { area: at, scale: on.scale }, bgra: opaque(p.bgra) }]);
    Ok((Session::upon(shots, on, measure, view.inside(pointer.0, pointer.1)), view))
}
pub fn front(gfx: &Rc<Gfx>, p: Picture, screen: Screen, pointer: (i32, i32), tokens: Tokens, glass: bool) -> Result<(Front, View)> {
    let (session, view) = session(p, screen, crate::overlay::measure(gfx), pointer)?;
    let front = Front::new(gfx, session, tokens, glass)?;
    front.scenes[0].root.SetScale(Vector3 { X: view.k, Y: view.k, Z: 1.0 })?;
    Ok((front, view))
}

/// What can be seen through becomes white, as on paper.
fn opaque(mut bgra: Vec<u8>) -> Vec<u8> {
    for c in bgra.chunks_exact_mut(4).filter(|c| c[3] < 255) {
        let a = c[3] as u32;
        (0..3).for_each(|i| c[i] = ((c[i] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        c[3] = 255;
    }
    bgra
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Out, Tool};
    use mantel_kit::{Key, Mods};

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };

    #[test]
    fn a_picture_to_draw_on_fits_the_screen_and_keeps_its_pixels() {
        let screen = Screen { area: area(-1920, 100, 1920, 1080), scale: 1.5 };
        for (w, h) in [(40, 30), (1920, 1080), (5000, 900), (800, 12_000)] {
            let (v, a) = place(screen, w, h);
            assert_eq!((a.w, a.h), (w as i32, h as i32));
            assert_eq!(a.common(v.screen().area), Some(a), "all of it is on the screen");
            assert!(v.k <= 1.0 && (w > 40 || v.k == 1.0), "nothing is made larger");
            // The tools fit below it.
            assert!((v.screen().area.bottom() - a.bottom()) as f32 * v.k >= BOTTOM * 1.5 - 3.0, "{w} x {h}");
            let (x, y) = v.outside(a.x + 20, a.y + 20);
            let (bx, by) = v.inside(x, y);
            assert!((bx - a.x - 20).abs() as f32 <= 1.0 / v.k + 1.0 && (by - a.y - 20).abs() as f32 <= 1.0 / v.k + 1.0);
        }
    }
    #[test]
    fn drawing_on_a_picture_gives_all_of_its_pixels_and_no_more() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let p = Picture { w: 3000, h: 40, bgra: (0..3000 * 40u32).flat_map(|i| [i as u8, (i >> 8) as u8, 9, 255]).collect() };
        let screen = Screen { area: area(0, 0, 1280, 800), scale: 1.0 };
        let (mut s, _) = session(p.clone(), screen, crate::overlay::measure(&gfx), (600, 400)).unwrap();
        let all = s.lit().unwrap();
        let done = |s: &Session| s.shots.finish(&gfx, s.lit().unwrap(), s.marks()).unwrap();
        assert_eq!(done(&s), p, "nothing drawn: the same picture");
        s.tool = Tool::Line;
        s.down(all.x + 100, all.y + 20, NONE);
        s.up(all.x + 900, all.y + 20, NONE);
        let drawn = done(&s);
        assert_eq!((drawn.w, drawn.h), (3000, 40));
        assert_ne!(drawn, p);
        // An area pulled beyond the picture ends with it.
        s.tool = Tool::Crop;
        s.down(all.x + 2000, all.y - 300, NONE);
        s.up(all.right() + 500, all.bottom() + 300, NONE);
        assert_eq!(s.lit(), Some(area(all.x + 2000, all.y, 1000, 40)));
        assert_eq!(s.key(Key::Escape, NONE), Some(Out::Discard));
        assert!(session(Picture { w: MOST + 1, h: 1, bgra: vec![0; (MOST as usize + 1) * 4] }, screen, crate::overlay::measure(&gfx), (0, 0)).is_err());
    }
    #[test]
    fn what_can_be_seen_through_becomes_white() {
        assert_eq!(opaque(vec![0, 0, 0, 0, 10, 20, 30, 255, 0, 0, 255, 51]), [255, 255, 255, 255, 10, 20, 30, 255, 204, 204, 255, 255]);
    }
}
