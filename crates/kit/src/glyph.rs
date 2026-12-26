//! Glyphs by plain names. A module that names one from a newer version gets a neutral dot.

/// A sign of the icon font of Windows, or the dot that stands for an unknown name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph(pub(crate) Option<char>);

impl Glyph {
    pub const DOT: Glyph = Glyph(None);
    pub fn named(name: &str) -> Glyph {
        Glyph(NAMES.iter().find(|n| n.0 == name).map(|n| n.1))
    }
    pub fn known(&self) -> bool {
        self.0.is_some()
    }
}
impl From<&str> for Glyph {
    fn from(name: &str) -> Self {
        Self::named(name)
    }
}

/// Names only ever get added: modules rely on them.
pub const NAMES: &[(&str, char)] = &[
    ("back", '\u{e72b}'),
    ("bell", '\u{ea8f}'),
    ("bluetooth", '\u{e702}'),
    ("brush", '\u{e771}'),
    ("calendar", '\u{e787}'),
    ("camera", '\u{e722}'),
    ("check", '\u{e73e}'),
    ("chevron-down", '\u{e70d}'),
    ("chevron-left", '\u{e76b}'),
    ("chevron-right", '\u{e76c}'),
    ("chevron-up", '\u{e70e}'),
    ("clock", '\u{e823}'),
    ("close", '\u{e711}'),
    ("copy", '\u{e8c8}'),
    ("crop", '\u{e7a8}'),
    ("download", '\u{e896}'),
    ("edit", '\u{e70f}'),
    ("error", '\u{e783}'),
    ("file", '\u{e8a5}'),
    ("folder", '\u{e8b7}'),
    ("globe", '\u{e774}'),
    ("home", '\u{e80f}'),
    ("info", '\u{e946}'),
    ("keyboard", '\u{e765}'),
    ("link", '\u{e71b}'),
    ("lock", '\u{e72e}'),
    ("mail", '\u{e715}'),
    ("maximise", '\u{e922}'),
    ("microphone", '\u{e720}'),
    ("minimise", '\u{e921}'),
    ("minus", '\u{e738}'),
    ("more", '\u{e712}'),
    ("mouse", '\u{e962}'),
    ("mute", '\u{e74f}'),
    ("next", '\u{e893}'),
    ("open", '\u{e8a7}'),
    ("pause", '\u{e769}'),
    ("person", '\u{e77b}'),
    ("phone", '\u{e8ea}'),
    ("picture", '\u{e8b9}'),
    ("pin", '\u{e718}'),
    ("play", '\u{e768}'),
    ("plus", '\u{e710}'),
    ("previous", '\u{e892}'),
    ("record", '\u{e7c8}'),
    ("redo", '\u{e7a6}'),
    ("refresh", '\u{e72c}'),
    ("restore", '\u{e923}'),
    ("save", '\u{e74e}'),
    ("search", '\u{e721}'),
    ("send", '\u{e724}'),
    ("settings", '\u{e713}'),
    ("share", '\u{e72d}'),
    ("sound", '\u{e767}'),
    ("star", '\u{e734}'),
    ("stop", '\u{e71a}'),
    ("sun", '\u{e706}'),
    ("timer", '\u{e916}'),
    ("trash", '\u{e74d}'),
    ("undo", '\u{e7a7}'),
    ("upload", '\u{e898}'),
    ("video", '\u{e714}'),
    ("warning", '\u{e7ba}'),
    ("wifi", '\u{e701}'),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glyph_names_are_sorted_and_unique() {
        assert!(NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(Glyph::named("camera").known());
        assert_eq!(Glyph::named("from-a-newer-version"), Glyph::DOT);
    }
}
