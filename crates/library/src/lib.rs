//! The library: pictures and videos of all modules that offer files, in one window. It owns none of them and keeps nothing on the
//! disk. What there is comes from the modules through Core, and copying, showing and deleting is their work.
//!
//! [`model`] knows what there is and in which order. [`loader`] brings the pictures near the view into memory, away from the drawing
//! thread. [`window`] shows them, and [`module`] talks to Core.
pub mod loader;
pub mod model;
pub mod module;
pub mod out;
pub mod search;
pub mod time;
pub mod window;

/// Whoever panicked while holding it has left nothing half done that matters here.
pub(crate) fn lock<T: ?Sized>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
