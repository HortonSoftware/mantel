//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image, wins};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::Mutex;

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures of modules: small versions of files, wherever they are on this computer.
pub const MODULE: &str = "module:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// The programs of modules that stand among the apps, by the id they have there. Their icons are in them.
static PROGRAMS: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
pub fn programs(all: Vec<(String, String)>) {
    *PROGRAMS.lock().unwrap() = all;
}

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>) -> Option<Pixels> {
    if let Some(p) = key.strip_prefix("preview:") {
        return apps::preview(p, 256);
    }
    if let Some(p) = key.strip_prefix(BIG) {
        return image::load(p, crate::jobs::BIG).ok().or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(MODULE) {
        return image::load(p, 96).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if key.starts_with(smooth_core::ext::APP) {
        let program = PROGRAMS.lock().unwrap().iter().find(|p| p.0 == key).map(|p| p.1.clone())?;
        // Without an icon in it the first letter of its name says more than the blank one of Windows.
        return apps::has_icon(&program).then(|| apps::icon(&program, SIZE.load(Relaxed))).flatten();
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, 96).ok();
    }
    // Without an icon in the program Windows would only give a blank one.
    let own = window.filter(|_| ext == "exe" && !apps::has_icon(key)).and_then(wins::icon);
    own.or_else(|| apps::icon(key, SIZE.load(Relaxed))).or_else(|| apps::sender_icon(key))
}
