//! Glyphs by plain names. A module that names one from a newer version gets a neutral dot.
use mantel_protocol::glyph::find;
/// The names and their signs. The bar has the same ones.
pub use mantel_protocol::glyph::GLYPHS as NAMES;

/// A sign of the icon font of Windows, or the dot that stands for an unknown name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph(pub(crate) Option<char>);

impl Glyph {
    pub const DOT: Glyph = Glyph(None);
    /// Nothing, for a button whose picture the view paints itself.
    pub const BLANK: Glyph = Glyph(Some(' '));
    pub fn named(name: &str) -> Glyph {
        Glyph(find(name))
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_glyph_nobody_knows_is_a_dot() {
        assert!(Glyph::named("camera").known());
        assert_eq!(Glyph::named("from-a-newer-version"), Glyph::DOT);
    }
}
