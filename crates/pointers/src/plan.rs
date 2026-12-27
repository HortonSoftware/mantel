//! Whether our pointers are shown, and how: what the person has set, together with how things are in Windows.
use crate::draw::{Colours, Rgb};
use mantel_protocol::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colour {
    #[default]
    White,
    Black,
    /// That of the bar.
    Accent,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// What is set in Windows.
    #[default]
    Windows,
    Normal,
    Large,
    Larger,
}
/// By the names in the manifest, and what the window calls them.
pub const COLOURS: [(Colour, &str, &str); 3] = [(Colour::White, "white", "White"), (Colour::Black, "black", "Black"), (Colour::Accent, "accent", "Accent")];
pub const SIZES: [(Size, &str, &str); 4] = [(Size::Windows, "Windows", "Windows"), (Size::Normal, "normal", "Normal"), (Size::Large, "large", "Large"), (Size::Larger, "larger", "Larger")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub on: bool,
    pub colour: Colour,
    pub size: Size,
}
impl Settings {
    pub fn read(v: &Value) -> Settings {
        let word = |k: &str| v[k].as_str().unwrap_or_default();
        Settings {
            on: v["on"].as_bool().unwrap_or(false),
            colour: COLOURS.iter().find(|c| c.1 == word("colour")).map_or_else(Default::default, |c| c.0),
            size: SIZES.iter().find(|s| s.1 == word("size")).map_or_else(Default::default, |s| s.0),
        }
    }
}

/// How things are in Windows right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// A contrast theme is on.
    pub contrast: bool,
    /// A colour or style of the pointer is chosen in the accessibility settings.
    pub own: bool,
    /// The screen is that of another computer.
    pub remote: bool,
    /// The size of the pointer in Windows; 32 is the smallest.
    pub base: u32,
    /// Of the screen where the pointer is; 96 is 100 percent.
    pub dpi: u32,
    /// Not all screens have the same scaling.
    pub mixed: bool,
    pub accent: Rgb,
    /// The person wants no movement.
    pub still: bool,
}
impl Default for Facts {
    fn default() -> Self {
        Facts { contrast: false, own: false, remote: false, base: 32, dpi: 96, mixed: false, accent: [0x4c, 0xc2, 0xff], still: false }
    }
}

/// Why the pointers of Windows stay although ours are switched on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Contrast,
    Own,
    Remote,
}
impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Contrast => "The pointers of your contrast theme are used.",
            Why::Own => "The pointer style from the accessibility settings of Windows is used.",
            Why::Remote => "Not used over a remote connection.",
        }
    }
}

/// How a set looks. Two that are the same need not be drawn twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub colours: Colours,
    /// In pixels.
    pub size: u32,
    pub still: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Away(Why),
    On(Look),
}

/// More takes too much memory, and no program shows it well.
const MOST: u32 = 384;

pub fn look(s: &Settings, f: &Facts) -> Look {
    let base = match s.size {
        Size::Windows => f.base.clamp(32, 256),
        Size::Normal => 32,
        Size::Large => 48,
        Size::Larger => 64,
    };
    let colours = match s.colour {
        Colour::White => Colours::WHITE,
        Colour::Black => Colours::BLACK,
        Colour::Accent => Colours::of(f.accent),
    };
    Look { colours, size: ((base * f.dpi.max(96) + 48) / 96).min(MOST), still: f.still }
}
pub fn decide(s: &Settings, f: &Facts) -> State {
    match () {
        _ if !s.on => State::Off,
        _ if f.contrast => State::Away(Why::Contrast),
        _ if f.own => State::Away(Why::Own),
        _ if f.remote => State::Away(Why::Remote),
        _ => State::On(look(s, f)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;

    #[test]
    fn what_the_person_needs_from_windows_wins() {
        let (f, on) = (Facts::default(), Settings { on: true, ..Settings::default() });
        assert_eq!(decide(&Settings::default(), &f), State::Off, "off to begin with");
        assert!(matches!(decide(&on, &f), State::On(_)));
        assert_eq!(decide(&on, &Facts { contrast: true, own: true, ..f }), State::Away(Why::Contrast));
        assert_eq!(decide(&on, &Facts { own: true, ..f }), State::Away(Why::Own));
        assert_eq!(decide(&on, &Facts { remote: true, ..f }), State::Away(Why::Remote));
        assert_eq!(decide(&Settings::default(), &Facts { own: true, ..f }), State::Off);
    }
    #[test]
    fn the_size_follows_windows_and_the_screen() {
        let size = |size, base, dpi| look(&Settings { on: true, size, ..Settings::default() }, &Facts { base, dpi, ..Facts::default() }).size;
        assert_eq!([96, 120, 144, 168, 192, 288].map(|d| size(Size::Windows, 32, d)), [32, 40, 48, 56, 64, 96]);
        assert_eq!(size(Size::Windows, 48, 144), 72);
        assert_eq!(size(Size::Normal, 256, 144), 48, "chosen here, so Windows does not count");
        assert_eq!([size(Size::Large, 32, 96), size(Size::Larger, 32, 96)], [48, 64]);
        assert_eq!([size(Size::Windows, 256, 288), size(Size::Windows, 0, 0)], [384, 32]);
    }
    #[test]
    fn settings_that_make_no_sense_are_the_first_ones() {
        assert_eq!(Settings::read(&json!({ "on": true, "colour": "accent", "size": "larger" })), Settings { on: true, colour: Colour::Accent, size: Size::Larger });
        assert_eq!(Settings::read(&json!({ "on": "yes", "colour": 3 })), Settings::default());
        assert_eq!(Settings::read(&json!({})), Settings::default());
    }
}
