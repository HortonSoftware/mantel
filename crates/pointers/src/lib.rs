//! Mouse pointers that belong to the bar. [`shapes`] describes them, [`form`] and [`draw`] make pixels of that at any size, and [`cursor`]
//! makes pointers of Windows of those. [`plan`] decides whether and how they are shown, [`keeper`] shows them and always puts those of
//! the person back, and [`desk`] is all that touches the computer. [`watch`] hears when something about it changes.
pub mod app;
pub mod cursor;
pub mod desk;
pub mod draw;
pub mod form;
pub mod keeper;
pub mod module;
pub mod page;
pub mod plan;
pub mod sets;
pub mod shapes;
pub mod watch;
