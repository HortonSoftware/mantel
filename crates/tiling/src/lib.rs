//! Lets the windows of a screen share it. [`layout`] is how, [`tree`] what the person has arranged by hand, [`kind`] which windows can
//! take part and which do so by themselves, and [`engine`] decides what has to be done. They only know numbers. [`world`] is all that
//! talks to Windows about windows, and [`keys`] hears Win and the arrows. What is to be seen of a drag, and of a new window that gets its
//! place, is a [`scene`]: the engine says it, [`bubble`] shows it, as [`stage`] draws it and with what [`icons`] finds. [`desk`] is the
//! one thread that brings them together, [`store`] what is kept, and [`module`] how Core and the bar see it.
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
