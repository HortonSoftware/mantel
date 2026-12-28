//! Drawn in large squares, as on an old computer. A square is as many whole pixels as fit, so all of them are the same.
use crate::draw::{Ink, Part};
use crate::form::Form;
use crate::shapes::{Grid, Shape, Sketch, Stand};

/// `#` is the body, `x` a dark square on it, and `+` a square that is lit in turn. The line around it comes by itself.
type Rows = &'static [&'static str];

const ARROW: Rows = &["#", "##", "###", "####", "#####", "######", "####", "#..##", "...##"];
const HAND: Rows = &["..##", "..##", "..##", "..##", "..##.##", "..##x##x##", "####x##x##", "##########", ".#########", "..#######", "..#######"];
const HELP: Rows = &[".##.", "#..#", "...#", "..#.", "....", "..#."];
const PERSON: Rows = &[".###.", ".###.", ".....", ".###.", "#####", "#####"];
const PIN: Rows = &[".###.", "#####", "##x##", "#####", ".###.", "..#.."];
const SMALL: Rows = &[".+++.", "+...+", "+...+", "+...+", ".+++."];
const WAIT: Rows = &["..+++++..", ".+.....+.", "+.......+", "+.......+", "+.......+", "+.......+", "+.......+", ".+.....+.", "..+++++.."];
const CROSS: Rows = &["....#....", "....#....", "....#....", "....#....", "####.####", "....#....", "....#....", "....#....", "....#...."];
const TEXT: Rows = &["##.##", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..", "##.##"];
const PEN: Rows = &["##", "###", ".##x", "..x##", "...###", "....###", ".....###", "......###", ".......##"];
const NO: Rows = &["...#####...", "..#.....#..", ".##......#.", "#..#......#", "#...#.....#", "#....#....#", "#.....#...#", "#......#..#", ".#......##.", "..#.....#..", "...#####..."];
const WIDE: Rows = &["..#.....#..", ".##.....##.", "###########", ".##.....##.", "..#.....#.."];
const FALLING: Rows = &["####.....", "###......", "####.....", "#.###....", "...###...", "....###.#", ".....####", "......###", ".....####"];
const MOVE: Rows = &[".....#.....", "....###....", ".....#.....", ".....#.....", ".#...#...#.", "###########", ".#...#...#.", ".....#.....", ".....#.....", "....###....", ".....#....."];
const UP: Rows = &["...#...", "..###..", ".#####.", "...#...", "...#...", "...#...", "...#...", "...#...", "...#..."];

type Cell = (i32, i32, char);
fn cells(rows: Rows, x: i32, y: i32) -> Vec<Cell> {
    let row = |(b, r): (usize, &&str)| r.chars().enumerate().filter(|c| c.1 != '.').map(|(a, c)| (x + a as i32, y + b as i32, c)).collect::<Vec<_>>();
    rows.iter().enumerate().flat_map(row).collect()
}
fn turned(all: Vec<Cell>, f: impl Fn(i32, i32) -> (i32, i32)) -> Vec<Cell> {
    all.into_iter()
        .map(|(x, y, c)| {
            let (x, y) = f(x, y);
            (x, y, c)
        })
        .collect()
}

/// Where the hot spot is.
enum Hot {
    Corner,
    Middle,
    /// In the middle of what the first row has.
    Top,
}
fn put(k: f32, all: Vec<Cell>, hot: Hot) -> Sketch {
    let size = (32.0 * k).round() as i32;
    let c = (size / 16).max(1);
    let u = c as f32 / k;
    // Neighbours overlap by a hair, so that no gap is seen between them.
    let squares = move |x: i32, y: i32, n: i32| {
        let (a, b, c, d, e) = (x as f32 * u, y as f32 * u, (x + n) as f32 * u, (y + 1) as f32 * u, 0.004);
        Form::Poly(vec![[a - e, b - e], [c + e, b - e], [c + e, d + e], [a - e, d + e]])
    };
    // Those beside each other are one form, of which there are fewer to measure.
    let joined = move |mut all: Vec<(i32, i32)>| {
        all.sort_by_key(|a| (a.1, a.0));
        all.dedup();
        let mut runs: Vec<(i32, i32, i32)> = vec![];
        for (x, y) in all {
            match runs.last_mut() {
                Some(r) if r.1 == y && r.0 + r.2 == x => r.2 += 1,
                _ => runs.push((x, y, 1)),
            }
        }
        Form::Join(0.0, runs.into_iter().map(|r| squares(r.0, r.1, r.2)).collect())
    };
    let whole: Vec<(i32, i32)> = all.iter().flat_map(|&(x, y, _)| [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]).collect();
    let of = |ink: char| joined(all.iter().filter(|a| a.2 == ink).map(|a| (a.0, a.1)).collect());
    let marks = vec![(of('#'), Ink::Body), (of('+'), Ink::Track)];
    let part = Part { ink: Ink::Edge, marks, ..Part::new(joined(whole.clone())) };
    let wide = whole.iter().map(|w| w.0).max().unwrap_or(0) + whole.iter().map(|w| w.0).min().unwrap_or(0) + 1;
    let tall = whole.iter().map(|w| w.1).max().unwrap_or(0) + whole.iter().map(|w| w.1).min().unwrap_or(0) + 1;
    let (origin, hot) = match hot {
        Hot::Corner => ((1 + c, 1 + c), (1 + c, 1 + c)),
        Hot::Middle => {
            let o = ((size - wide * c) / 2, (size - tall * c) / 2);
            (o, (o.0 + (wide * c - 1) / 2, o.1 + (tall * c - 1) / 2))
        }
        Hot::Top => {
            let first: Vec<i32> = all.iter().filter(|a| a.1 == 0).map(|a| a.0).collect();
            let o = ((size - wide * c) / 2, 1 + c);
            (o, (o.0 + ((first[0] + first[first.len() - 1] + 1) * c - 1) / 2, 1))
        }
    };
    // It has its line already.
    let stand = Stand { k, g: Grid(k), e: 0.0 };
    let mut s = stand.of((hot.0 as u32, hot.1 as u32), (origin.0 as f32, origin.1 as f32), vec![part]);
    s.sharp = true;
    let mut lit: Vec<(i32, i32)> = all.iter().filter(|a| a.2 == '+').map(|a| (a.0, a.1)).collect();
    if !lit.is_empty() {
        let n = lit.len();
        let mid = |f: fn(&(i32, i32)) -> i32| (lit.iter().map(f).max().unwrap_or(0) + lit.iter().map(f).min().unwrap_or(0)) as f32 / 2.0;
        let (x, y) = (mid(|l| l.0), mid(|l| l.1));
        // Clockwise from the top.
        lit.sort_by(|a, b| {
            let turn = |l: &(i32, i32)| (l.0 as f32 - x).atan2(y - l.1 as f32).rem_euclid(std::f32::consts::TAU);
            turn(a).total_cmp(&turn(b))
        });
        s.moving = Some(Box::new(move |t| {
            let from = (t * n as f32 + 0.001) as usize;
            joined((0..n / 3).map(|i| lit[(from + i) % n]).collect())
        }));
    }
    s
}

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let with = |rows: Rows, x: i32, y: i32| put(k, [cells(ARROW, 0, 0), cells(rows, x, y)].concat(), Hot::Corner);
    let middle = |rows: Rows| put(k, cells(rows, 0, 0), Hot::Middle);
    match shape {
        Shape::Arrow => put(k, cells(ARROW, 0, 0), Hot::Corner),
        Shape::Help => with(HELP, 9, 5),
        Shape::Starting => with(SMALL, 8, 8),
        Shape::Person => with(PERSON, 8, 7),
        Shape::Pin => with(PIN, 8, 7),
        Shape::Pen => put(k, cells(PEN, 0, 0), Hot::Corner),
        Shape::Hand => put(k, cells(HAND, 0, 0), Hot::Top),
        Shape::Up => put(k, cells(UP, 0, 0), Hot::Top),
        Shape::Wait => middle(WAIT),
        Shape::Cross => middle(CROSS),
        Shape::Text => middle(TEXT),
        Shape::No => middle(NO),
        Shape::Move => middle(MOVE),
        Shape::LeftRight => middle(WIDE),
        Shape::UpDown => put(k, turned(cells(WIDE, 0, 0), |x, y| (y, x)), Hot::Middle),
        Shape::Falling => middle(FALLING),
        Shape::Rising => put(k, turned(cells(FALLING, 0, 0), |x, y| (8 - x, y)), Hot::Middle),
    }
}
