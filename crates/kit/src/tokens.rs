//! Every size, colour and movement by the part it plays. Controls name a role and never a number, so a change here reaches all
//! windows, and light, dark, high contrast and larger text need no code of their own in a view.
use smooth_compose::{Align, TextStyle};
use smooth_motion::{Motion, Spring};
use smooth_shapes::color::{rgb, Color, Palette};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    /// One number or word that is the point of the window.
    Display,
    Title,
    Heading,
    /// The first line of a row, and what stands on buttons.
    Strong,
    Body,
    /// Above a group of things.
    Label,
    Caption,
}

/// Text and glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Text,
    Dim,
    /// Placeholders. Too weak for anything that has to be read.
    Faint,
    Disabled,
    Accent,
    OnAccent,
    /// On the chosen part of a choice.
    OnRaised,
    OnDanger,
    Good,
    Warn,
    Bad,
}

/// What things are made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Card,
    /// Buttons, and the empty part of sliders and switches.
    Track,
    /// What fields and choices lie in.
    Well,
    Raised,
    Accent,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// Between lines that belong together.
    Hair,
    /// Between a glyph and its word, between buttons.
    Tight,
    Gap,
    /// From the edge of a window or card to what is in it.
    Edge,
    /// Between groups.
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    Popup,
    Card,
    Control,
    /// Inside a control.
    Inner,
    /// As round as it can be.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Height {
    Small,
    Control,
    Choice,
    Field,
    MenuLine,
    Row,
    /// A row with a second line.
    TallRow,
    TitleBar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Knobs, the chosen part, the ring and the light under the pointer.
    Glide,
    Scroll,
    Popup,
    Press,
}

/// The colours of a contrast theme. They are the person's own and are used as they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contrast {
    pub text: Color,
    pub window: Color,
    pub highlight: Color,
    pub on_highlight: Color,
    pub disabled: Color,
}

impl Contrast {
    /// The theme "Night sky" or its like, for pictures and tests.
    pub fn sample() -> Self {
        Self { text: Color::WHITE, window: Color::BLACK, highlight: rgb(0x1aebff), on_highlight: Color::BLACK, disabled: rgb(0x3ff23f) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub palette: Palette,
    pub contrast: Option<Contrast>,
    /// "Text size" in the settings of Windows, 1 to 2.25. The scale of the screen comes on top and is not known here.
    pub text_scale: f32,
    pub motion: Motion,
    /// How round corners are, from 0 to 100. At 0 they are square.
    pub corners: u8,
}

impl Tokens {
    pub fn new(dark: bool, accent: Color) -> Self {
        Self { palette: Palette::new(dark, accent, 0.72), contrast: None, text_scale: 1.0, motion: Motion::default(), corners: 100 }
    }
    pub fn with_contrast(self, c: Contrast) -> Self {
        let mut p = self.palette;
        p.dark = c.window.luminance() < 0.5;
        (p.text, p.dim, p.faint) = (c.text, c.text, c.text);
        (p.card, p.track, p.well, p.solid) = (c.window, c.window, c.window, c.window);
        p.tint = (c.window, c.window);
        (p.raised, p.accent, p.on_accent) = (c.highlight, c.highlight, c.on_highlight);
        (p.line, p.rim, p.glow) = (c.text, (c.text, c.text), Color::WHITE.alpha(0.0));
        (p.good, p.warn, p.bad) = (c.text, c.text, c.text);
        Self { palette: p, contrast: Some(c), ..self }
    }
    pub fn with_text_scale(self, k: f32) -> Self {
        Self { text_scale: k.clamp(1.0, 2.25), ..self }
    }

    pub fn ink(&self, i: Ink) -> Color {
        let p = &self.palette;
        match (i, &self.contrast) {
            (Ink::Disabled, Some(c)) => c.disabled,
            (Ink::OnRaised, Some(c)) => c.on_highlight,
            // Danger has no colour of its own in a contrast theme; its button is an ordinary one.
            (Ink::OnDanger, Some(c)) => c.text,
            // The highlight is only promised to be readable under its own text.
            (Ink::Accent, Some(c)) => c.text,
            (Ink::Text | Ink::OnRaised, _) => p.text,
            (Ink::Dim, _) => p.dim,
            (Ink::Faint | Ink::Disabled, None) => p.faint,
            (Ink::Faint, _) => p.faint,
            (Ink::Accent, None) => p.accent,
            (Ink::OnAccent, _) => p.on_accent,
            (Ink::OnDanger, None) => on(p.bad),
            (Ink::Good, _) => p.good,
            (Ink::Warn, _) => p.warn,
            (Ink::Bad, _) => p.bad,
        }
    }
    pub fn fill(&self, f: Fill) -> Color {
        let p = &self.palette;
        match f {
            Fill::Card => p.card,
            Fill::Track => p.track,
            Fill::Well => p.well,
            Fill::Raised => p.raised,
            Fill::Accent => p.accent,
            Fill::Danger => self.contrast.map_or(p.bad, |c| c.window),
        }
    }
    /// In a contrast theme surfaces look alike, so a line has to say where they end.
    pub fn edge(&self, f: Fill) -> Option<Color> {
        self.contrast.filter(|_| !matches!(f, Fill::Raised | Fill::Accent)).map(|c| c.text)
    }
    /// The light under the pointer, and how thick its outline is; 0 is a filled one.
    pub fn glow(&self) -> (Color, f32) {
        match self.contrast {
            Some(c) => (c.highlight, 2.0),
            None => (self.palette.glow, 0.0),
        }
    }
    /// In a contrast theme it has to show on the highlight as well.
    pub fn ring(&self) -> Color {
        self.contrast.map_or(self.palette.accent, |c| c.text)
    }

    /// Size and weight, with the text size of Windows in it.
    pub fn font(&self, t: Type) -> (f32, u16) {
        let (size, weight) = match t {
            Type::Display => (28.0, 600),
            Type::Title => (18.0, 600),
            Type::Heading => (14.0, 600),
            Type::Strong => (13.0, 600),
            Type::Body => (13.0, 400),
            Type::Label => (12.0, 600),
            Type::Caption => (12.0, 400),
        };
        // What is large already need not grow as much; that is how Windows does it too.
        let k = if size > 16.0 { 1.0 + (self.text_scale - 1.0) * 0.6 } else { self.text_scale };
        (size * k, weight)
    }
    pub fn style(&self, t: Type, i: Ink) -> TextStyle {
        let (size, weight) = self.font(t);
        TextStyle { size, weight, align: Align::Left, color: self.ink(i), wrap: false }
    }
    /// The height of one line.
    pub fn line(&self, t: Type) -> f32 {
        (self.font(t).0 * 1.36).ceil()
    }
    /// Glyphs beside text grow with it.
    pub fn glyph(&self) -> f32 {
        15.0 * self.text_scale.min(1.75)
    }
    pub fn space(&self, s: Space) -> f32 {
        match s {
            Space::Hair => 4.0,
            Space::Tight => 8.0,
            Space::Gap => 12.0,
            Space::Edge => 16.0,
            Space::Wide => 24.0,
        }
    }
    pub fn corner(&self, c: Corner) -> f32 {
        match c {
            Corner::Popup => self.round(16.0),
            Corner::Card => self.round(14.0),
            Corner::Control => self.round(12.0),
            Corner::Inner => self.round(9.0),
            // Switches and tracks are round by what they are.
            Corner::Full => 1e4,
        }
    }
    /// A radius that is no role, as round as the person wants it.
    pub fn round(&self, radius: f32) -> f32 {
        radius * self.corners as f32 / 100.0
    }
    /// Never less than what the text in it needs.
    pub fn height(&self, h: Height) -> f32 {
        let one = |t: Type, pad: f32| self.line(t) + pad;
        match h {
            Height::Small => one(Type::Caption, 8.0).max(28.0),
            Height::Control => one(Type::Strong, 12.0).max(34.0),
            Height::Choice => one(Type::Strong, 14.0).max(36.0),
            Height::Field => one(Type::Body, 16.0).max(40.0),
            Height::MenuLine => one(Type::Body, 12.0).max(32.0),
            Height::Row => one(Type::Body, 18.0).max(42.0),
            Height::TallRow => (self.line(Type::Strong) + self.line(Type::Caption) + 14.0).max(50.0),
            Height::TitleBar => one(Type::Strong, 18.0).max(42.0),
        }
    }
    /// `None`: at once.
    pub fn spring(&self, m: Move) -> Option<Spring> {
        match m {
            Move::Glide => self.motion.follow(),
            Move::Scroll => self.motion.retreat(),
            Move::Popup => self.motion.panel(),
            Move::Press => self.motion.feedback(),
        }
    }
    pub fn time(&self, m: Move) -> Duration {
        match m {
            Move::Popup => self.motion.popover(),
            _ => self.motion.content_out(),
        }
    }
}

/// Black or white, whichever can be read better.
fn on(c: Color) -> Color {
    let ink = rgb(0x101014);
    if c.contrast(ink) >= c.contrast(Color::WHITE) {
        ink
    } else {
        Color::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::color::vivid;

    /// `c` as it looks on an opaque ground.
    fn over(c: Color, ground: Color) -> Color {
        ground.mix(c.alpha(1.0), c.a).alpha(1.0)
    }
    const TYPES: [Type; 7] = [Type::Display, Type::Title, Type::Heading, Type::Strong, Type::Body, Type::Label, Type::Caption];
    const HEIGHTS: [Height; 8] = [Height::Small, Height::Control, Height::Choice, Height::Field, Height::MenuLine, Height::Row, Height::TallRow, Height::TitleBar];

    #[test]
    fn tokens_can_be_read_on_every_surface() {
        for hue in (0..360).step_by(30) {
            for dark in [true, false] {
                let t = Tokens::new(dark, vivid(Color::from_hsl(hue as f32, 0.9, 0.4)));
                for f in [Fill::Card, Fill::Track, Fill::Well, Fill::Raised] {
                    let ground = over(t.fill(f), t.palette.solid);
                    for (i, least) in [(Ink::Text, 7.0), (Ink::Dim, 4.5)] {
                        let c = over(t.ink(i), ground).contrast(ground);
                        assert!(c >= least, "{i:?} on {f:?}, hue {hue}, dark {dark}: {c}");
                    }
                }
                for (i, f) in [(Ink::OnAccent, Fill::Accent), (Ink::OnDanger, Fill::Danger)] {
                    assert!(t.ink(i).contrast(t.fill(f)) >= 4.5, "{i:?}, hue {hue}, dark {dark}: {}", t.ink(i).contrast(t.fill(f)));
                }
            }
        }
    }
    #[test]
    fn tokens_keep_to_the_colours_of_a_contrast_theme() {
        let c = Contrast::sample();
        let t = Tokens::new(true, rgb(0x8b7cff)).with_contrast(c);
        let own = [c.text, c.window, c.highlight, c.on_highlight, c.disabled];
        for i in [Ink::Text, Ink::Dim, Ink::Faint, Ink::Disabled, Ink::Accent, Ink::OnAccent, Ink::OnRaised, Ink::OnDanger, Ink::Good, Ink::Warn, Ink::Bad] {
            assert!(own.contains(&t.ink(i)), "{i:?}");
        }
        for f in [Fill::Card, Fill::Track, Fill::Well, Fill::Raised, Fill::Accent, Fill::Danger] {
            assert!(own.contains(&t.fill(f)), "{f:?}");
            assert!(t.fill(f) != c.window || t.edge(f).is_some(), "{f:?} could not be told from the window");
        }
    }
    #[test]
    fn corners_are_as_round_as_the_person_wants_them() {
        let t = Tokens::new(true, rgb(0x8b7cff));
        let all = |corners| [Corner::Popup, Corner::Card, Corner::Control, Corner::Inner].map(|c| Tokens { corners, ..t }.corner(c));
        assert_eq!((all(100), all(50), all(0)), ([16.0, 14.0, 12.0, 9.0], [8.0, 7.0, 6.0, 4.5], [0.0; 4]));
        assert_eq!(Tokens { corners: 0, ..t }.corner(Corner::Full), t.corner(Corner::Full), "a switch stays one");
    }
    #[test]
    fn tokens_make_room_for_larger_text() {
        let t = Tokens::new(true, rgb(0x8b7cff));
        for k in [1.0, 1.5, 2.25] {
            let big = t.with_text_scale(k);
            for h in HEIGHTS {
                assert!(big.height(h) >= big.line(if h == Height::Small { Type::Caption } else { Type::Strong }) + 8.0, "{h:?} at {k}");
                assert!(big.height(h) >= t.height(h));
            }
        }
        assert_eq!(t.with_text_scale(9.0).text_scale, 2.25);
        let sizes = TYPES.map(|r| t.with_text_scale(2.25).font(r).0);
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]), "the order of sizes stays: {sizes:?}");
    }
}
