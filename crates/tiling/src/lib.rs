//! Lets the windows of a screen share it. [`layout`] is how, [`tree`] what the person has arranged by hand, [`kind`] which windows, and [`engine`] decides what has to be done. They only
//! know numbers. [`world`] is all that talks to Windows about windows, [`keys`] hears Win and the arrows, [`bubble`] shows where a
//! dragged window will be, as [`stage`] draws it and with what [`icons`] finds, and [`desk`] is the one thread that brings them together.
pub mod bubble;
pub mod desk;
pub mod engine;
pub mod geom;
pub mod icons;
pub mod keys;
pub mod kind;
pub mod layout;
pub mod module;
pub mod scene;
pub mod stage;
pub mod store;
pub mod tree;
pub mod world;
