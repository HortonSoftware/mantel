//! What is being written in a field, for programs that have one.
use crate::state::{Key, Mods};

/// Longer than anything that is written in one line.
const MOST: usize = 512;

/// Places count letters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    text: Vec<char>,
    caret: usize,
    /// The other end of what is marked.
    anchor: usize,
}

impl Line {
    pub fn new(text: &str) -> Self {
        let text: Vec<char> = text.chars().filter(|c| !c.is_control()).take(MOST).collect();
        Self { caret: text.len(), anchor: text.len(), text }
    }
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    /// From where to where it is marked.
    pub fn marked(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn insert(&mut self, text: &str) {
        let (from, to) = self.marked();
        let room = MOST - (self.text.len() - (to - from));
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).take(room).collect();
        self.caret = from + new.len();
        self.anchor = self.caret;
        self.text.splice(from..to, new);
    }
    pub fn go(&mut self, to: usize, mark: bool) {
        self.caret = to.min(self.text.len());
        if !mark {
            self.anchor = self.caret;
        }
    }
    /// True if the key was one for writing.
    pub fn key(&mut self, key: Key, m: Mods) -> bool {
        let (from, to) = self.marked();
        let some = from != to;
        match key {
            Key::Char('a') if m.ctrl => (self.anchor, self.caret) = (0, self.text.len()),
            Key::Char(c) if !m.ctrl => self.insert(&c.to_string()),
            Key::Left if some && !m.shift => self.go(from, false),
            Key::Right if some && !m.shift => self.go(to, false),
            Key::Left => self.go(self.caret.saturating_sub(1), m.shift),
            Key::Right => self.go(self.caret + 1, m.shift),
            Key::Home => self.go(0, m.shift),
            Key::End => self.go(usize::MAX, m.shift),
            Key::Backspace | Key::Delete => {
                if !some {
                    self.anchor = if key == Key::Delete { (self.caret + 1).min(self.text.len()) } else { self.caret.saturating_sub(1) };
                }
                self.insert("");
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_written_and_marked() {
        let (none, shift, ctrl) = (Mods::default(), Mods { shift: true, ..Mods::default() }, Mods { ctrl: true, ..Mods::default() });
        let mut l = Line::new("bo\u{e4}t\n");
        assert_eq!(l.text(), "bo\u{e4}t");
        l.key(Key::Left, none);
        l.key(Key::Left, shift);
        assert_eq!(l.marked(), (2, 3));
        l.key(Key::Char('a'), none);
        assert_eq!(l.text(), "boat");
        l.key(Key::Delete, none);
        l.key(Key::Delete, none);
        l.key(Key::Backspace, none);
        assert_eq!((l.text().as_str(), l.caret), ("bo", 2));
        l.key(Key::Char('a'), ctrl);
        l.insert(&"x".repeat(600));
        assert_eq!(l.text().len(), MOST);
        assert!(!l.key(Key::Char('z'), ctrl) && !l.key(Key::Tab, none));
    }
}
