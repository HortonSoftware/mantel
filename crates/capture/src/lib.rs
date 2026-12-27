//! Pictures of the screen: freeze it, choose a part, draw on it, and copy, save or pin it.
//!
//! [`session`] decides everything and knows no window. [`front`] puts it on the compositor, one [`scene`] per screen and the
//! [`bars`] on top, and still needs no window. [`overlay`] is the only part that opens some. [`module`] connects it with Core.
pub mod app;
pub mod bars;
pub mod clip;
pub mod easel;
pub mod freeze;
pub mod front;
pub mod geom;
pub mod hide;
pub mod mark;
pub mod module;
pub mod overlay;
pub mod pin;
pub mod png;
pub mod scene;
pub mod session;
pub mod shots;
pub mod store;
