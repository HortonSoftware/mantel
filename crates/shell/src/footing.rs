//! Where the keyboard is on a page, said so that it can be found again when the places have new numbers.
use crate::surface::Place;

/// A place of a page in reading order, as far as this goes.
#[derive(Clone, Copy, Debug)]
pub struct Stop {
    pub place: Place,
    /// The row of a module that it belongs to, or 0.
    pub row: u64,
    /// The keyboard stops there; the others are only to be read.
    pub stops: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footing {
    place: Place,
    row: u64,
    /// How many places of the same row come before it. Not its name: that changes with what a button does.
    nth: usize,
    /// A screen reader went to something that is only to be read.
    reads: bool,
}
impl Footing {
    pub fn of(place: Place, all: &[Stop]) -> Footing {
        let here = all.iter().find(|s| s.place == place);
        let row = here.map_or(0, |s| s.row);
        let nth = all.iter().take_while(|s| s.place != place).filter(|s| s.row == row).count();
        Footing { place, row, nth, reads: here.is_some_and(|s| !s.stops) }
    }
    pub fn row(&self) -> u64 {
        self.row
    }
    /// The same place of the same row, wherever that is now.
    fn found(&self, all: &[Stop]) -> Option<Place> {
        let own: Vec<&Stop> = all.iter().filter(|s| self.row != 0 && s.row == self.row).collect();
        let same = own.get(self.nth).filter(|s| s.stops || self.reads);
        // A row can have fewer places than before, or one that does nothing any more.
        let near = || own.iter().enumerate().filter(|s| s.1.stops).min_by_key(|s| s.0.abs_diff(self.nth)).map(|s| s.1);
        same.or_else(near).map(|s| s.place)
    }
    /// The stop with the nearest number, in the same part of the page.
    fn near(&self, all: &[Stop]) -> Option<Place> {
        let (part, no) = self.place.within()?;
        let far = |s: &Stop| s.place.within().filter(|w| s.stops && w.0 == part).map(|w| (w.1.abs_diff(no), s.place));
        all.iter().filter_map(far).min_by_key(|f| f.0).map(|f| f.1)
    }
    /// Where the keyboard is after a repaint. `renumbered`: another part scrolls there now, so a number alone says nothing.
    /// `same_name`: what has the old number is called as before.
    pub fn after(&self, all: &[Stop], renumbered: bool, same_name: bool) -> Option<Place> {
        if self.row != 0 {
            // Without its row the next one has its number, so that one can be archived after another.
            return self.found(all).or_else(|| self.near(all).filter(|_| !renumbered));
        }
        all.iter().any(|s| s.place == self.place && (!renumbered || same_name)).then_some(self.place)
    }
    /// Where it is when its list is there again.
    pub fn back(&self, all: &[Stop]) -> Option<Place> {
        self.found(all).or_else(|| self.near(all))
    }
}

/// A mail opens in the place of its list, and the keyboard goes on from its row when the list comes back.
#[derive(Clone, Copy, Debug, Default)]
pub struct Way {
    /// What is on show has a way back.
    away: bool,
    left: Option<Footing>,
}
impl Way {
    /// After a repaint. `lost`: where the keyboard was, if that is gone. Returns what to look for now.
    pub fn after(&mut self, lost: Option<Footing>, away: bool) -> Option<Footing> {
        let was = std::mem::replace(&mut self.away, away);
        if !away {
            return self.left.take();
        }
        if !was {
            self.left = lost.filter(|s| s.row != 0);
        }
        None
    }
    /// The pointer was used, so nobody is waiting there.
    pub fn forget(&mut self) {
        self.left = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of three places each in one part, below a heading. Those in `still` only have one that does something.
    fn list(part: usize, rows: &[u64], still: &[u64]) -> Vec<Stop> {
        let head = Stop { place: Place::body(part, 0), row: 0, stops: false };
        let of = |(i, row): (usize, u64)| (0..3).map(move |n| (Place::body(part, 1 + i * 3 + n), row, n));
        let all = rows.iter().copied().enumerate().flat_map(of).map(|(place, row, n)| Stop { place, row, stops: n == 1 || !still.contains(&row) });
        std::iter::once(head).chain(all).collect()
    }
    fn at(part: usize, row: usize, n: usize) -> Place {
        Place::body(part, 1 + row * 3 + n)
    }

    #[test]
    fn the_keyboard_stays_on_its_row_when_others_come_and_go() {
        let on = Footing::of(at(0, 2, 2), &list(0, &[11, 12, 13], &[]));
        // A new mail at the top, and the same number is a button of another one.
        assert_eq!(on.after(&list(0, &[10, 11, 12, 13], &[]), false, false), Some(at(0, 3, 2)));
        assert_eq!(on.after(&list(0, &[13, 11, 12], &[]), false, true), Some(at(0, 0, 2)), "whatever has the old number is called");
        // Archived: the next one, or the last one there is.
        assert_eq!(on.after(&list(0, &[11, 12, 14], &[]), false, false), Some(at(0, 2, 2)));
        assert_eq!(on.after(&list(0, &[11, 12], &[]), false, false), Some(at(0, 1, 2)));
        assert_eq!(on.after(&[], false, false), None);
        // Another part comes before this one.
        let both: Vec<Stop> = list(0, &[21, 22], &[]).into_iter().chain(list(1, &[11, 13], &[])).collect();
        assert_eq!(on.after(&both, true, false), Some(at(1, 1, 2)));
    }
    #[test]
    fn the_keyboard_stays_on_the_box_of_a_task() {
        let (open, done) = (list(0, &[7, 8], &[]), list(0, &[7, 8], &[8]));
        let on = Footing::of(at(0, 1, 1), &open);
        assert_eq!(on.after(&done, false, true), Some(at(0, 1, 1)));
        assert_eq!(Footing::of(at(0, 1, 1), &done).after(&open, false, true), Some(at(0, 1, 1)), "and when the tick is taken back");
        // Its title does nothing any more, but a screen reader may read it.
        assert_eq!(Footing::of(at(0, 1, 0), &open).after(&done, false, true), Some(at(0, 1, 1)));
        assert_eq!(Footing::of(at(0, 1, 0), &done).after(&done, false, true), Some(at(0, 1, 0)));
    }
    #[test]
    fn a_place_without_a_row_goes_by_its_number_and_its_name() {
        let all = list(0, &[0, 0], &[]);
        let on = Footing::of(at(0, 1, 0), &all);
        assert_eq!([on.after(&all, false, false), on.after(&all, true, true), on.after(&all, true, false)], [Some(at(0, 1, 0)), Some(at(0, 1, 0)), None]);
        assert_eq!(on.after(&list(0, &[0], &[]), false, true), None);
    }
    #[test]
    fn back_from_a_mail_the_keyboard_is_where_it_was() {
        let inbox = list(0, &[11, 12, 13], &[]);
        let on = Footing::of(at(0, 1, 0), &inbox);
        let mail = list(0, &[31, 32], &[]);
        assert_eq!(on.after(&mail, true, true), None, "a mail has its own rows");
        let mut way = Way::default();
        assert_eq!(way.after(Some(on), true), None);
        // In the mail the keyboard goes about, and another mail may take its place.
        assert_eq!(way.after(None, true), None);
        assert_eq!(way.after(Some(Footing::of(at(0, 0, 0), &mail)), true), None);
        let to = way.after(Some(Footing::of(at(0, 1, 1), &mail)), false).unwrap();
        assert_eq!(to.back(&list(0, &[10, 11, 12, 13], &[])), Some(at(0, 2, 0)));
        assert_eq!(to.back(&list(0, &[11, 13], &[])), Some(at(0, 1, 0)), "archived there: the next one");
        assert_eq!(way.after(None, false), None, "once");
        // The pointer has been used since.
        way.after(Some(on), true);
        way.forget();
        assert_eq!(way.after(None, false), None);
    }
}
