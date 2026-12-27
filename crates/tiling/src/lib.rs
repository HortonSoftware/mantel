//! Lets the windows of a screen share it. [`layout`] is how, [`kind`] which windows, and [`engine`] decides what has to be done. They only
//! know numbers. [`world`] is all that talks to Windows, and [`desk`] the one thread that brings them together.
pub mod desk;
pub mod engine;
pub mod geom;
pub mod kind;
pub mod layout;
pub mod module;
pub mod store;
pub mod world;
