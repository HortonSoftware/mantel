//! Everything the module can do, without the bar and without a window of its own. One thread opens sets; it sleeps until it is asked, and
//! between two steps until something happens.
use crate::desk::World;
use crate::geom::{pair, Screen};
use crate::lock;
use crate::matching::*;
use crate::opening::{words, Opening, Order};
use crate::set::*;
use crate::store::{lived, Snap, Store, GONE};
use crate::tiles::{asks, tiles, Tiles};
use mantel_protocol::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// What the settings of the module say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Do not keep what is open.
    pub forgetful: bool,
    pub editor: String,
}

/// The set that is being opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    /// 0 for the day before.
    pub id: u64,
    pub name: String,
    pub share: f64,
}

enum Word {
    Open(Set),
    Stop,
    /// Something is different about the windows.
    Moved,
    End,
}

type Told = Box<dyn Fn(bool) + Send + Sync>;
type Tiling = Arc<dyn Fn(&str, Value) -> Option<Value> + Send + Sync>;

pub struct Work {
    pub store: Mutex<Store>,
    pub world: Arc<dyn World>,
    settings: Mutex<Settings>,
    going: Mutex<Option<Going>>,
    /// What did not go well the last time.
    note: Mutex<Option<String>>,
    to: Mutex<Sender<Word>>,
    moved: AtomicBool,
    /// What the windows were like when they were last written down.
    last: Mutex<String>,
    change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Told when windows are about to be placed, and when that is over.
    busy: Mutex<Vec<Told>>,
    /// Asks something of the module that arranges windows. It need not be there.
    tiling: Mutex<Option<Tiling>>,
}

/// Between two looks at all windows.
const BREATH: Duration = Duration::from_millis(120);
/// When the windows are brought up, or earlier if all is done. Later the person is at work again.
const UP: u64 = 2_500;
/// So long after a start a window may still come, also if the opening has been ended and another one goes on.
const COMING: Duration = Duration::from_secs(20);

impl Work {
    pub fn start(store: Store, world: Arc<dyn World>) -> Arc<Work> {
        let (to, from) = channel();
        let w = Arc::new(Work {
            store: Mutex::new(store),
            world,
            settings: Mutex::default(),
            going: Mutex::default(),
            note: Mutex::default(),
            to: Mutex::new(to),
            moved: AtomicBool::new(false),
            last: Mutex::default(),
            change: Mutex::default(),
            busy: Mutex::default(),
            tiling: Mutex::default(),
        });
        let me = w.clone();
        std::thread::spawn(move || me.serve(from));
        w
    }
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *lock(&self.change) = Some(Arc::new(f));
    }
    pub fn on_busy(&self, f: impl Fn(bool) + Send + Sync + 'static) {
        lock(&self.busy).push(Box::new(f));
    }
    pub fn on_tiling(&self, f: impl Fn(&str, Value) -> Option<Value> + Send + Sync + 'static) {
        *lock(&self.tiling) = Some(Arc::new(f));
    }
    fn ask_tiling(&self, command: &str, input: Value) -> Option<Value> {
        let f = lock(&self.tiling).clone()?;
        f(command, input)
    }
    /// How windows are arranged on these screens now.
    pub fn tiles(&self, screens: &[Screen]) -> Vec<Tiles> {
        self.ask_tiling("state", json!({})).map(|s| tiles(&s, screens)).unwrap_or_default()
    }
    /// The windows are in their places. What was arranged is so again, with its stacks.
    fn arrange(&self, o: &Opening) {
        if o.set.tiles.is_empty() {
            return;
        }
        if let Some(state) = self.ask_tiling("state", json!({})) {
            for ask in asks(&o.set.tiles, &o.set.screens, &self.world.screens(), &state, &o.windows()) {
                self.ask_tiling("set", ask);
            }
        }
    }
    fn changed(&self) {
        let f = lock(&self.change).clone();
        if let Some(f) = f {
            f();
        }
    }
    fn send(&self, w: Word) {
        // If the thread is gone the program is ending.
        let _ = lock(&self.to).send(w);
    }

    pub fn set(&self, s: Settings) {
        let forgetful = s.forgetful;
        // First, so that nothing is written after it has been deleted.
        *lock(&self.settings) = s;
        if forgetful {
            lock(&self.store).forget();
            lock(&self.last).clear();
        }
        self.changed();
    }
    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }
    pub fn look<T>(&self, f: impl FnOnce(&Store) -> T) -> T {
        f(&lock(&self.store))
    }
    pub fn going(&self) -> Option<Going> {
        lock(&self.going).clone()
    }
    pub fn note(&self) -> Option<String> {
        lock(&self.note).clone()
    }
    pub fn read_note(&self) {
        if lock(&self.note).take().is_some() {
            self.changed();
        }
    }

    // What the person asks for.

    pub fn open(&self, id: u64) -> Result<(), String> {
        let set = lock(&self.store).get(id).cloned().ok_or(GONE)?;
        self.go(set);
        Ok(())
    }
    pub fn open_key(&self, key: u8) -> Result<(), String> {
        let set = lock(&self.store).with_key(key).cloned().ok_or("No workspace has this shortcut yet.")?;
        self.go(set);
        Ok(())
    }
    pub fn open_before(&self) -> Result<(), String> {
        let set = {
            let mut s = lock(&self.store);
            let set = s.before().map(|b| b.set.clone()).ok_or(GONE)?;
            if s.offered().is_some() {
                s.offer(None);
            }
            set
        };
        self.go(set);
        Ok(())
    }
    fn go(&self, set: Set) {
        {
            let mut going = lock(&self.going);
            // Pressed twice.
            if going.as_ref().is_some_and(|g| g.id == set.id) {
                return;
            }
            // Shown at once, or a second press of the button would seem to be needed.
            *going = Some(Going { id: set.id, name: set.name.clone(), share: 0.0 });
        }
        *lock(&self.note) = None;
        self.changed();
        self.send(Word::Open(set));
    }
    pub fn stop(&self) {
        self.send(Word::Stop);
    }
    pub fn end(&self) {
        self.send(Word::End);
    }
    /// Asked for by whoever hears that windows come and go.
    pub fn moved(&self) {
        if !self.moved.swap(true, Ordering::SeqCst) {
            self.send(Word::Moved);
        }
    }

    pub fn dismiss(&self) {
        lock(&self.store).offer(None);
        self.changed();
    }
    pub fn save(&self, set: Set) -> Result<u64, String> {
        let r = lock(&self.store).save(set);
        self.changed();
        r
    }
    pub fn delete(&self, id: u64) -> Result<(), String> {
        let r = lock(&self.store).delete(id);
        self.changed();
        r
    }
    /// Everything that is open now, under this name.
    pub fn make(&self, name: &str) -> Result<u64, String> {
        let (screens, items) = self.open_now();
        if items.is_empty() {
            return Err("No windows are open.".into());
        }
        let key = lock(&self.store).free_key();
        let tiles = self.tiles(&screens);
        self.save(Set { id: 0, name: name.into(), key, screens, items, tiles })
    }
    /// The windows of a set stay where they are now.
    pub fn update(&self, id: u64) -> Result<(), String> {
        let set = lock(&self.store).get(id).cloned().ok_or(GONE)?;
        let set = as_now(set, self.world.screens(), &self.world.windows());
        let tiles = self.tiles(&set.screens);
        self.save(Set { tiles, ..set }).map(drop)
    }
    pub fn open_now(&self) -> (Vec<Screen>, Vec<Item>) {
        let (screens, seen) = (self.world.screens(), self.world.windows());
        let items = items_of(&seen, self.world.starts(&seen), &screens);
        (screens, items)
    }

    // The day before.

    /// Something has been different for a while: write it down if it still is.
    pub fn keep(&self, signed: i64) {
        if self.settings().forgetful || self.going().is_some() {
            return;
        }
        let (screens, seen) = (self.world.screens(), self.world.windows());
        if seen.is_empty() {
            return;
        }
        // Titles change all the time, and which one is in front does too.
        let mut all: Vec<String> = seen.iter().map(|s| format!("{:?}", (&s.program, &s.folder, s.area, s.state, s.hidden))).collect();
        all.sort();
        // Once more after a while, because only then it counts for more than a restart in between.
        let like = format!("{}{screens:?}{}", lived(signed, now()), all.concat());
        if *lock(&self.last) == like {
            return;
        }
        let items = items_of(&seen, self.world.starts(&seen), &screens);
        let tiles = self.tiles(&screens);
        let set = Set { name: "Last windows".into(), screens, items, tiles, ..Set::default() };
        {
            let mut store = lock(&self.store);
            // It took a moment to ask for all of it.
            if self.settings().forgetful {
                return;
            }
            store.today(Snap { signed, time: now(), set });
        }
        *lock(&self.last) = like;
    }
    /// Once after a sign-in, and only if something is missing.
    pub fn consider(&self) {
        let before = {
            let s = lock(&self.store);
            s.before().filter(|_| s.unasked()).cloned()
        };
        let Some(b) = before else { return };
        let there = found(&b.set, &self.world.screens(), &self.world.windows());
        let missing = (0..b.set.items.len()).any(|i| b.set.items[i].can_start() && !there.iter().any(|t| t.0 == i));
        lock(&self.store).offer(missing.then(now));
        self.changed();
    }

    // The thread.

    fn serve(&self, from: Receiver<Word>) {
        let (mut next, mut coming) = (None, vec![]);
        loop {
            match next.take().map_or_else(|| from.recv(), Ok) {
                Ok(Word::Open(set)) => next = self.run(set, &from, &mut coming),
                Ok(Word::Moved) => self.moved.store(false, Ordering::SeqCst),
                Ok(Word::Stop) => {}
                Ok(Word::End) | Err(_) => return,
            }
        }
    }
    fn tell_busy(&self, on: bool) {
        lock(&self.busy).iter().for_each(|f| f(on));
    }
    /// Until it is over. Returns what was asked for meanwhile and ends it. `coming`: what was started a moment ago and has no window yet.
    fn run(&self, set: Set, from: &Receiver<Word>, coming: &mut Vec<(What, Instant)>) -> Option<Word> {
        self.tell_busy(true);
        let begun = Instant::now();
        // Begins at 1, because 0 is what was there before.
        let time = || begun.elapsed().as_millis() as u64 + 1;
        let (id, name) = (set.id, set.name.clone());
        let mut o = Opening::new(set, &self.world.screens(), time());
        coming.retain(|c| c.1.elapsed() < COMING);
        for (what, at) in coming.iter() {
            o.wait_for(what, time() + (COMING - at.elapsed().min(COMING)).as_millis() as u64);
        }
        let (mut other, mut up) = (None, false);
        while other.is_none() {
            self.moved.store(false, Ordering::SeqCst);
            let step = o.step(time(), &self.world.windows());
            for order in step.orders {
                match order {
                    Order::Put(w, t) => {
                        if self.world.put(w, &t).is_err() {
                            o.denied(w);
                        }
                    }
                    Order::Start(i) => {
                        if let Err(why) = self.world.start(&o.set.items[i].what) {
                            o.failed(i, why);
                        }
                    }
                }
            }
            if !up && (step.over || time() > UP) {
                up = true;
                self.world.raise(&o.shown());
            }
            if step.over {
                break;
            }
            let going = Some(Going { id, name: name.clone(), share: o.share() });
            let new = {
                // Another one may have been asked for just now.
                let mut shown = lock(&self.going);
                shown.as_ref().is_none_or(|g| g.id == id) && std::mem::replace(&mut *shown, going.clone()) != going
            };
            if new {
                self.changed();
            }
            let until = Instant::now() + Duration::from_millis(step.next.saturating_sub(time()).max(1));
            std::thread::sleep(BREATH.min(until.saturating_duration_since(Instant::now())));
            match from.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Word::Moved) | Err(RecvTimeoutError::Timeout) => {}
                Ok(w) => other = Some(w),
                Err(RecvTimeoutError::Disconnected) => other = Some(Word::End),
            }
        }
        if other.is_none() {
            // Before anything is moved again, or it would be put where it was a moment ago.
            self.arrange(&o);
        }
        self.tell_busy(false);
        let ours = !matches!(other, Some(Word::Open(_)));
        if ours {
            lock(&self.going).take_if(|g| g.id == id);
        }
        coming.extend(o.pending().into_iter().map(|(what, at)| (what, begun + Duration::from_millis(at.saturating_sub(1)))));
        if other.is_none() {
            *lock(&self.note) = words(&o.gone());
        }
        if ours {
            self.changed();
        }
        other
    }
}

/// What a set has of these windows. One of which nothing is known is left out.
pub fn items_of(seen: &[Seen], starts: Vec<Option<What>>, screens: &[Screen]) -> Vec<Item> {
    let one = |(s, what): (&Seen, Option<What>)| {
        // It can still be put into its place once somebody has started it.
        let alone = || (!s.program.path.is_empty() && s.class != "CabinetWClass").then(|| What::Program { path: s.program.path.clone(), args: vec![], folder: None });
        Some(Item {
            name: s.name.clone(),
            what: what.or_else(alone)?,
            program: s.program.clone(),
            class: s.class.clone(),
            title: s.title.clone(),
            place: Some(place_of(s, screens)),
            hand: false,
            lofty: s.lofty,
            tile: Some(s.window),
        })
    };
    seen.iter().zip(starts).filter_map(one).collect()
}

/// The set with the places of now. What is not open keeps its own, carried over to the screens of now.
pub fn as_now(mut set: Set, screens: Vec<Screen>, seen: &[Seen]) -> Set {
    let there = found(&set, &screens, seen);
    let (targets, to) = (targets(&set, &screens), pair(&set.screens, &screens));
    set.tiles.iter_mut().for_each(|t| t.screen = to.get(t.screen).copied().unwrap_or(0));
    for (i, item) in set.items.iter_mut().enumerate() {
        if let Some(s) = there.iter().find(|t| t.0 == i).map(|t| &seen[t.1]) {
            (item.place, item.title, item.class, item.tile) = (Some(place_of(s, &screens)), s.title.clone(), s.class.clone(), Some(s.window));
            // From now on it is known by more than its name.
            if !matches!(item.what, What::Folder { .. }) {
                item.program = s.program.clone();
            }
        } else if let (Some(p), Some(t)) = (&mut item.place, targets[i]) {
            (p.area, p.screen) = (t.area, screens.iter().position(|s| s.area == t.screen).unwrap_or(0));
        }
    }
    set.screens = screens;
    set
}

/// For people.
pub fn why_not(item: &Item) -> Option<&'static str> {
    match (item.lofty, item.can_start()) {
        (true, _) => Some("Runs as administrator"),
        (_, false) => Some("Has to be started by hand"),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::geom::tests::three;
    use crate::geom::{area, Area};
    use crate::matching::tests::seen;
    use crate::opening::Why;
    use crate::store::tests::Folder;

    /// A computer in which every start brings a window at once.
    #[derive(Default)]
    pub struct Made {
        pub windows: Mutex<Vec<Seen>>,
        pub starts: Mutex<Vec<What>>,
        pub raised: Mutex<Vec<Vec<isize>>>,
        pub asked: Mutex<u32>,
        /// Nothing comes.
        pub dead: AtomicBool,
    }
    impl World for Made {
        fn screens(&self) -> Vec<Screen> {
            three()
        }
        fn windows(&self) -> Vec<Seen> {
            lock(&self.windows).clone()
        }
        fn starts(&self, all: &[Seen]) -> Vec<Option<What>> {
            *lock(&self.asked) += 1;
            all.iter().map(|s| Some(What::Program { path: s.program.path.clone(), args: vec![], folder: None })).collect()
        }
        fn put(&self, window: isize, to: &Target) -> Result<(), ()> {
            for s in lock(&self.windows).iter_mut().filter(|s| s.window == window) {
                if s.lofty {
                    return Err(());
                }
                (s.area, s.state, s.hidden) = (to.area, to.state, to.hidden);
            }
            Ok(())
        }
        fn start(&self, what: &What) -> Result<(), Why> {
            lock(&self.starts).push(what.clone());
            if let (What::Program { path, .. }, false) = (what, self.dead.load(Ordering::SeqCst)) {
                let mut all = lock(&self.windows);
                let n = all.len() as isize + 100;
                all.push(seen(n, path, path));
            }
            Ok(())
        }
        fn raise(&self, windows: &[isize]) {
            lock(&self.raised).push(windows.to_vec());
        }
        fn project(&self, folder: &str, _: &str) -> Vec<(String, What)> {
            vec![("Editor".into(), What::Program { path: r"C:\X\code.exe".into(), args: vec![folder.into()], folder: None })]
        }
    }
    pub fn made(f: &Folder) -> (Arc<Work>, Arc<Made>) {
        let m = Arc::new(Made::default());
        *lock(&m.windows) = vec![Seen { area: area(0, 100, 900, 600), ..seen(1, "write.exe", "Plan") }, Seen { area: area(-1900, 100, 900, 600), ..seen(2, "mail.exe", "Inbox") }];
        (Work::start(Store::open(&f.0).unwrap(), m.clone()), m)
    }
    pub fn wait(what: &str, f: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !f() {
            assert!(Instant::now() < until, "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_set_is_made_and_brought_back() {
        let f = Folder::new();
        let (w, m) = made(&f);
        let busy = Arc::new(Mutex::new(vec![]));
        let b = busy.clone();
        w.on_busy(move |on| lock(&b).push(on));
        let id = w.make("Work").unwrap();
        assert_eq!(lock(&w.store).get(id).unwrap().key, Some(1));
        // One is closed and the other one moved.
        lock(&m.windows).remove(1);
        lock(&m.windows)[0].area = area(2600, 300, 500, 500);
        w.open_key(1).unwrap();
        assert_eq!(w.going().unwrap().name, "Work");
        wait("the end", || w.going().is_none());
        let at = |p: &str| -> Area { lock(&m.windows).iter().find(|s| s.program.path == p).unwrap().area };
        assert_eq!((at("write.exe"), at("mail.exe"), lock(&m.starts).len()), (area(0, 100, 900, 600), area(-1900, 100, 900, 600), 1));
        assert_eq!((w.note(), lock(&busy).clone(), lock(&m.raised).len()), (None, vec![true, false], 1));
        assert!(w.open_key(2).is_err() && w.open(77).is_err());
    }
    #[test]
    fn what_was_stacked_is_stacked_again() {
        let f = Folder::new();
        let (w, m) = made(&f);
        lock(&m.windows)[1].area = area(0, 700, 900, 600);
        // In the place of the module that arranges windows.
        let asked = Arc::new(Mutex::new(vec![]));
        let (a, busy) = (asked.clone(), Arc::new(AtomicBool::new(false)));
        let b = busy.clone();
        w.on_busy(move |on| b.store(on, Ordering::SeqCst));
        w.on_tiling(move |command, input| {
            if command == "set" {
                assert!(busy.load(Ordering::SeqCst), "while nothing is moved");
                lock(&a).push(input);
            }
            let tree = json!({ "across": false, "parts": [[1.0, 1], [2.0, 2]] });
            Some(json!({ "screens": { "MAIN": { "on": true, "layout": "hand", "area": [0, 0, 2560, 1440], "windows": [1, 2], "sizes": {}, "tree": tree } } }))
        });
        let id = w.make("Work").unwrap();
        // One comes back as another window.
        lock(&m.windows).remove(1);
        w.open(id).unwrap();
        wait("the end", || w.going().is_none());
        let new = lock(&m.windows).iter().find(|s| s.program.path == "mail.exe").unwrap().window;
        let tree = json!({ "across": false, "parts": [[1.0, 1], [2.0, new]] });
        assert_eq!(*lock(&asked), [json!({ "screen": "MAIN", "on": true, "layout": "hand", "windows": [1, new], "sizes": {}, "tree": tree, "floats": [] })]);
        // It takes over the windows of now, and one from before stacks were kept asks for nothing.
        w.update(id).unwrap();
        let set = lock(&w.store).get(id).unwrap().clone();
        assert_eq!((set.items[1].tile, set.tiles.len()), (Some(new), 1));
        let mut old = serde_json::to_value(&set).unwrap();
        old.as_object_mut().unwrap().remove("tiles");
        old["items"].as_array_mut().unwrap().iter_mut().for_each(|i| drop(i.as_object_mut().unwrap().remove("tile")));
        w.save(serde_json::from_value(old).unwrap()).unwrap();
        w.open(id).unwrap();
        wait("the end", || w.going().is_none());
        assert_eq!(lock(&asked).len(), 1);
    }
    #[test]
    fn it_can_be_stopped_and_another_one_goes_first() {
        let f = Folder::new();
        let (w, m) = made(&f);
        let a = w.make("Work").unwrap();
        lock(&m.windows).clear();
        m.dead.store(true, Ordering::SeqCst);
        w.open(a).unwrap();
        wait("a start", || lock(&m.starts).len() == 2);
        w.open(a).unwrap();
        w.stop();
        wait("the end", || w.going().is_none());
        assert_eq!(w.note(), None, "whoever stops it knows that it is not all there");
        w.open(a).unwrap();
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(lock(&m.starts).len(), 2, "what was started a moment ago may still come");
        lock(&m.windows).push(seen(5, "a.exe", "A"));
        let b = w.make("Other").unwrap();
        w.open(b).unwrap();
        assert_eq!(w.going().unwrap().id, b);
        wait("the end", || w.going().is_none());
        w.end();
    }
    #[test]
    fn what_was_open_is_written_rarely_and_offered_only_if_it_is_missing() {
        let f = Folder::new();
        let (w, m) = made(&f);
        lock(&w.store).sign_in(1);
        w.keep(1);
        lock(&m.windows)[0].title = "Another title".into();
        lock(&m.windows).reverse();
        w.keep(1);
        assert_eq!(*lock(&m.asked), 1, "nothing that counts is different");
        let days = f.0.join("days.bin");
        let first = std::fs::metadata(&days).unwrap().modified().unwrap();
        lock(&m.windows)[0].area.x += 10;
        w.keep(1);
        assert!(*lock(&m.asked) == 2 && std::fs::metadata(&days).unwrap().modified().unwrap() >= first);
        // The computer is started anew, and both came back by themselves.
        lock(&w.store).sign_in(2);
        w.consider();
        assert_eq!(lock(&w.store).offered(), None);
    }
    #[test]
    fn it_is_offered_once_and_can_be_forgotten() {
        let f = Folder::new();
        let (w, m) = made(&f);
        lock(&w.store).sign_in(1);
        w.keep(1);
        lock(&w.store).sign_in(2);
        lock(&m.windows).clear();
        w.consider();
        assert!(lock(&w.store).offered().is_some());
        assert!(lock(&m.starts).is_empty(), "nothing opens by itself");
        w.dismiss();
        w.consider();
        assert!(w.look(|s| s.offered().is_none() && s.before().is_some()));
        w.open_before().unwrap();
        wait("both", || lock(&m.starts).len() == 2);
        wait("the end", || w.going().is_none());
        w.set(Settings { forgetful: true, ..Settings::default() });
        w.keep(2);
        assert!(w.look(|s| s.before().is_none()));
        assert!(w.open_before().is_err());
    }
    #[test]
    fn a_set_takes_over_the_places_of_now() {
        let f = Folder::new();
        let (w, m) = made(&f);
        let id = w.make("Work").unwrap();
        lock(&m.windows).remove(1);
        lock(&m.windows)[0].area = area(2600, 300, 500, 500);
        w.update(id).unwrap();
        let s = lock(&w.store).get(id).unwrap().clone();
        let p = |i: usize| s.items[i].place.unwrap();
        assert_eq!((p(0).area, p(0).screen), (area(2600, 300, 500, 500), 2));
        assert_eq!((p(1).area, p(1).screen), (area(-1900, 100, 900, 600), 0), "what is not open stays");
    }
}
