//! The shapes that a set has, and what all sets are drawn with. Every pointer is described in units, 32 of them to its side, counted from
//! its hot spot. Lines that stand upright or lie flat are as thick as whole pixels, so that they stay sharp at every size.
use crate::draw::Part;
use crate::form::Form;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Arrow,
    Help,
    Starting,
    Wait,
    Cross,
    Text,
    Pen,
    No,
    UpDown,
    LeftRight,
    /// From the top left to the bottom right.
    Falling,
    Rising,
    Move,
    Up,
    Hand,
    Pin,
    Person,
}
pub const ALL: [Shape; 17] = {
    use Shape::*;
    [Arrow, Hand, Text, Wait, Starting, Help, Cross, No, Move, LeftRight, UpDown, Falling, Rising, Up, Pen, Person, Pin]
};

impl Shape {
    /// What Windows calls it, one of the numbers for `SetSystemCursor`.
    pub fn id(self) -> u32 {
        match self {
            Shape::Arrow => 32512,
            Shape::Text => 32513,
            Shape::Wait => 32514,
            Shape::Cross => 32515,
            Shape::Up => 32516,
            Shape::Pen => 32631,
            Shape::Falling => 32642,
            Shape::Rising => 32643,
            Shape::LeftRight => 32644,
            Shape::UpDown => 32645,
            Shape::Move => 32646,
            Shape::No => 32648,
            Shape::Hand => 32649,
            Shape::Starting => 32650,
            Shape::Help => 32651,
            Shape::Pin => 32671,
            Shape::Person => 32672,
        }
    }
    /// Windows does not promise that these can be replaced.
    pub fn may_fail(self) -> bool {
        matches!(self, Shape::Pen | Shape::Help | Shape::Pin | Shape::Person)
    }
    /// How many pictures its movement has. Fewer of the very large ones, which take a lot of memory.
    pub fn steps(self, size: u32) -> u32 {
        match self {
            Shape::Wait | Shape::Starting if size > 160 => 18,
            Shape::Wait | Shape::Starting => 36,
            _ => 1,
        }
    }
}

/// The sets there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    #[default]
    Soft,
    Classic,
    Slim,
    Round,
    Dot,
    Pixel,
}
/// By the names in the manifest, and what the window calls them.
pub const STYLES: [(Style, &str, &str); 6] = [
    (Style::Soft, "soft", "Soft"),
    (Style::Classic, "classic", "Classic"),
    (Style::Slim, "slim", "Slim"),
    (Style::Round, "round", "Round"),
    (Style::Dot, "dot", "Dot"),
    (Style::Pixel, "pixel", "Pixel"),
];

pub struct Sketch {
    /// The pixel that is the hot spot.
    pub hot: (u32, u32),
    /// Where the units begin, in pixels.
    pub origin: (f32, f32),
    /// How thick the line around it is.
    pub line: f32,
    pub parts: Vec<Part>,
    /// What moves on top of the parts, in the colour of the body, by how far it is, from 0 to 1.
    pub moving: Option<Box<dyn Fn(f32) -> Form>>,
    /// Made of whole pixels only, so none is ever half covered.
    pub sharp: bool,
}

/// Sizes that come out as whole pixels.
#[derive(Clone, Copy)]
pub struct Grid(pub f32);
impl Grid {
    pub fn whole(self, v: f32) -> f32 {
        (v * self.0).round().max(1.0) / self.0
    }
    /// Can lie around the middle of a pixel.
    pub fn odd(self, v: f32) -> f32 {
        ((((v * self.0 - 1.0) / 2.0).round() * 2.0) + 1.0).max(1.0) / self.0
    }
}

/// Where a pointer stands in its picture, and where it points.
#[derive(Clone, Copy)]
pub struct Stand {
    /// Pixels to one unit.
    pub k: f32,
    pub g: Grid,
    /// How thick the line around everything is, in units: whole pixels.
    pub e: f32,
}
impl Stand {
    /// `edge` is how thick the line is meant to be, in units.
    pub fn new(k: f32, edge: f32) -> Stand {
        Stand { k, g: Grid(k), e: Grid(k).whole(edge) }
    }
    pub fn size(self) -> f32 {
        32.0 * self.k
    }
    /// Pixels from the rim to what stands in the corner, without its line.
    pub fn begin(self) -> f32 {
        (1.6 * self.k).round() + self.e * self.k
    }
    pub fn of(self, hot: (u32, u32), origin: (f32, f32), parts: Vec<Part>) -> Sketch {
        Sketch { hot, origin, line: self.e, parts, moving: None, sharp: false }
    }
    /// Around the middle of the pixel in the middle, which is the hot spot.
    pub fn centred(self, parts: Vec<Part>) -> Sketch {
        let m = (self.size() / 2.0).floor() as u32;
        self.of((m, m), (m as f32 + 0.5, m as f32 + 0.5), parts)
    }
    /// For what points to the top left: the pixel furthest out that way of those that are more than half covered.
    pub fn tip(self, origin: f32, form: &Form) -> (u32, u32) {
        let v = |i: u32| (i as f32 + 0.5 - origin) / self.k;
        // The roundest tip begins some five units in.
        let n = (8.0 * self.k) as u32;
        let seen = (0..n * n).map(|i| (i % n, i / n)).filter(|p| form.distance([v(p.0), v(p.1)]) <= self.e - 0.15 / self.k);
        seen.min_by_key(|p| (p.0 + p.1, p.0.abs_diff(p.1))).unwrap_or((origin as u32, origin as u32))
    }
    /// The first one points to the top left with its (0, 0), where its line stands at whole pixels.
    pub fn corner(self, parts: Vec<Part>) -> Sketch {
        let o = self.begin();
        self.of(self.tip(o, &parts[0].form), (o, o), parts)
    }
    /// The first one points up with its (0, 0) at `x`, and is `wide` at the top.
    pub fn up(self, x: f32, wide: f32, parts: Vec<Part>) -> Sketch {
        let odd = (wide * self.k).round() as i32 % 2 != 0;
        let (x, y) = ((x * self.k).floor(), self.begin());
        let from = if odd { x + 0.5 } else { x };
        // The first pixel from the top that is more than half covered.
        let seen = |i: &u32| parts[0].form.distance([(x + 0.5 - from) / self.k, (*i as f32 + 0.5 - y) / self.k]) <= self.e;
        let hot = (0..self.size() as u32).find(seen).unwrap_or(0);
        self.of((x as u32, hot), (from, y), parts)
    }
}

pub fn line(a: [f32; 2], b: [f32; 2], wide: f32) -> Form {
    Form::Line(a, b, wide / 2.0)
}

/// `k` pixels are one unit.
pub fn sketch(style: Style, shape: Shape, k: f32) -> Sketch {
    use crate::sets::*;
    match style {
        Style::Soft => soft::sketch(shape, k),
        Style::Classic => classic::sketch(shape, k),
        Style::Slim => slim::sketch(shape, k),
        Style::Round => round::sketch(shape, k),
        Style::Dot => dot::sketch(shape, k),
        Style::Pixel => pixel::sketch(shape, k),
    }
}
