//! What the person has arranged by hand: rows and columns in each other, with a window at each end and a share for each part. Windows that
//! are not to be seen just now stay in it, so that they come back to where they were.
use crate::engine::Id;
use crate::geom::Way;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// No part of a split is a split in the same direction, and none has fewer than two parts. [`Tree::of`] sees to that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Tree {
    Window(Id),
    Split { across: bool, parts: Vec<(f64, Tree)> },
}
use Tree::{Split, Window};

/// Stands for the window that is being moved while its old place is still there. No window has this handle.
const NEW: Id = Id::MIN;
type Seen<'a> = &'a dyn Fn(Id) -> bool;

/// The way beside is, and whether it is the later part.
fn way(w: Way) -> (bool, bool) {
    (matches!(w, Way::Left | Way::Right), matches!(w, Way::Right | Way::Down))
}
/// Two things beside each other, with as much for each.
fn pair(across: bool, after: bool, old: Tree) -> Tree {
    let mut parts = vec![(1.0, old)];
    parts.insert(usize::from(after), (1.0, Window(NEW)));
    Split { across, parts }
}
/// What one more part gets: as much as the others have on average. One that only changes its place in here keeps its own.
fn share(parts: &[(f64, Tree)], id: Id, seen: Seen) -> f64 {
    if let Some(own) = parts.iter().find(|p| p.1 == Window(id)) {
        return own.0;
    }
    let some: Vec<f64> = parts.iter().filter(|p| p.1.shows(seen)).map(|p| p.0).collect();
    let all = || parts.iter().map(|p| p.0).sum::<f64>() / parts.len().max(1) as f64;
    if some.is_empty() {
        all()
    } else {
        some.iter().sum::<f64>() / some.len() as f64
    }
}

impl Tree {
    fn of(across: bool, parts: Vec<(f64, Tree)>) -> Option<Tree> {
        let mut out = vec![];
        for (s, p) in parts {
            let s = if s.is_finite() && s > 1e-6 && s < 1e6 { s } else { 1.0 };
            match p {
                Split { across: a, parts } if a == across => {
                    let sum: f64 = parts.iter().map(|p| p.0).sum();
                    out.extend(parts.into_iter().map(|(x, p)| (x / sum * s, p)));
                }
                p => out.push((s, p)),
            }
        }
        if out.len() > 1 {
            return Some(Split { across, parts: out });
        }
        out.pop().map(|p| p.1)
    }
    /// One from elsewhere, made so that it can be used. Each window is in it once.
    pub fn sound(self) -> Option<Tree> {
        fn go(t: Tree, had: &mut HashSet<Id>) -> Option<Tree> {
            match t {
                Window(id) => (id != NEW && had.insert(id)).then_some(t),
                Split { across, parts } => Tree::of(across, parts.into_iter().filter_map(|(s, p)| Some((s, go(p, had)?))).collect()),
            }
        }
        go(self, &mut HashSet::new())
    }
    /// Without the windows for which this is not so. Whoever is beside them gets their room.
    pub fn keep(self, stays: Seen) -> Option<Tree> {
        match self {
            Window(id) => stays(id).then_some(self),
            Split { across, parts } => Tree::of(across, parts.into_iter().filter_map(|(s, p)| Some((s, p.keep(stays)?))).collect()),
        }
    }

    /// Both beside each other, each part as large as before compared with those of its own.
    pub fn join(self, other: Tree, across: bool) -> Tree {
        let size = |t: &Tree| {
            if let Split { across: a, parts } = t {
                if *a == across {
                    parts.len() as f64
                } else {
                    1.0
                }
            } else {
                1.0
            }
        };
        let parts = [self, other].into_iter().map(|t| (size(&t), t)).collect();
        Tree::of(across, parts).unwrap_or(Split { across, parts: vec![] })
    }

    /// As one reads them: from left to right, from top to bottom.
    pub fn ids(&self) -> Vec<Id> {
        match self {
            Window(id) => vec![*id],
            Split { parts, .. } => parts.iter().flat_map(|p| p.1.ids()).collect(),
        }
    }
    fn any(&self, f: Seen) -> bool {
        match self {
            Window(id) => f(*id),
            Split { parts, .. } => parts.iter().any(|p| p.1.any(f)),
        }
    }
    fn shows(&self, seen: Seen) -> bool {
        self.any(seen)
    }
    pub fn has(&self, id: Id) -> bool {
        self.any(&|i| i == id)
    }
    /// Whether what is right next to this window in the same split lies beside it, and not above and below. None: it is alone.
    pub fn axis(&self, id: Id) -> Option<bool> {
        let Split { across, parts } = self else { return None };
        let kid = parts.iter().find(|p| p.1.has(id))?;
        kid.1.axis(id).or(Some(*across))
    }
    pub fn each(&mut self, f: &mut dyn FnMut(&mut Id)) {
        match self {
            Window(id) => f(id),
            Split { parts, .. } => parts.iter_mut().for_each(|p| p.1.each(f)),
        }
    }
    pub fn swap(&mut self, a: Id, b: Id) {
        self.each(&mut |id| {
            *id = match *id {
                i if i == a => b,
                i if i == b => a,
                i => i,
            }
        });
    }
    pub fn even(&mut self) {
        if let Split { parts, .. } = self {
            parts.iter_mut().for_each(|p| {
                p.0 = 1.0;
                p.1.even();
            });
        }
    }
    /// Rows for columns.
    pub fn turn(&mut self) {
        if let Split { across, parts } = self {
            *across = !*across;
            parts.iter_mut().for_each(|p| p.1.turn());
        }
    }
    fn at(&mut self, path: &[usize]) -> Option<&mut Tree> {
        match (path, self) {
            ([], t) => Some(t),
            ([k, rest @ ..], Split { parts, .. }) => parts.get_mut(*k)?.1.at(rest),
            _ => None,
        }
    }
    /// Other shares for the parts that are to be seen of the split at this path. They keep together what they had together.
    pub fn cut(&mut self, path: &[usize], shares: &[f64], seen: Seen) {
        let Some(Split { parts, .. }) = self.at(path) else { return };
        let mut some: Vec<&mut (f64, Tree)> = parts.iter_mut().filter(|p| p.1.shows(seen)).collect();
        if some.len() == shares.len() {
            let k = some.iter().map(|p| p.0).sum::<f64>() / shares.iter().sum::<f64>();
            some.iter_mut().zip(shares).for_each(|(p, s)| p.0 = s * k);
        }
    }

    /// The window goes to this side of another one, from wherever it was. `seen`: which ones are to be seen. What is hidden behind the
    /// other one belongs to it, or one would not get what one sees.
    pub fn put(self, id: Id, by: Id, side: Way, seen: Seen) -> Tree {
        if by == id || !self.has(by) {
            return self;
        }
        self.add(id, by, side, &|i| i == by || i != id && seen(i)).done(id)
    }
    fn add(self, id: Id, by: Id, side: Way, seen: Seen) -> Tree {
        let (across, after) = way(side);
        let alone = |t: &Tree| !t.any(&|i| i != by && seen(i));
        let lone = alone(&self);
        match self {
            Split { across: a, mut parts } => {
                let Some(k) = parts.iter().position(|p| p.1.has(by)) else { return Split { across: a, parts } };
                if a == across && alone(&parts[k].1) {
                    let s = share(&parts, id, seen);
                    parts.insert(k + usize::from(after), (s, Window(NEW)));
                } else if lone && !parts[k].1.runs(by, across) {
                    return pair(across, after, Split { across: a, parts });
                } else {
                    let (s, kid) = parts.remove(k);
                    parts.insert(k, (s, kid.add(id, by, side, seen)));
                }
                Split { across: a, parts }
            }
            one => pair(across, after, one),
        }
    }
    /// Whether some split in this direction is on the way to a window.
    fn runs(&self, to: Id, across: bool) -> bool {
        let Split { across: a, parts } = self else { return false };
        *a == across || parts.iter().any(|p| p.1.has(to) && p.1.runs(to, across))
    }
    /// The old place goes, and the new one is the window's.
    fn done(self, id: Id) -> Tree {
        let mut t = self.keep(&|i| i != id).unwrap_or(Window(id));
        t.each(&mut |i| *i = if *i == NEW { id } else { *i });
        t
    }
    /// The window goes to this side of all others, from wherever it was.
    pub fn outer(self, id: Id, side: Way, seen: Seen) -> Tree {
        let (across, after) = way(side);
        let new = match self {
            Split { across: a, mut parts } if a == across => {
                let s = share(&parts, id, &|i| i != id && seen(i));
                parts.insert(if after { parts.len() } else { 0 }, (s, Window(NEW)));
                Split { across: a, parts }
            }
            t => pair(across, after, t),
        };
        new.done(id)
    }
    /// Out of the stack that the window is in, and behind it. `across`: how the parts of a stack lie. None: it is in none.
    pub fn out(mut self, id: Id, across: bool, seen: Seen) -> Option<Tree> {
        let others = |i: Id| i != id && seen(i);
        let (mut at, mut path, mut stack) = (&self, vec![], None);
        while let Split { across: a, parts } = at {
            let k = parts.iter().position(|p| p.1.has(id))?;
            if *a == across && parts.iter().enumerate().any(|(i, p)| i != k && p.1.shows(&others)) {
                stack = Some(path.clone());
            }
            path.push(k);
            at = &parts[k].1;
        }
        match stack?.split_last() {
            None => Some(pair(!across, true, self).done(id)),
            Some((k, above)) => {
                // Around a stack there is always a split in the other direction.
                let Some(Split { parts, .. }) = self.at(above) else { return None };
                let s = share(parts, id, &others);
                parts.insert(k + 1, (s, Window(NEW)));
                Some(self.done(id))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn all(_: Id) -> bool {
        true
    }
    /// `1 | (2 / 3)`: 1 is beside a stack of 2 and 3.
    pub fn text(t: &Tree) -> String {
        match t {
            Window(id) => id.to_string(),
            Split { across, parts } => {
                let kids: Vec<String> = parts.iter().map(|p| if let Split { .. } = p.1 { format!("({})", text(&p.1)) } else { text(&p.1) }).collect();
                kids.join(if *across { " | " } else { " / " })
            }
        }
    }
    fn columns(n: Id) -> Tree {
        Tree::of(true, (1..=n).map(|i| (1.0, Window(i))).collect()).unwrap()
    }
    fn shares(t: &Tree) -> Vec<f64> {
        let Split { parts, .. } = t else { return vec![] };
        let sum: f64 = parts.iter().map(|p| p.0).sum();
        parts.iter().map(|p| (p.0 / sum * 1000.0).round() / 1000.0).collect()
    }

    #[test]
    fn a_window_goes_to_the_side_where_it_is_put() {
        let t = columns(3);
        let put = |t: &Tree, id, by, side| text(&t.clone().put(id, by, side, &all));
        assert_eq!(put(&t, 4, 2, Way::Down), "1 | (2 / 4) | 3");
        assert_eq!(put(&t, 4, 2, Way::Up), "1 | (4 / 2) | 3");
        assert_eq!((put(&t, 4, 2, Way::Left), put(&t, 1, 3, Way::Right)), ("1 | 4 | 2 | 3".into(), "2 | 3 | 1".into()));
        assert_eq!(put(&t, 1, 3, Way::Up), "2 | (1 / 3)");
        // More than two, and in each other.
        let t = t.put(4, 2, Way::Down, &all).put(5, 4, Way::Down, &all);
        assert_eq!(text(&t), "1 | (2 / 4 / 5) | 3");
        assert_eq!(put(&t, 6, 4, Way::Right), "1 | (2 / (4 | 6) / 5) | 3");
        assert_eq!((put(&t, 5, 2, Way::Up), put(&t, 5, 3, Way::Down)), ("1 | (5 / 2 / 4) | 3".into(), "1 | (2 / 4) | (3 / 5)".into()));
        // The last one that leaves a stack leaves none behind.
        assert_eq!(put(&columns(2).put(2, 1, Way::Down, &all), 2, 1, Way::Right), "1 | 2");
        assert_eq!((put(&t, 2, 2, Way::Down), put(&t, 7, 99, Way::Down)), (text(&t), text(&t)), "nothing to do");
    }
    #[test]
    fn at_the_edge_of_the_screen_it_has_the_full_height() {
        let t = columns(2).put(3, 1, Way::Down, &all);
        let outer = |t: &Tree, id, side| text(&t.clone().outer(id, side, &all));
        assert_eq!((outer(&t, 4, Way::Left), outer(&t, 3, Way::Right), outer(&t, 1, Way::Left)), ("4 | (1 / 3) | 2".into(), "1 | 2 | 3".into(), "1 | 3 | 2".into()));
        let one = columns(2).put(2, 1, Way::Down, &all);
        assert_eq!((outer(&one, 3, Way::Right), outer(&one, 2, Way::Left)), ("(1 / 2) | 3".into(), "2 | 1".into()));
        assert_eq!(outer(&Window(1), 1, Way::Left), "1");
    }
    #[test]
    fn the_room_of_one_that_goes_is_for_those_in_its_stack() {
        let mut t = columns(3).put(4, 2, Way::Down, &all).put(5, 4, Way::Down, &all);
        t.cut(&[], &[0.5, 0.25, 0.25], &all);
        t.cut(&[1], &[0.6, 0.2, 0.2], &all);
        let less = t.clone().keep(&|i| i != 2).unwrap();
        assert_eq!((text(&less), shares(&less)), ("1 | (4 / 5) | 3".into(), vec![0.5, 0.25, 0.25]));
        let Split { parts, .. } = &less else { panic!() };
        assert_eq!(shares(&parts[1].1), [0.5, 0.5]);
        assert_eq!(text(&less.keep(&|i| i != 4).unwrap()), "1 | 5 | 3");
        assert_eq!(t.clone().keep(&|_| false), None);
        // Within a split it keeps its share, and another one gets as much as the others have.
        assert_eq!(shares(&columns(3).put(1, 3, Way::Right, &all)), [0.333; 3]);
        t = t.put(1, 3, Way::Right, &all);
        assert_eq!((text(&t), shares(&t)), ("(2 / 4 / 5) | 3 | 1".into(), vec![0.25, 0.25, 0.5]));
        // Only those that one sees share anew. The one that is away has what it had.
        t.cut(&[], &[0.2, 0.8], &|i| i != 3);
        assert_eq!(shares(&t), [0.15, 0.25, 0.6]);
    }
    #[test]
    fn one_gets_what_one_sees_although_others_are_hidden() {
        // 3 is minimised, so 2 looks like a column.
        let t = columns(2).put(3, 2, Way::Down, &all);
        let seen = |i: Id| i != 3;
        let put = |id, side| t.clone().put(id, 2, side, &seen);
        assert_eq!((text(&put(4, Way::Right)), text(&put(4, Way::Up)), text(&put(4, Way::Down))), ("1 | (2 / 3) | 4".into(), "1 | (4 / 2 / 3)".into(), "1 | (2 / 4 / 3)".into()));
        assert_eq!(text(&columns(2).put(2, 1, Way::Down, &all).put(4, 1, Way::Left, &|i| i != 2)), "4 | (1 / 2)");
    }
    #[test]
    fn out_of_a_stack_it_stands_beside_it() {
        let t = columns(2).put(3, 1, Way::Down, &all);
        let out = |t: &Tree, id| t.clone().out(id, false, &all).map(|t| text(&t));
        assert_eq!((out(&t, 3), out(&t, 1), out(&t, 2)), (Some("1 | 3 | 2".into()), Some("3 | 1 | 2".into()), None));
        assert_eq!(out(&columns(2).put(2, 1, Way::Down, &all), 1), Some("2 | 1".into()));
        let deep = t.put(4, 3, Way::Right, &all);
        assert_eq!((text(&deep), out(&deep, 4)), ("(1 / (3 | 4)) | 2".into(), Some("(1 / 3) | 4 | 2".into())));
        assert_eq!(columns(2).put(3, 1, Way::Down, &all).out(1, false, &|i| i != 3), None, "nobody sees that stack");
    }
    #[test]
    fn what_comes_from_elsewhere_is_made_sound() {
        let read = |s: &str| serde_json::from_str::<Tree>(s).unwrap().sound();
        let t = read(r#"{"across":true,"parts":[[1,7],[0.5,{"across":false,"parts":[[1,8],[1,9]]}]]}"#).unwrap();
        assert_eq!((text(&t), shares(&t)), ("7 | (8 / 9)".into(), vec![0.667, 0.333]));
        assert_eq!(read(&serde_json::to_string(&t).unwrap()), Some(t));
        let odd = read(r#"{"across":true,"parts":[[-1,7],[0,{"across":true,"parts":[[1,7],[1,9]]}],[1,{"across":false,"parts":[]}],[1,{"across":false,"parts":[[1,5]]}]]}"#).unwrap();
        assert_eq!((text(&odd), shares(&odd)), ("7 | 9 | 5".into(), vec![0.333; 3]));
        assert_eq!(read(r#"{"across":true,"parts":[]}"#), None);
        let mut t = columns(2).put(3, 1, Way::Down, &all);
        t.turn();
        assert_eq!((text(&t), t.axis(1), t.axis(2)), ("(1 | 3) / 2".into(), Some(true), Some(false)));
        t.swap(1, 2);
        assert_eq!((t.ids(), Window(1).axis(1)), (vec![2, 3, 1], None));
    }
}
