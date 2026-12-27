//! What Start is still looking for, and what it says about it: at once when it begins, no longer than needed, and never blinking while
//! somebody types.
use crate::search::fold;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// So many files are enough; one more than there are rows.
pub const FILES: usize = 8;

/// The list of files that Windows keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Index {
    #[default]
    Good,
    /// It is being made, so something may be missing.
    Building,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Searching,
    Nothing,
    Building,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looking {
    files: bool,
    modules: BTreeSet<String>,
    /// It has only just begun. An answer that comes at once would otherwise make the line blink with every letter.
    fresh: bool,
    /// It takes long enough to be told to somebody who only listens.
    slow: bool,
    /// Files were looked for, and all that there is to say about them has come. Without that nobody can say that there are none.
    told: bool,
    index: Index,
    begun: Option<Instant>,
}
/// What comes within this time after a letter came with it, as far as anybody can see.
const WITH_IT: Duration = Duration::from_millis(150);
impl Looking {
    /// Another text: `files` and these modules are asked for it.
    pub fn begin(&mut self, files: bool, modules: impl IntoIterator<Item = String>) {
        let modules: BTreeSet<String> = modules.into_iter().collect();
        let fresh = files || !modules.is_empty();
        *self = Looking { files, modules, fresh, slow: false, told: false, index: self.index, begun: Some(Instant::now()) };
    }
    pub fn files(&mut self, last: bool, index: Index) {
        self.files &= !last;
        self.told |= last;
        self.index = index;
    }
    pub fn module(&mut self, id: &str) {
        self.modules.remove(id);
    }
    fn busy(&self) -> bool {
        self.files || !self.modules.is_empty()
    }
    /// It has gone on for a moment, and the second time for so long that nobody is waited for any more. Whether it goes on.
    pub fn settle(&mut self) -> bool {
        if self.slow {
            self.files = false;
            self.modules.clear();
        }
        self.fresh = false;
        self.slow = self.busy();
        self.slow
    }
    /// Whether somebody may already have made up their mind about what they see.
    pub fn late(&self) -> bool {
        !self.fresh || self.begun.is_none_or(|t| t.elapsed() > WITH_IT)
    }
    /// The line that it searches is there in any case, so nobody takes what they see for all there is.
    pub fn fresh(&self) -> bool {
        self.fresh
    }
    pub fn slow(&self) -> bool {
        self.slow && self.busy()
    }
    /// `found`: something on this computer goes by the text.
    pub fn say(&self, found: bool) -> Option<Say> {
        if self.busy() || self.fresh {
            return Some(Say::Searching);
        }
        (self.told && !found).then_some(match self.index {
            Index::Good => Say::Nothing,
            Index::Building => Say::Building,
            Index::Off => Say::Off,
        })
    }
}

/// Whether every word that was typed begins one in this name, as the index has it, and those with signs are in it as they are.
pub fn begins(query: &str, name: &str) -> bool {
    signs(query, name) && words(query, name)
}
/// The index knows no signs: asked for `c#` it finds all that begins with `c`.
pub fn signs(query: &str, name: &str) -> bool {
    let plain = |s: &str| s.chars().map(fold).collect::<String>();
    let mut some = query.split_whitespace().map(|w| w.trim_matches('"')).filter(|w| w.contains(|c: char| !c.is_alphanumeric())).peekable();
    some.peek().is_none() || {
        let name = plain(name);
        some.all(|w| name.contains(&plain(w)))
    }
}
fn words(query: &str, name: &str) -> bool {
    let split = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().map(fold).collect::<String>()).collect::<Vec<_>>();
    let (typed, words) = (split(query), split(name));
    !typed.is_empty() && typed.iter().all(|t| words.iter().any(|w| w.starts_with(t.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn two() -> [String; 2] {
        ["a", "b"].map(String::from)
    }
    #[test]
    fn it_says_so_at_once_and_does_not_blink() {
        let mut l = Looking::default();
        assert_eq!(l.say(false), None, "nothing was asked");
        l.begin(true, two());
        assert_eq!(l.say(true), Some(Say::Searching));
        l.files(true, Index::Good);
        l.module("a");
        l.module("b");
        assert_eq!(l.say(true), Some(Say::Searching), "all came at once, and the next letter comes soon");
        assert!(!l.settle());
        assert_eq!((l.say(true), l.say(false)), (None, Some(Say::Nothing)));
        l.begin(false, []);
        assert_eq!(l.say(false), None, "one letter asks nobody");
    }
    #[test]
    fn whoever_is_late_counts_and_whoever_never_comes_does_not() {
        let mut l = Looking::default();
        l.begin(true, two());
        l.files(false, Index::Good);
        assert!(l.settle() && l.slow());
        l.files(true, Index::Good);
        l.module("a");
        assert_eq!((l.say(false), l.slow()), (Some(Say::Searching), true));
        assert!(!l.settle(), "the second time it is over");
        assert_eq!((l.say(false), l.slow()), (Some(Say::Nothing), false));
    }
    #[test]
    fn nobody_says_that_there_are_no_files_who_has_not_looked() {
        let mut l = Looking::default();
        // They are switched off, and only modules search.
        l.begin(false, two());
        l.module("a");
        l.module("b");
        l.settle();
        assert_eq!(l.say(false), None);
        // The index never answers.
        l.begin(true, []);
        assert!(l.settle() && !l.settle());
        assert_eq!(l.say(false), None);
    }
    #[test]
    fn an_index_that_is_no_help_is_named_only_when_nothing_was_found() {
        let mut l = Looking::default();
        for (index, say) in [(Index::Off, Say::Off), (Index::Building, Say::Building)] {
            l.begin(true, []);
            l.files(true, index);
            l.settle();
            assert_eq!((l.say(false), l.say(true)), (Some(say), None));
        }
    }
    #[test]
    fn a_name_begins_as_in_the_index() {
        for (q, name, yes) in [
            ("fold", "m9-folder", true),
            ("old", "m9-folder", false),
            ("mar inv", "Invoice March.pdf", true),
            ("zrodlo", "Źródło.txt", true),
            ("-", "a-b", false),
            ("invoice.p", "invoice.pdf", true),
            ("c#", "cat.jpg", false),
            ("c++", "c++ notes.txt", true),
            ("a/b", "a b", false),
            ("\"mar inv\"", "Invoice March.pdf", true),
        ] {
            assert_eq!(begins(q, name), yes, "{q} {name}");
        }
    }
}
