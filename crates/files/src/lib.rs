//! A window for files and folders. It only looks: nothing here renames, moves, deletes or writes a file of the person.
//!
//! [`seen`] says what the parts tell each other. [`disk`] reads folders and watches them, [`places`] knows where one can go, and
//! [`pictures`] has icons and thumbnails, all away from the drawing thread. [`window`] shows it, and [`module`] talks to Core.
pub mod disk;
pub mod module;
pub mod order;
pub mod pictures;
pub mod places;
pub mod seen;
pub mod window;

/// Whoever panicked while holding it has left nothing half done that matters here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
