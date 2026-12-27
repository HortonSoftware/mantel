//! A window for files and folders. What is done to them is done by [`work`] alone; everything else only looks and asks.
//!
//! [`seen`] says what the parts tell each other. [`disk`] reads folders and watches them, [`places`] knows where one can go, and
//! [`pictures`] has icons and thumbnails, all away from the drawing thread. [`window`] opens windows, [`page`] is what happens in one,
//! with `deed.rs` for what it has done to files, and [`view`] how it looks, and [`module`] talks to Core. [`made`] has made-up folders for tests and pictures.
pub mod disk;
pub mod keep;
pub mod made;
pub mod module;
pub mod order;
pub mod out;
pub mod page;
pub mod path;
pub mod pictures;
pub mod places;
pub mod seen;
mod view;
pub mod window;
pub mod words;
pub mod work;

/// Whoever panicked while holding it has left nothing half done that matters here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
