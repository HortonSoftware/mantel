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

/// Larger than the letters of ordinary text, on any screen, and larger still for larger things.
fn cell(a: Area, scale: f32) -> i32 {
    ((14.0 * scale).ceil() as i32).max(a.w.min(a.h) / 12)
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
pub fn kind(shots: &Shots, area: Area, style: Style, scale: f32) -> Kind {
    let grid = Grid::of(&shots.copy(area), area, scale);
    Kind::Hide { area, style, shown: Bitmap::new(area.w as u32, area.h as u32, grid.paint(area.w, area.h, style)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::area;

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
        assert_eq!(one.colors.len(), 15 * 5, "seventy-five colours are left of twelve thousand pixels");
    }
    #[test]
    fn cells_are_larger_than_letters_on_every_screen() {
        assert_eq!(cell(area(0, 0, 300, 20), 1.0), 14);
        assert_eq!(cell(area(0, 0, 300, 20), 2.0), 28);
        assert_eq!(cell(area(0, 0, 1200, 1200), 1.0), 100);
        assert_eq!(Grid::of(&[9, 9, 9, 255], area(0, 0, 1, 1), 1.0).paint(1, 1, Style::Blur).len(), 4, "a single pixel");
    }
}
