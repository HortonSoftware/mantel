//! A right-click menu of our own for files, folders and the desktop, with the entries of Windows and of all programs in it.
//!
//! ```text
//! hook      hears the right button and the key, and holds back a press over files (gate: the rule for that)
//! explorer  finds the view of files, what is chosen in it, and does what only Explorer can do
//! keeper    has a helper process ready, and ends it if it hangs
//! helper    runs in there, together with the code of others that brings the entries
//! order     what stands where (ours: our own few)
//! popup     the window of a menu (face: how it looks, place: where it goes)
//! desk      brings all of these together; the part that another program can use
//! module    the same as a module of Core
//! ```
//!
//! Nothing of ours ever runs inside Explorer. Whatever fails or takes too long, the menu of Windows opens instead.
pub mod desk;
pub mod draw;
pub mod entry;
pub mod explorer;
pub mod face;
pub mod gate;
pub mod helper;
pub mod hook;
pub mod keeper;
#[cfg(debug_assertions)]
mod made;
pub mod module;
pub mod order;
pub mod ours;
pub mod pidl;
pub mod place;
pub mod popup;
