//! The look and the controls of every native window outside the bar, so that they feel like one program with it.
//!
//! A view is a function that is handed a [`Ui`]. In one pass it draws itself and leaves a [`Record`]: what is where, what it
//! does, and what a screen reader should call it. Pointer, keyboard and screen readers all work from that record, together with
//! the [`State`] of the window. There is no tree of widgets that could disagree with the picture.
//!
//! What moves is not in the picture: the knob of a switch, the chosen part of a choice, the caret, what is under the pointer, the
//! focus ring, scrolled content. The record says where they should be and [`stage::Stage`] lets the compositor take them there.
//! So neither hovering nor scrolling paints anything, up to the point where new rows come near.
//!
//! Windows look as the bar says in the topic `core/look`, and like the settings of Windows without a bar. A module subscribes to
//! it and hands on what comes: `window.look(Look::read(data))`, see [`window::Handle::look`].
//!
//! [`window::Window`] is an ordinary window around all this, [`window::Window::take_files`] or [`dropped::Files`] lets it take files, and with [`out`] they leave it. [`offscreen::picture`] gives the same as pixels, for tests.
mod cells;
mod controls;
pub mod corners;
pub mod dropped;
pub mod glyph;
mod line;
pub mod offscreen;
pub mod out;
pub mod record;
pub mod stage;
pub mod state;
pub mod system;
pub mod tokens;
mod ui;
pub mod uia;
pub mod window;

pub use cells::Cells;
pub use controls::{Button, Field, Kind, Level, MenuLine, Row, Rows, Tone};
pub use glyph::Glyph;
pub use line::Line;
pub use record::{Id, Record, Role, Spot};
pub use state::{Act, Choose, Key, Mods, State, Step, Value, Way};
pub use tokens::{Contrast, Corner, Fill, Height, Ink, Move, Space, Tokens, Type};
pub use ui::Ui;

pub use smooth_compose as compose;
pub use smooth_motion as motion;
pub use smooth_shapes as shapes;
