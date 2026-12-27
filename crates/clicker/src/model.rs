//! What the bar, the window and the commands have in common: the plan and its presets, the settings from Core, and the clicker.
use crate::body::Body;
use crate::brake::Why;
use crate::clicker::{Clicker, Face, Start};
use crate::lock;
use crate::plan::{At, Plan};
use crate::store::Store;
use crate::watch::StopKey;
use mantel_capture::store::now;
use mantel_protocol::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Core keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub key: StopKey,
    /// Seconds before it starts, unless the shortcut was pressed.
    pub count: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { key: StopKey::Esc, count: 3 }
    }
}
impl Settings {
    pub fn read(v: &Value) -> Settings {
        let d = Settings::default();
        Settings {
            key: v["stop_with"].as_str().and_then(StopKey::read).unwrap_or(d.key),
            count: v["count_down"].as_str().and_then(|s| s.parse().ok()).filter(|s| (1..=10).contains(s)).unwrap_or(d.count),
        }
    }
}

/// Called whenever something may look different.
type Changed = Box<dyn Fn() + Send + Sync>;

pub struct Model {
    store: Mutex<Store>,
    settings: Mutex<Settings>,
    clicker: Clicker,
    changed: Arc<OnceLock<Changed>>,
    /// Whether the bar listens, and so shows it.
    seen: Mutex<bool>,
    /// The frozen screens are in front, and clicks would choose places there.
    pub choosing: AtomicBool,
}

impl Model {
    pub fn new(store: Store, body: Box<dyn Body>) -> Model {
        let changed: Arc<OnceLock<Changed>> = Arc::default();
        let tell = changed.clone();
        let clicker = Clicker::new(body, Box::new(move |_| tell.get().iter().for_each(|c| c())));
        Model { store: Mutex::new(store), settings: Mutex::default(), clicker, changed, seen: Mutex::new(false), choosing: AtomicBool::new(false) }
    }
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(f));
    }
    fn changed(&self) {
        self.changed.get().iter().for_each(|c| c());
    }

    pub fn face(&self) -> Face {
        self.clicker.face()
    }
    pub fn settings(&self) -> Settings {
        *lock(&self.settings)
    }
    pub fn set(&self, s: Settings) {
        *lock(&self.settings) = s;
        self.changed();
    }
    pub fn plan(&self) -> Plan {
        lock(&self.store).now().clone()
    }
    pub fn look<T>(&self, f: impl FnOnce(&Store) -> T) -> T {
        f(&lock(&self.store))
    }
    /// What is changed counts from the next start on.
    pub fn edit<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
        let r = f(&mut lock(&self.store));
        self.changed();
        r
    }
    pub fn change(&self, f: impl FnOnce(&mut Plan)) -> Result<(), String> {
        self.edit(|s| s.change(f))
    }
    /// Chosen on the screens. None at all means the pointer again.
    pub fn places(&self, all: Vec<(i32, i32)>) -> Result<(), String> {
        self.change(|p| {
            p.at = if all.is_empty() { At::Pointer } else { At::Places };
            p.places = all;
        })
    }

    /// Whether the bar shows what is going on. It never clicks without that.
    pub fn seen(&self, yes: bool) {
        *lock(&self.seen) = yes;
        if !yes {
            self.clicker.stop(Why::Bar);
        }
    }
    fn begin(&self, after: Duration, f: impl FnOnce(Plan, Start) -> Result<(), String>) -> Result<(), String> {
        // Held until it has begun, so that the bar cannot go in between.
        let seen = lock(&self.seen);
        if !*seen {
            return Err("It only runs while the bar shows it.".into());
        }
        if self.choosing.load(Ordering::SeqCst) {
            return Err("Places are being chosen.".into());
        }
        let was = self.face().on();
        f(self.plan(), Start { after, key: self.settings().key })?;
        if !was && self.face().on() {
            lock(&self.store).used(now());
        }
        Ok(())
    }
    /// From a button or a command: with some seconds to get to the place.
    pub fn start(&self) -> Result<(), String> {
        self.begin(Duration::from_secs(self.settings().count), |p, s| self.clicker.start(p, s))
    }
    /// From the shortcut, when the pointer is where it should be.
    pub fn pressed(&self) -> Result<(), String> {
        if !self.face().on() {
            return self.begin(Duration::ZERO, |p, s| self.clicker.toggle(p, s));
        }
        self.clicker.stop(Why::Asked);
        Ok(())
    }
    pub fn stop(&self) -> bool {
        self.clicker.stop(Why::Asked)
    }
    pub fn end(&self) {
        self.clicker.end();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clicker::tests::{Log, Paper};
    use crate::store::tests::Folder;
    use std::time::Instant;

    pub fn model(f: &Folder) -> (Model, Log) {
        let log = Log::default();
        (Model::new(Store::open(&f.0).unwrap(), Box::new(Paper { log: log.clone(), no_watch: false })), log)
    }
    pub fn wait(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !f() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn it_clicks_only_while_the_bar_shows_it() {
        let f = Folder::new();
        let (m, log) = model(&f);
        assert!(m.start().is_err() && m.pressed().is_err());
        m.seen(true);
        m.choosing.store(true, Ordering::SeqCst);
        assert!(m.start().is_err() && m.pressed().is_err(), "places are being chosen");
        m.choosing.store(false, Ordering::SeqCst);
        m.pressed().unwrap();
        wait("a click", || !log.all("down").is_empty());
        m.seen(false);
        wait("the end", || !m.face().on());
        assert_eq!(m.face().why, Some(Why::Bar));
        assert_eq!(log.last(), Some("well"));
    }
    #[test]
    fn nothing_starts_by_itself_after_a_restart() {
        let f = Folder::new();
        let (m, log) = model(&f);
        m.seen(true);
        m.change(|p| p.rate = 100.0).unwrap();
        m.pressed().unwrap();
        wait("a click", || !log.all("down").is_empty());
        // As if it had died: the same folder once more, while it still runs.
        let (again, log2) = model(&f);
        again.seen(true);
        again.set(Settings::default());
        std::thread::sleep(Duration::from_millis(100));
        assert!(!again.face().on() && log2.all("down").is_empty());
        assert_eq!(again.plan().rate, 100.0);
        m.end();
        assert!(!m.face().on());
    }
    #[test]
    fn starting_counts_for_the_order_of_the_presets() {
        let f = Folder::new();
        let (m, _) = model(&f);
        m.seen(true);
        m.edit(|s| s.take(2)).unwrap();
        m.start().unwrap();
        assert!(m.start().is_err());
        m.stop();
        wait("the end", || !m.face().on());
        assert_eq!(m.look(|s| s.presets().iter().map(|p| (p.id, p.uses)).collect::<Vec<_>>()), [(2, 1), (1, 0), (3, 0)]);
    }
    #[test]
    fn places_and_the_pointer_follow_what_was_chosen() {
        let f = Folder::new();
        let (m, _) = model(&f);
        m.places(vec![(5, 6)]).unwrap();
        assert_eq!((m.plan().at, m.plan().places), (At::Places, vec![(5, 6)]));
        m.places(vec![]).unwrap();
        assert_eq!(m.plan().at, At::Pointer);
    }
}
