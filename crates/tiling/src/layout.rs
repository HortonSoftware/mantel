//! How the windows of a screen share it. Every layout is a tree of rows and columns, so that sizes, least sizes and edges that are dragged
//! are worked out once for all of them.
use crate::engine::Id;
use crate::geom::Rect;
use crate::tree::Tree;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Columns,
    Main,
    Middle,
    Grid,
    Spiral,
    /// As the person has put them. It is there once somebody has done what no other layout can.
    Hand,
}
/// Each with its name for the settings and for people, in the order in which one key goes through them.
pub const LAYOUTS: [(Layout, &str, &str); 5] = [
    (Layout::Columns, "columns", "Columns"),
    (Layout::Main, "main", "Main and stack"),
    (Layout::Middle, "middle", "Main in the middle"),
    (Layout::Grid, "grid", "Grid"),
    (Layout::Spiral, "spiral", "Spiral"),
];
pub const HAND: (Layout, &str, &str) = (Layout::Hand, "hand", "By hand");
impl Layout {
    fn about(self) -> (Layout, &'static str, &'static str) {
        LAYOUTS.into_iter().find(|l| l.0 == self).unwrap_or(HAND)
    }
    pub fn read(s: &str) -> Option<Layout> {
        LAYOUTS.iter().chain([&HAND]).find(|l| l.1 == s).map(|l| l.0)
    }
    pub fn id(self) -> &'static str {
        self.about().1
    }
    pub fn name(self) -> &'static str {
        self.about().2
    }
    /// `hand`: there is one made by hand. It comes last.
    pub fn next(self, hand: bool) -> Layout {
        let after = LAYOUTS.iter().position(|l| l.0 == self).map_or(0, |i| i + 1);
        LAYOUTS.get(after).map_or(if hand && self != Layout::Hand { Layout::Hand } else { Layout::Columns }, |l| l.0)
    }
}

/// What the person has made wider or narrower: the shares of the parts of a split. Their names say the layout, where the split is, and how
/// many parts it has. So a window that comes leaves alone how it was without it, and once it has gone all is as before.
pub type Sizes = BTreeMap<String, Vec<f64>>;

/// Nobody can use less than this, before scaling.
const FLOOR: (f32, f32) = (160.0, 90.0);

enum Node {
    Leaf(usize),
    /// `own`: the person has given these shares, and not the layout.
    Split {
        across: bool,
        own: bool,
        key: String,
        shares: Vec<f64>,
        kids: Vec<Node>,
    },
}

struct Maker<'a> {
    sizes: &'a Sizes,
    layout: Layout,
    /// Higher than wide: rows and columns change places.
    tall: bool,
}
impl Maker<'_> {
    fn split(&self, across: bool, at: &str, shares: &[f64], kids: Vec<Node>) -> Node {
        if kids.len() == 1 {
            return kids.into_iter().next().unwrap_or(Node::Leaf(0));
        }
        let key = format!("{}{at}/{}", self.layout.id(), kids.len());
        let own = self.sizes.get(&key).filter(|s| s.len() == kids.len() && fit(s));
        Node::Split { across: across != self.tall, own: own.is_some(), key, shares: own.cloned().unwrap_or_else(|| shares.to_vec()), kids }
    }
    fn even(&self, across: bool, at: &str, kids: Vec<Node>) -> Node {
        self.split(across, at, &vec![1.0; kids.len()], kids)
    }
    /// Left, top, right, bottom, and again, each half of what is left.
    fn spiral(&self, i: usize, n: usize, at: &str) -> Node {
        if i + 1 == n {
            return Node::Leaf(i);
        }
        let rest = self.spiral(i + 1, n, &format!("{at}.{i}"));
        let kids = if i % 4 < 2 { vec![Node::Leaf(i), rest] } else { vec![rest, Node::Leaf(i)] };
        self.even(i.is_multiple_of(2), at, kids)
    }
    fn tree(&self, n: usize, shape: f64) -> Node {
        let leaves = |from: usize, step: usize| (from..n).step_by(step).map(Node::Leaf).collect::<Vec<_>>();
        match self.layout {
            Layout::Columns | Layout::Hand => self.even(true, "", leaves(0, 1)),
            Layout::Main if n > 1 => self.split(true, "", &[0.6, 0.4], vec![Node::Leaf(0), self.even(false, ".1", leaves(1, 1))]),
            Layout::Middle if n == 2 => self.split(true, "", &[0.6, 0.4], leaves(0, 1)),
            Layout::Middle if n > 2 => self.split(true, "", &[0.25, 0.5, 0.25], vec![self.even(false, ".0", leaves(2, 2)), Node::Leaf(0), self.even(false, ".2", leaves(1, 2))]),
            Layout::Main | Layout::Middle => Node::Leaf(0),
            Layout::Grid => {
                let c = columns(n, shape);
                let (base, more, mut i) = (n / c, n % c, 0);
                let kids = (0..c)
                    .map(|k| {
                        // The fuller ones are on the right, so that the first windows are the larger ones.
                        let here = base + usize::from(k >= c - more);
                        i += here;
                        self.even(false, &format!(".{k}"), (i - here..i).map(Node::Leaf).collect())
                    })
                    .collect();
                self.even(true, "", kids)
            }
            Layout::Spiral => self.spiral(0, n, ""),
        }
    }
}
/// The leaves count the windows that have room. After this they count all.
fn relabel(n: Node, kept: &[usize]) -> Node {
    match n {
        Node::Leaf(i) => Node::Leaf(kept[i]),
        Node::Split { across, own, key, shares, kids } => Node::Split { across, own, key, shares, kids: kids.into_iter().map(|k| relabel(k, kept)).collect() },
    }
}
/// What is to be seen of a tree that was made by hand. The key of a split is its path in there.
fn of_hand(t: &Tree, ids: &[Id], kept: &[usize], path: &str) -> Option<Node> {
    match t {
        Tree::Window(id) => kept.iter().find(|i| ids[**i] == *id).map(|i| Node::Leaf(*i)),
        Tree::Split { across, parts } => {
            let some = parts.iter().enumerate().filter_map(|(i, (s, p))| Some((*s, of_hand(p, ids, kept, &format!("{path}{i}."))?)));
            let (shares, mut kids): (Vec<f64>, Vec<Node>) = some.unzip();
            if kids.len() < 2 {
                return kids.pop();
            }
            Some(Node::Split { across: *across, own: true, key: path.into(), shares, kids })
        }
    }
}
/// The path that such a key stands for.
pub fn path(key: &str) -> Vec<usize> {
    key.split('.').filter_map(|k| k.parse().ok()).collect()
}
/// The other way round: a layout as somebody could have made it by hand, with the shares that it really has.
fn to_hand(n: &Node, ids: &[Id], laid: &Laid) -> Tree {
    match n {
        Node::Leaf(i) => Tree::Window(ids[*i]),
        Node::Split { across, key, shares, kids, .. } => {
            let shares = laid.splits.get(key).filter(|s| s.eased).map_or_else(|| shares.clone(), |s| parts(&s.lengths));
            Tree::Split { across: *across, parts: shares.into_iter().zip(kids.iter().map(|k| to_hand(k, ids, laid))).collect() }
        }
    }
}
fn parts(lengths: &[i32]) -> Vec<f64> {
    let sum: i32 = lengths.iter().sum();
    lengths.iter().map(|l| f64::from(*l) / f64::from(sum.max(1))).collect()
}
/// Whether both have the same rows and columns. Then `out` says which window is which.
fn alike(n: &Node, t: &Tree, out: &mut [Id]) -> bool {
    match (n, t) {
        (Node::Leaf(i), Tree::Window(id)) => {
            out[*i] = *id;
            true
        }
        (Node::Split { across, kids, .. }, Tree::Split { across: a, parts }) => across == a && kids.len() == parts.len() && kids.iter().zip(parts).all(|(k, p)| alike(k, &p.1, out)),
        _ => false,
    }
}
fn fit(shares: &[f64]) -> bool {
    shares.iter().all(|s| s.is_finite() && *s > 0.0 && *s < 1e6)
}
/// So many that the windows are a little wider than high, and few places stay empty.
fn columns(n: usize, shape: f64) -> usize {
    let bad = |c: usize| {
        let rows = n.div_ceil(c);
        (shape * rows as f64 / c as f64 / 1.3).ln().abs() + 0.25 * (rows * c - n) as f64
    };
    (1..=n).min_by(|a, b| bad(*a).total_cmp(&bad(*b))).unwrap_or(1)
}

/// What a screen gives, and how.
pub struct Room<'a> {
    pub layout: Layout,
    pub sizes: &'a Sizes,
    /// Without the bar.
    pub work: Rect,
    /// Between two windows and to the edges, in pixels.
    pub gap: i32,
    pub scale: f32,
    /// So much every window gets where the layout decides and there is enough for all, in pixels. What the person has given counts before it.
    pub comfort: (i32, i32),
    /// What was made by hand, and the windows in the order in which they are asked for. It counts instead of `layout` and `sizes`.
    pub made: Option<(&'a Tree, &'a [Id])>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arranged {
    /// For each window its place. None: there was no room for it.
    pub places: Vec<Option<Rect>>,
}

struct Laid {
    rects: Vec<Rect>,
    splits: BTreeMap<String, Cut>,
}
#[derive(Clone)]
struct Cut {
    /// How long the parts are, and how short they may be.
    lengths: Vec<i32>,
    mins: Vec<i32>,
    /// Not as the shares have it, so that nobody has too little.
    eased: bool,
}

impl Room<'_> {
    fn area(&self) -> Rect {
        self.work.inset(self.gap)
    }
    /// Rows and columns change places here.
    pub fn tall(&self) -> bool {
        let a = self.area();
        a.h > a.w
    }
    /// For these windows of all.
    fn tree(&self, kept: &[usize]) -> Option<Node> {
        if let Some((t, ids)) = self.made {
            return of_hand(t, ids, kept, "");
        }
        let a = self.area();
        let shape = f64::from(a.w.max(a.h).max(1)) / f64::from(a.w.min(a.h).max(1));
        (!kept.is_empty()).then(|| relabel(Maker { sizes: self.sizes, layout: self.layout, tall: self.tall() }.tree(kept.len(), shape), kept))
    }
    /// The layout with these windows, as if it had been made by hand.
    pub fn by_hand(&self, ids: &[Id]) -> Option<Tree> {
        self.tree(&(0..ids.len()).collect::<Vec<_>>()).map(|n| to_hand(&n, ids, &self.laid(&n, &vec![(0, 0); ids.len()], false)))
    }
    /// The order in which this layout has these windows just there. None: it cannot.
    pub fn order_of(&self, t: &Tree) -> Option<Vec<Id>> {
        let mut out = t.ids();
        let n = self.tree(&(0..out.len()).collect::<Vec<_>>())?;
        alike(&n, t, &mut out).then_some(out)
    }
    fn floor(&self) -> (i32, i32) {
        ((FLOOR.0 * self.scale) as i32, (FLOOR.1 * self.scale) as i32)
    }
    /// The least that a part needs, if nobody gets less than `floor`.
    fn least(&self, n: &Node, least: &[(i32, i32)], floor: (i32, i32)) -> (i32, i32) {
        match n {
            Node::Leaf(i) => (least[*i].0.max(floor.0), least[*i].1.max(floor.1)),
            Node::Split { across, kids, .. } => {
                let gaps = self.gap * (kids.len() as i32 - 1);
                let all = kids.iter().map(|k| self.least(k, least, floor));
                let (sum, most) = all.fold(((0, 0), (0, 0)), |(s, m), (w, h)| ((s.0 + w, s.1 + h), (m.0.max(w), m.1.max(h))));
                if *across {
                    (sum.0 + gaps, most.1)
                } else {
                    (most.0, sum.1 + gaps)
                }
            }
        }
    }
    fn fits(&self, kept: &[usize], least: &[(i32, i32)]) -> bool {
        let (a, need) = (self.area(), self.tree(kept).map_or((0, 0), |t| self.least(&t, least, self.floor())));
        need.0 <= a.w && need.1 <= a.h
    }
    /// `ease`: also where the person has given the shares, everybody gets enough.
    fn lay(&self, n: &Node, a: Rect, least: &[(i32, i32)], ease: bool, out: &mut Laid) {
        match n {
            Node::Leaf(i) => out.rects[*i] = a,
            Node::Split { across, own, key, shares, kids } => {
                let mins = |floor| kids.iter().map(|k| self.least(k, least, floor)).map(|l| if *across { l.0 } else { l.1 }).collect::<Vec<i32>>();
                let total = if *across { a.w } else { a.h } - self.gap * (kids.len() as i32 - 1);
                let (floor, plain) = (self.floor(), share(total, shares, &mins(self.floor())));
                let more = mins((self.comfort.0.max(floor.0), self.comfort.1.max(floor.1)));
                let lengths = if (ease || !own) && more.iter().sum::<i32>() <= total { share(total, shares, &more) } else { plain.clone() };
                let mut at = if *across { a.x } else { a.y };
                for (k, l) in kids.iter().zip(&lengths) {
                    self.lay(k, if *across { Rect { x: at, w: *l, ..a } } else { Rect { y: at, h: *l, ..a } }, least, ease, out);
                    at += l + self.gap;
                }
                out.splits.insert(key.clone(), Cut { eased: lengths != plain, lengths, mins: mins(floor) });
            }
        }
    }
    fn laid(&self, tree: &Node, least: &[(i32, i32)], ease: bool) -> Laid {
        let mut out = Laid { rects: vec![Rect::default(); least.len()], splits: BTreeMap::new() };
        self.lay(tree, self.area(), least, ease, &mut out);
        out
    }

    /// Where the windows go, given the least size of each. Those there is no room for are left out, as few as possible, and rather late ones.
    pub fn arrange(&self, least: &[(i32, i32)]) -> Arranged {
        let mut places = vec![None; least.len()];
        let kept = self.kept(least);
        if let Some(t) = self.tree(&kept) {
            let laid = self.laid(&t, least, false);
            kept.iter().for_each(|i| places[*i] = Some(laid.rects[*i]));
        }
        Arranged { places }
    }
    fn kept(&self, least: &[(i32, i32)]) -> Vec<usize> {
        let mut kept: Vec<usize> = (0..least.len()).filter(|i| self.made.is_none_or(|(t, ids)| t.has(ids[*i]))).collect();
        while !kept.is_empty() && !self.fits(&kept, least) {
            let without = |at: usize| kept.iter().copied().enumerate().filter(|(i, _)| *i != at).map(|(_, k)| k).collect::<Vec<_>>();
            let one = (0..kept.len()).rev().find(|at| kept.len() > 1 && self.fits(&without(*at), least));
            // One that would not even fit alone goes first.
            let alone = || (0..kept.len()).rev().find(|at| !self.fits(&[kept[*at]], least));
            kept = without(one.or_else(alone).unwrap_or(kept.len() - 1));
        }
        kept
    }

    /// Of the shares that the person has given those that leave somebody too little, just so far that it is enough. Empty: there are none,
    /// or there is not enough for all.
    pub fn eased(&self, least: &[(i32, i32)]) -> Sizes {
        let Some(tree) = self.tree(&self.kept(least)) else { return Sizes::new() };
        let own = |key: &String| self.made.is_some() || self.sizes.contains_key(key);
        self.laid(&tree, least, true).splits.into_iter().filter(|(key, s)| s.eased && own(key)).map(|(key, s)| (key, parts(&s.lengths))).collect()
    }

    /// The sizes once an edge of window `i` has been dragged: how far its left, top, right and bottom edge went. An edge without
    /// anything behind it stays. Of what was made by hand only those splits that change. None: nothing changes.
    pub fn dragged(&self, least: &[(i32, i32)], i: usize, by: [i32; 4]) -> Option<Sizes> {
        let kept = self.kept(least);
        let tree = self.tree(&kept).filter(|_| kept.contains(&i))?;
        let (laid, mut sizes, mut any) = (self.laid(&tree, least, false), if self.made.is_some() { Sizes::new() } else { self.sizes.clone() }, false);
        for (edge, d) in by.into_iter().enumerate().filter(|(_, d)| *d != 0) {
            let (across, after) = (edge % 2 == 0, edge >= 2);
            let Some((key, k)) = behind(&tree, i, across, after) else { continue };
            let Cut { mut lengths, mins, .. } = laid.splits[&key].clone();
            // The part before the edge, the one after it, and how far it can go.
            let (a, b) = if after { (k, k + 1) } else { (k - 1, k) };
            let d = d.max(mins[a] - lengths[a]).min(lengths[b] - mins[b]);
            if d != 0 {
                lengths[a] += d;
                lengths[b] -= d;
                sizes.insert(key, parts(&lengths));
                any = true;
            }
        }
        any.then_some(sizes)
    }
    /// Wider or higher by so many pixels, or less with a negative number, at whichever edge there is something.
    pub fn grown(&self, least: &[(i32, i32)], i: usize, across: bool, by: i32) -> Option<Sizes> {
        let at = usize::from(!across);
        let edge = |e: usize, d: i32| std::array::from_fn(|k| if k == e { d } else { 0 });
        self.dragged(least, i, edge(at + 2, by)).or_else(|| self.dragged(least, i, edge(at, -by)))
    }
}

/// The nearest split around window `i` in which something lies before or after it, and which part of it the window is in.
fn behind(n: &Node, i: usize, across: bool, after: bool) -> Option<(String, usize)> {
    let Node::Split { across: a, key, kids, .. } = n else { return None };
    let k = kids.iter().position(|k| has(k, i))?;
    behind(&kids[k], i, across, after).or_else(|| (*a == across && if after { k + 1 < kids.len() } else { k > 0 }).then(|| (key.clone(), k)))
}
fn has(n: &Node, i: usize) -> bool {
    match n {
        Node::Leaf(k) => *k == i,
        Node::Split { kids, .. } => kids.iter().any(|k| has(k, i)),
    }
}

/// Whole pixels that add up. Nobody gets less than the least; the others pay for it.
fn share(total: i32, shares: &[f64], mins: &[i32]) -> Vec<i32> {
    let mut fixed: Vec<Option<i32>> = vec![None; shares.len()];
    loop {
        let rest = f64::from(total - fixed.iter().flatten().sum::<i32>());
        let sum: f64 = shares.iter().zip(&fixed).filter(|(_, f)| f.is_none()).map(|(s, _)| s).sum();
        let short: Vec<usize> = (0..shares.len()).filter(|i| fixed[*i].is_none() && rest * shares[*i] / sum < f64::from(mins[*i]) - 0.5).collect();
        if !short.is_empty() {
            short.iter().for_each(|i| fixed[*i] = Some(mins[*i]));
            continue;
        }
        let (mut at, mut done) = (0.0, 0);
        return (0..shares.len())
            .map(|i| {
                fixed[i].unwrap_or_else(|| {
                    at += rest * shares[i] / sum;
                    let l = at.round() as i32 - done;
                    done += l;
                    l
                })
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::rect;

    const WIDE: Rect = rect(0, 40, 3440, 1400);
    const ALL: [Layout; 5] = [Layout::Columns, Layout::Main, Layout::Middle, Layout::Grid, Layout::Spiral];

    fn room<'a>(layout: Layout, sizes: &'a Sizes, work: Rect) -> Room<'a> {
        Room { layout, sizes, work, gap: 8, scale: 1.0, comfort: (0, 0), made: None }
    }
    fn places(r: &Room, n: usize) -> Vec<Rect> {
        r.arrange(&vec![(0, 0); n]).places.into_iter().map(|p| p.expect("there is room")).collect()
    }
    /// Grown by half a gap on each side they cover the work area without a hole and without lying over each other.
    fn is_whole(r: &Room, all: &[Rect]) {
        let g = r.gap / 2;
        let area: i64 = all.iter().map(|a| i64::from(a.w + 2 * g) * i64::from(a.h + 2 * g)).sum();
        let w = r.work.inset(g);
        assert_eq!(area, i64::from(w.w) * i64::from(w.h), "{:?} {all:?}", r.layout);
        for (i, a) in all.iter().enumerate() {
            assert!(w.covers(&a.inset(-g)), "{:?} {all:?}", r.layout);
            for b in &all[i + 1..] {
                let apart = (b.x - a.right()).max(a.x - b.right()).max(b.y - a.bottom()).max(a.y - b.bottom());
                assert!(apart >= r.gap, "{:?} {a:?} {b:?}", r.layout);
            }
        }
    }

    #[test]
    fn every_layout_shares_the_whole_screen_with_the_same_gap() {
        let none = Sizes::new();
        for work in [WIDE, rect(-2560, -300, 2560, 1400), rect(0, 0, 1441, 2513)] {
            for layout in ALL {
                for n in 1..=9 {
                    let r = room(layout, &none, work);
                    let all: Vec<_> = r.arrange(&vec![(0, 0); n]).places.into_iter().flatten().collect();
                    assert!(all.len() == n || (layout == Layout::Spiral && n > 6), "{layout:?} {n}");
                    is_whole(&r, &all);
                }
            }
        }
        assert_eq!(places(&room(Layout::Grid, &none, WIDE), 1), [WIDE.inset(8)]);
    }
    #[test]
    fn the_layouts_are_what_they_are_called() {
        let none = Sizes::new();
        let of = |l, n| places(&room(l, &none, WIDE), n);
        let c = of(Layout::Columns, 3);
        assert!(c.windows(2).all(|p| p[1].x == p[0].right() + 8 && p[0].h == 1384) && (c[0].w - c[2].w).abs() <= 1);
        let m = of(Layout::Main, 3);
        assert!(m[0].w > m[1].w && m[0].h == 1384 && m[1].x == m[2].x && m[2].y == m[1].bottom() + 8);
        let m = of(Layout::Middle, 4);
        assert!((m[0].centre().0 - WIDE.centre().0).abs() <= 1 && m[1].x > m[0].x && m[2].x < m[0].x && m[3].x == m[1].x && m[2].h == 1384);
        let g = of(Layout::Grid, 4);
        assert!(g.iter().all(|r| (r.w - g[0].w).abs() <= 1 && r.h == g[0].h) && g[0].x == g[1].x && g[2].x == g[3].x);
        assert_eq!([2, 3, 5, 6, 8].map(|n| columns(n, 2.4)), [2, 3, 3, 3, 4]);
        let s = of(Layout::Spiral, 5);
        assert!(s[1].x > s[0].x && s[2].y > s[1].y && s[2].x > s[3].x && s[3].y > s[4].y, "left, top, right, bottom: {s:?}");
        // On a screen that is higher than wide, columns are rows.
        let c = places(&room(Layout::Columns, &none, rect(0, 0, 1440, 2560)), 3);
        assert!(c.iter().all(|r| r.w == 1424) && c[1].y > c[0].y);
    }
    #[test]
    fn nobody_gets_less_than_the_least() {
        let none = Sizes::new();
        let r = room(Layout::Columns, &none, WIDE);
        let p = r.arrange(&[(0, 0), (1800, 0), (0, 0), (0, 0)]).places.into_iter().flatten().collect::<Vec<_>>();
        assert_eq!((p[1].w, p.len()), (1800, 4));
        assert!((p[0].w - p[2].w).abs() <= 1);
        is_whole(&r, &p);
        // Too much for all: as few as possible stay out, and rather a late one.
        assert_eq!(r.arrange(&[(1500, 0), (1500, 0), (1500, 0)]).places.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(r.arrange(&[(500, 0), (3000, 0), (500, 0)]).places.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(r.arrange(&[(4000, 0), (0, 0)]).places.iter().map(Option::is_some).collect::<Vec<_>>(), [false, true]);
        assert_eq!(r.arrange(&[(4000, 0)]).places, [None]);
        assert!(r.arrange(&[]).places.is_empty());
        let m = room(Layout::Main, &none, WIDE);
        assert_eq!(m.arrange(&[(0, 0), (0, 900), (0, 900)]).places.iter().flatten().count(), 2, "nor in height");
    }
    #[test]
    fn a_dragged_edge_changes_both_sides_and_only_them() {
        let none = Sizes::new();
        let least = [(0, 0); 4];
        let r = room(Layout::Columns, &none, WIDE);
        let was = places(&r, 4);
        let sizes = r.dragged(&least, 1, [0, 0, 100, 0]).unwrap();
        let now = places(&room(Layout::Columns, &sizes, WIDE), 4);
        assert_eq!((now[0], now[3], now[1].w, now[2].w), (was[0], was[3], was[1].w + 100, was[2].w - 100));
        // The same edge from the other side.
        let again = room(Layout::Columns, &sizes, WIDE).dragged(&least, 2, [-100, 0, 0, 0]).unwrap();
        assert_eq!(places(&room(Layout::Columns, &again, WIDE), 4), was);
        assert!(r.dragged(&least, 3, [0, 0, 50, 9]).is_none(), "nothing is behind the last one");
        // With another number of windows they are even, and after that as they were.
        let c = places(&room(Layout::Columns, &sizes, WIDE), 3);
        assert!((c[0].w - c[2].w).abs() <= 1);
        // Not over the least size of the other.
        let sizes = r.dragged(&[(0, 0), (0, 0), (600, 0), (0, 0)], 1, [0, 0, 5000, 0]).unwrap();
        assert_eq!(room(Layout::Columns, &sizes, WIDE).arrange(&least).places[2].unwrap().w, 600);
    }
    #[test]
    fn everybody_has_enough_unless_the_person_wants_it_otherwise() {
        // A small laptop at 125 percent.
        let (none, work) = (Sizes::new(), rect(0, 60, 1366, 708));
        let of = |sizes| Room { gap: 10, scale: 1.25, comfort: (600, 400), ..room(Layout::Main, sizes, work) };
        let widths = |r: &Room, n: usize| places(r, n).iter().map(|p| p.w).collect::<Vec<_>>();
        assert_eq!(widths(&of(&none), 2), [736, 600]);
        is_whole(&of(&none), &places(&of(&none), 2));
        // By hand it lies the same, also as the start of something else.
        let (t, ids) = (of(&none).by_hand(&[1, 2]).unwrap(), [1, 2]);
        assert_eq!(widths(&Room { made: Some((&t, &ids)), ..of(&none) }, 2), [736, 600]);
        // What was dragged stays, and is only changed as far as it has to be.
        let sizes = of(&none).dragged(&[(0, 0); 2], 0, [0, 0, 200, 0]).unwrap();
        assert_eq!(widths(&of(&sizes), 2), [936, 400]);
        let eased = of(&sizes).eased(&[(0, 0); 2]);
        assert_eq!(widths(&of(&eased), 2), [736, 600]);
        assert!(of(&none).eased(&[(0, 0); 2]).is_empty());
        // Not enough for all: as the layout has it.
        assert_eq!(widths(&Room { comfort: (700, 400), ..of(&none) }, 2), [802, 534]);
    }
    #[test]
    fn a_corner_moves_the_splits_around_it() {
        let none = Sizes::new();
        for layout in [Layout::Main, Layout::Middle, Layout::Spiral, Layout::Grid] {
            let r = room(layout, &none, WIDE);
            let (n, least) = (5, [(0, 0); 5]);
            let was = places(&r, n);
            for i in 0..n {
                for (across, by) in [(true, 60), (true, -60), (false, 40), (false, -40)] {
                    let Some(sizes) = r.grown(&least, i, across, by) else {
                        assert!(if across { was[i].w > 3000 } else { was[i].h == 1384 }, "{layout:?} {i} {across}");
                        continue;
                    };
                    let r = room(layout, &sizes, WIDE);
                    let now = places(&r, n);
                    is_whole(&r, &now);
                    let got = if across { now[i].w - was[i].w } else { now[i].h - was[i].h };
                    assert!((got - by).abs() <= 1, "{layout:?} {i} {across} {by}: {got}");
                }
            }
        }
    }
    #[test]
    fn a_layout_is_known_by_its_rows_and_columns() {
        let none = Sizes::new();
        for work in [WIDE, rect(0, 0, 1440, 2560)] {
            for layout in ALL {
                for n in 1..=6 {
                    let (r, ids) = (room(layout, &none, work), (10..10 + n).collect::<Vec<Id>>());
                    let t = r.by_hand(&ids).unwrap();
                    assert_eq!(r.order_of(&t), Some(ids.clone()), "{layout:?}");
                    // It lies just as it did.
                    let hand = Room { made: Some((&t, &ids)), ..room(Layout::Hand, &none, work) };
                    assert_eq!(hand.arrange(&vec![(0, 0); ids.len()]), r.arrange(&vec![(0, 0); ids.len()]), "{layout:?} {n}");
                }
            }
        }
        let r = room(Layout::Main, &none, WIDE);
        let t = r.by_hand(&[1, 2, 3]).unwrap();
        assert_eq!((room(Layout::Columns, &none, WIDE).order_of(&t), room(Layout::Grid, &none, WIDE).order_of(&t)), (None, None));
        assert_eq!(r.by_hand(&[]), None);
    }
    #[test]
    fn stacks_have_dragged_edges_and_least_sizes_too() {
        let none = Sizes::new();
        // 1 | (2 / 3 / 4), and 3 is minimised.
        let seen = |i: Id| i != 3;
        let mut t = room(Layout::Main, &none, WIDE).by_hand(&[1, 2, 3, 4]).unwrap();
        let ids = [1, 2, 4];
        fn of<'a>(t: &'a Tree, ids: &'a [Id], none: &'a Sizes) -> Room<'a> {
            Room { made: Some((t, ids)), ..room(Layout::Hand, none, WIDE) }
        }
        let was = places(&of(&t, &ids, &none), 3);
        is_whole(&of(&t, &ids, &none), &was);
        assert_eq!((was[1].h, was[2].h), (688, 688));
        for (key, shares) in of(&t, &ids, &none).dragged(&[(0, 0); 3], 1, [-100, 0, 0, 90]).unwrap() {
            t.cut(&path(&key), &shares, &seen);
        }
        let now = places(&of(&t, &ids, &none), 3);
        assert_eq!((now[0].w, now[1].h, now[2].h, now[1].x), (was[0].w - 100, 778, 598, was[1].x - 100));
        // It comes back with the share it had, and the others keep theirs to each other.
        let all = places(&of(&t, &[1, 2, 3, 4], &none), 4);
        is_whole(&of(&t, &[1, 2, 3, 4], &none), &all);
        assert!((all[2].h - 456).abs() <= 1 && (f64::from(all[1].h) / f64::from(all[3].h) - 778.0 / 598.0).abs() < 0.01, "{all:?}");
        // The one that needs more gets it from those in its stack, and there is an end to that.
        let least = |h| [(0, 0), (0, h), (0, 0), (0, 0)];
        let p = of(&t, &[1, 2, 3, 4], &none).arrange(&least(1000)).places;
        assert_eq!((p[1].unwrap().h, p[0]), (1000, Some(all[0])));
        let p = of(&t, &[1, 2, 3, 4], &none).arrange(&least(1250)).places;
        assert_eq!(p.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, true, false]);
    }
    #[test]
    fn sizes_from_elsewhere_cannot_break_it() {
        let bad = Sizes::from([("columns/3".into(), vec![1.0, f64::NAN, 1.0]), ("columns/2".into(), vec![1.0]), ("columns/4".into(), vec![0.0, 1.0, 1.0, 1.0])]);
        for n in 2..5 {
            let r = room(Layout::Columns, &bad, WIDE);
            is_whole(&r, &places(&r, n));
        }
    }
}
