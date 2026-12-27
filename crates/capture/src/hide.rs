//! Hiding a part of a picture for good.
//!
//! An ordinary blur can be calculated back, and fine squares can be compared with letters until they match. So both styles are made
//! from the same few numbers and from nothing else: one coarse colour for each cell of a grid, taken over the cell and its
//! neighbours. The file gets what can be drawn from those numbers. Whoever wants to be certain about something short, of which
//! there are only a few possibilities, still covers it with a filled shape or cuts it off.
use crate::geom::Area;
use crate::mark::Kind;
use crate::shots::Shots;
use mantel_kit::compose::Bitmap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Blur,
    Squares,
}

/// All that is left of the pixels: 32 steps for each colour of each cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    cell: i32,
    columns: i32,
    rows: i32,
    colors: Vec<[u8; 3]>,
}

/// Larger than the letters of ordinary text on any screen, and at least half as high as the largest letter that fits in: with its
/// neighbours a cell then covers more than a whole one. A letter is no higher than the area, nor than about twice its own width.
fn cell(a: Area, scale: f32) -> i32 {
    ((14.0 * scale).ceil() as i32).max((a.h.min(2 * a.w) + 1) / 2)
}

impl Grid {
    /// `pixels` are BGRA, as large as `a`.
    pub fn of(pixels: &[u8], a: Area, scale: f32) -> Grid {
        let cell = cell(a, scale);
        let (columns, rows) = ((a.w + cell - 1) / cell, (a.h + cell - 1) / cell);
        let at = |x: i32, y: i32| (y * columns + x) as usize;
        let mut sums = vec![[0u64; 4]; (columns * rows) as usize];
        for (y, row) in pixels.chunks_exact(a.w as usize * 4).enumerate() {
            for (x, p) in row.chunks_exact(4).enumerate() {
                let s = &mut sums[at(x as i32 / cell, y as i32 / cell)];
                (0..3).for_each(|i| s[i] += p[i] as u64);
                s[3] += 1;
            }
        }
        let mut colors = Vec::with_capacity(sums.len());
        for y in 0..rows {
            for x in 0..columns {
                let mut all = [0u64; 4];
                for v in (y - 1).max(0)..(y + 2).min(rows) {
                    for u in (x - 1).max(0)..(x + 2).min(columns) {
                        (0..4).for_each(|i| all[i] += sums[at(u, v)][i]);
                    }
                }
                colors.push([0, 1, 2].map(|i| {
                    let step = (all[i] * 31 + all[3] * 255 / 2) / (all[3] * 255).max(1);
                    (step * 255 / 31) as u8
                }));
            }
        }
        Grid { cell, columns, rows, colors }
    }
    fn color(&self, x: i32, y: i32) -> [f32; 3] {
        let i = y.clamp(0, self.rows - 1) * self.columns + x.clamp(0, self.columns - 1);
        self.colors[i as usize].map(f32::from)
    }
    /// What is shown instead. It knows nothing but the grid.
    pub fn paint(&self, w: i32, h: i32, style: Style) -> Vec<u8> {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        let k = self.cell as f32;
        for y in 0..h {
            for x in 0..w {
                let c = match style {
                    Style::Squares => self.color(x / self.cell, y / self.cell),
                    Style::Blur => {
                        let (u, v) = ((x as f32 + 0.5) / k - 0.5, (y as f32 + 0.5) / k - 0.5);
                        let (fu, fv) = (soft(u - u.floor()), soft(v - v.floor()));
                        let (i, j) = (u.floor() as i32, v.floor() as i32);
                        let (a, b, c, d) = (self.color(i, j), self.color(i + 1, j), self.color(i, j + 1), self.color(i + 1, j + 1));
                        [0, 1, 2].map(|n| (a[n] * (1.0 - fu) + b[n] * fu) * (1.0 - fv) + (c[n] * (1.0 - fu) + d[n] * fu) * fv)
                    }
                };
                out.extend(c.map(|v| v.round() as u8));
                out.push(255);
            }
        }
        out
    }
}
/// Without corners where two cells meet.
fn soft(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A mark that hides an area. The area is a whole number of pixels, so nothing shines through at its edge.
pub fn kind(shots: &Shots, area: Area, style: Style) -> Kind {
    // Of the largest screen it touches, wherever it was begun, because the letters there are the largest.
    let scale = shots.0.iter().filter(|s| s.screen.area.common(area).is_some()).map(|s| s.screen.scale).fold(1.0, f32::max);
    let grid = Grid::of(&shots.copy(area), area, scale);
    Kind::Hide { area, style, shown: Bitmap::new(area.w as u32, area.h as u32, grid.paint(area.w, area.h, style)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{area, Screen};
    use crate::mark::Mark;
    use crate::shots::Shot;
    use mantel_kit::compose::{Align, TextStyle};
    use mantel_kit::shapes::color::{rgb, Color};

    #[test]
    fn hidden_pixels_are_made_from_the_grid_alone() {
        let a = area(0, 0, 200, 60);
        // Fine black lines on white, and the same moved by one pixel: as different as two texts can be, with the same few colours left.
        let lines = |by: usize| (0..a.h as usize * a.w as usize).flat_map(|i| [if (i % a.w as usize + by).is_multiple_of(2) { 0 } else { 255 }; 4]).collect::<Vec<u8>>();
        let (one, two) = (Grid::of(&lines(0), a, 1.0), Grid::of(&lines(1), a, 1.0));
        assert_eq!(one, two);
        for style in [Style::Blur, Style::Squares] {
            let shown = one.paint(a.w, a.h, style);
            assert_eq!(shown.len(), 200 * 60 * 4);
            assert!(shown.chunks_exact(4).all(|p| (100..160).contains(&p[0]) && p[3] == 255), "{style:?}");
        }
        assert_eq!(one.colors.len(), 7 * 2, "fourteen colours are left of twelve thousand pixels");
    }
    #[test]
    fn large_digits_leave_no_shape_behind() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = mantel_kit::compose::Gfx::new().unwrap();
        for size in [48.0f32, 72.0, 110.0, 200.0] {
            let a = area(0, 0, (size * 4.4) as i32, (size * 1.3) as i32);
            let hidden = |text: &str, style| {
                let ink = TextStyle { size, weight: 400, align: Align::Center, color: rgb(0), wrap: false };
                let bgra = gfx
                    .offscreen(a.w as u32, a.h as u32, 1.0, |p| {
                        p.fill(a.rect(), 0.0, Color::WHITE);
                        p.text(text, a.rect(), ink);
                    })
                    .unwrap();
                let shots = Shots::new(vec![Shot { screen: Screen { area: a, scale: 1.0 }, bgra }]);
                let Kind::Hide { shown, .. } = kind(&shots, a, style) else { panic!() };
                shown.bgra.clone()
            };
            for style in [Style::Blur, Style::Squares] {
                let one = hidden("493 817", style);
                for other in ["493 811", "493 818", "193 817", "403 817"] {
                    let most = one.iter().zip(hidden(other, style)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                    // One of the 32 steps is eight.
                    assert!(most <= 24, "{style:?} at {size}: {other} differs by {most}");
                }
            }
        }
    }
    #[test]
    fn an_area_over_two_screens_gets_the_cells_of_the_larger_scale() {
        let shot = |x: i32, scale: f32| Shot { screen: Screen { area: area(x, 0, 200, 100), scale }, bgra: vec![255; 200 * 100 * 4] };
        // White on the left screen; on the right one stripes of 14 pixels, which only cells of 28 make even.
        let mut right = shot(200, 2.0);
        right.bgra.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % 200 / 14 % 2 == 0).for_each(|(_, p)| p[..3].fill(0));
        let shots = Shots::new(vec![shot(0, 1.0), right]);
        let a = area(190, 40, 200, 20);
        let Kind::Hide { shown, .. } = kind(&shots, a, Style::Squares) else { panic!() };
        let wide = |x: usize| (0..3).all(|i| shown.bgra[x * 4 + i] == shown.bgra[(x + 27) * 4 + i]);
        assert!((0..6).all(|n| wide(n * 28)), "squares of 28 pixels");
        let moved = Mark { kind: kind(&shots, area(20, 40, 120, 20), Style::Squares), color: Color::WHITE, level: 0, scale: 1.0 }.moved(200, 0, &shots);
        let Kind::Hide { shown, .. } = moved.kind else { panic!() };
        let Kind::Hide { shown: fresh, .. } = kind(&shots, area(220, 40, 120, 20), Style::Squares) else { panic!() };
        assert!(shown.bgra == fresh.bgra, "moved there it is as if it had been begun there");
    }
    #[test]
    fn cells_are_larger_than_letters_on_every_screen() {
        assert_eq!(cell(area(0, 0, 300, 20), 1.0), 14);
        assert_eq!(cell(area(0, 0, 300, 20), 2.0), 28);
        assert_eq!(cell(area(0, 0, 500, 150), 1.0), 75);
        assert_eq!(cell(area(0, 0, 60, 110), 1.0), 55, "a single digit");
        assert_eq!(cell(area(0, 0, 200, 1200), 1.0), 200, "a column");
        assert_eq!(Grid::of(&[9, 9, 9, 255], area(0, 0, 1, 1), 1.0).paint(1, 1, Style::Blur).len(), 4, "a single pixel");
    }
}
