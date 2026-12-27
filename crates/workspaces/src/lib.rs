//! Workspaces: which programs are open and where, kept by name and brought back. [`set`] is what is kept, [`matching`] finds out which
//! window is which, [`opening`] says step by step what to do, and [`desk`] is all that touches the computer. [`work`] holds them
//! together; [`watch`] hears that windows come and go.
pub mod app;
pub mod art;
pub mod clock;
pub mod desk;
pub mod geom;
pub mod keep;
pub mod matching;
pub mod module;
pub mod opening;
pub mod page;
pub mod set;
pub mod store;
pub mod tiles;
pub mod watch;
pub mod work;

use std::sync::{Mutex, MutexGuard};

/// A thread that panicked leaves nothing half done that would matter here.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
