//! What is to be seen while a window is dragged, and when a new one gets its place. The engine says it, the bubble draws it.
use crate::engine::Id;
use crate::geom::Rect;

/// What becomes of a window if the one in hand is let go of here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The one in hand.
    Hand,
    /// It gets another place.
    Moves,
    /// Nothing.
    Stays,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub id: Id,
    pub place: Rect,
    pub role: Role,
}
/// The spot where an arranged window is dropped so that it floats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub place: Rect,
    /// The pointer is on it.
    pub hot: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct On {
    /// Without the bar.
    pub work: Rect,
    pub scale: f32,
    /// Where all windows of this screen are then. Empty: the one in hand just lies where it is dropped.
    pub spots: Vec<Spot>,
    /// Of the window under the pointer: the parts where a drop would do something. Only while `spots` is empty.
    pub hints: Vec<Rect>,
    pub out: Option<Out>,
}
/// During a drag. Two screens at most: the one with the pointer first, then the one where something else changes too.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub below: Id,
    pub on: Vec<On>,
}
/// A new window gets its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    pub id: Id,
    /// Where its program has opened it.
    pub from: Rect,
    pub to: Rect,
    pub work: Rect,
    pub scale: f32,
}
