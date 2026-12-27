//! Where the cells of a grid are, worked out from their numbers alone, so ten thousand cost no more than ten.
use crate::state::Key;
use smooth_shapes::{rect, Rect};
use std::ops::Range;

/// Equal cells in rows, in parts that each have a heading.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    pub cell: (f32, f32),
    pub gap: f32,
    /// How high a heading is, with the room around it.
    pub head: f32,
    pub columns: usize,
    pub total: f32,
    count: usize,
    parts: Vec<Part>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    first: usize,
    count: usize,
    /// The top of the heading.
    y: f32,
}

impl Cells {
    /// As many columns as fit when a cell is `least` wide; then the cells get wider until nothing is left over. `below` is added to
    /// the height, which otherwise is `ratio` of the width. `parts` says how many cells follow each heading.
    pub fn new(width: f32, least: f32, ratio: f32, below: f32, gap: f32, head: f32, parts: &[usize]) -> Cells {
        let columns = (((width + gap) / (least + gap)) as usize).max(1);
        // A multiple of a quarter falls on whole pixels often enough for the gaps to look the same.
        let w = (((width + gap) / columns as f32 - gap) * 4.0).floor().max(4.0) / 4.0;
        let cell = (w, (w * ratio).round() + below);
        let (mut y, mut first) = (0.0, 0);
        let parts = parts
            .iter()
            .filter(|n| **n > 0)
            .map(|&count| {
                let p = Part { first, count, y };
                first += count;
                y += head + count.div_ceil(columns) as f32 * (cell.1 + gap);
                p
            })
            .collect();
        Cells { cell, gap, head, columns, total: (y - gap).max(0.0), count: first, parts }
    }
    pub fn count(&self) -> usize {
        self.count
    }
    fn part(&self, i: usize) -> Option<&Part> {
        self.parts.get(self.parts.partition_point(|p| p.first <= i).checked_sub(1)?)
    }
    /// From the top of the whole content. Nothing for one that is not there.
    pub fn place(&self, i: usize) -> Rect {
        let Some(p) = self.part(i).filter(|p| i < p.first + p.count) else { return Rect::default() };
        let k = i - p.first;
        rect((k % self.columns) as f32 * (self.cell.0 + self.gap), p.y + self.head + (k / self.columns) as f32 * (self.cell.1 + self.gap), self.cell.0, self.cell.1)
    }
    /// The cells that touch this height, all of every row.
    pub fn near(&self, from: f32, to: f32) -> Range<usize> {
        let step = self.cell.1 + self.gap;
        let row = |p: &Part, y: f32| ((y - p.y - self.head) / step).floor().max(0.0) as usize;
        let start = match self.parts.partition_point(|p| p.y <= from).checked_sub(1).map(|i| &self.parts[i]) {
            Some(p) => p.first + (row(p, from) * self.columns).min(p.count),
            None => 0,
        };
        let end = match self.parts.partition_point(|p| p.y + self.head < to).checked_sub(1).map(|i| &self.parts[i]) {
            Some(p) => p.first + ((row(p, to) + 1) * self.columns).min(p.count),
            None => 0,
        };
        start..end.max(start)
    }
    /// The headings that touch this height: the number of each, and its area.
    pub fn heads(&self, from: f32, to: f32) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let first = self.parts.partition_point(|p| p.y + self.head < from);
        let w = self.columns as f32 * (self.cell.0 + self.gap) - self.gap;
        self.parts.iter().enumerate().skip(first).take_while(move |(_, p)| p.y < to).map(move |(i, p)| (i, rect(0.0, p.y, w, self.head)))
    }
    /// Where a key leads. Up and down keep the column, also over a heading.
    pub fn step(&self, i: usize, key: Key, view: f32) -> Option<usize> {
        let last = self.count.checked_sub(1)?;
        let n = self.columns;
        let page = ((view / (self.cell.1 + self.gap)) as usize).max(1);
        Some(match key {
            Key::Left => i.saturating_sub(1),
            Key::Right => (i + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                let rows = if matches!(key, Key::PageUp | Key::PageDown) { page } else { 1 };
                (0..rows).fold(i.min(last), |i, _| {
                    let Some(p) = self.part(i) else { return i };
                    let (k, col) = (i - p.first, (i - p.first) % n);
                    if matches!(key, Key::Up | Key::PageUp) {
                        match (k >= n, p.first) {
                            (true, _) => i - n,
                            (false, 0) => i,
                            (false, first) => {
                                let above = self.part(first - 1).unwrap_or(p);
                                (above.first + (above.count - 1) / n * n + col).min(first - 1)
                            }
                        }
                    } else {
                        let end = p.first + p.count;
                        // From a full row to the last one that is not.
                        if k / n < (p.count - 1) / n {
                            (i + n).min(end - 1)
                        } else if end > last {
                            i
                        } else {
                            let below = self.part(end).map_or(1, |p| p.count);
                            end + col.min(below - 1)
                        }
                    }
                })
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_stand_in_rows_under_their_headings() {
        let c = Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &[4, 0, 2, 7]);
        assert_eq!((c.columns, c.cell, c.count()), (3, (103.25, 62.0), 13));
        assert_eq!((c.place(0).x, c.place(0).y), (0.0, 30.0));
        assert_eq!((c.place(3).x, c.place(3).y), (0.0, 102.0));
        assert_eq!((c.place(4).x, c.place(4).y), (0.0, 204.0), "a new part begins a new row");
        assert_eq!(c.place(12).bottom(), c.total);
        assert_eq!(c.place(13), Rect::default());
        assert_eq!(c.heads(0.0, c.total).map(|(i, r)| (i, r.y)).collect::<Vec<_>>(), [(0, 0.0), (1, 174.0), (2, 276.0)]);
    }
    #[test]
    fn only_cells_near_the_view_are_named() {
        let c = Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &vec![7; 2000]);
        for from in [0.0, 100.0, 5_000.0, 200_000.0, c.total - 300.0] {
            let near = c.near(from, from + 300.0);
            assert!(near.len() < 30, "{near:?}");
            for i in near.start.saturating_sub(40)..(near.end + 40).min(c.count()) {
                let r = c.place(i);
                assert!(near.contains(&i) || r.bottom() <= from || r.y >= from + 300.0, "{i} at {from}");
            }
        }
        assert_eq!(Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &[]).near(0.0, 500.0), 0..0);
    }
    #[test]
    fn keys_go_through_the_cells() {
        let c = Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &[4, 2, 7]);
        let go = |i, k| c.step(i, k, 200.0).unwrap();
        assert_eq!((go(0, Key::Left), go(0, Key::Right), go(12, Key::Right)), (0, 1, 12));
        assert_eq!((go(1, Key::Down), go(3, Key::Down), go(2, Key::Down)), (3, 4, 3));
        assert_eq!((go(5, Key::Up), go(3, Key::Up), go(1, Key::Up)), (3, 0, 1));
        assert_eq!((go(12, Key::Down), go(8, Key::Up), go(0, Key::End), go(9, Key::Home)), (12, 5, 12, 0));
        assert_eq!(go(0, Key::PageDown), 4);
        assert_eq!(c.step(0, Key::Tab, 200.0), None);
    }
}
