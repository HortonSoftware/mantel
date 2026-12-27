//! The auto clicker. [`plan`] is what the person has set, [`engine`] does it, and [`body`] is all that touches the computer. Every way
//! of stopping pulls the one [`brake`]; [`watch`] hears the keyboard, the mouse and the session for it.
pub mod app;
pub mod body;
pub mod brake;
pub mod clicker;
pub mod engine;
pub mod model;
pub mod module;
pub mod page;
pub mod plan;
pub mod store;
pub mod watch;

use std::sync::{Mutex, MutexGuard};

/// A thread that panicked leaves nothing half done that would matter here.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
