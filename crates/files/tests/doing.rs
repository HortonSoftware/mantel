//! The window and the engine together, on real files in a scratch folder: what is pressed here is done by Windows, and every file is looked
//! at afterwards. All of it is on a window station that nobody sees, with a clipboard apart from the real one.
#[allow(dead_code)]
mod lab;

use lab::*;
use mantel_files::disk;
use mantel_files::made::{Blind, Fixed};
use mantel_files::out::{pasted, Real as Hands};
use mantel_files::page::{Do, Page};
use mantel_files::seen::*;
use mantel_files::window::{Parts, Shared};
use mantel_files::work::{Job, Real, Task, Work};
use mantel_kit::compose::Gfx;
use mantel_kit::dropped::{Effect, Held, May};
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::window::{App, Handle};
use mantel_kit::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_DELETE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN};

const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const SHIFT: Mods = Mods { shift: true, ..NONE };
const LONG: Duration = Duration::from_secs(40);

/// The real engine. Nothing that lies outside of the scratch folder gets to it.
struct Guarded {
    real: Real,
    only: PathBuf,
    asked: Mutex<Vec<Job>>,
}
impl Work for Guarded {
    fn begin(&self, job: Job, owner: isize, told: Told) -> Box<dyn Task> {
        // Not dropped: the folder belongs to the test.
        std::mem::ManuallyDrop::new(Scratch(self.only.clone())).check(&job);
        self.asked.lock().unwrap().push(job.clone());
        self.real.begin(job, owner, told)
    }
    fn remember(&self, what: &[PathBuf]) {
        self.real.remember(what)
    }
    fn last(&self) -> Option<String> {
        self.real.last()
    }
    fn which(&self) -> Option<u64> {
        self.real.which()
    }
    fn undo(&self, which: Option<u64>, owner: isize, told: Told) -> Option<Box<dyn Task>> {
        self.real.undo(which, owner, told)
    }
}

/// What all windows of the program share.
struct Program {
    s: Scratch,
    shared: Arc<Shared>,
    work: Arc<Guarded>,
    hands: Arc<Hands>,
    gfx: Rc<Gfx>,
    _drawing: system::Drawing,
}
impl Program {
    fn window(&self, at: &str) -> Desk {
        // Questions and the clipboard belong to a window, and this one stands for ours.
        let window = Handle::of(HWND(owner() as _));
        let page = Page::new(self.shared.clone(), Arc::default(), self.hands.clone(), Place::Folder(self.s.at(at)));
        let mut d = Desk { gfx: self.gfx.clone(), st: State::default(), page, rec: Record::default(), window };
        let folder = self.s.at(at);
        d.until("the folder", |d| d.page.on_view().how == How::Ready && d.page.on_view().folder() == Some(&*folder));
        d
    }
    fn asked(&self) -> usize {
        self.work.asked.lock().unwrap().len()
    }
}
/// Runs it over there, on a thread like that of a window.
fn on_a_desk(test: &str, real: fn() -> Real, f: fn(&Program)) {
    // Nearly all of them copy or cut something.
    if !hidden_with_clipboard(test) {
        return;
    }
    let done = std::thread::scope(|t| {
        let run = || {
            let s = Scratch::new(test);
            let work = Arc::new(Guarded { real: real(), only: s.0.clone(), asked: Mutex::default() });
            let _drawing = system::prepare_thread().unwrap();
            let w = work.clone();
            let shared = Shared::new(None, |_| Parts { disk: Arc::new(disk::Real::new()), places: Arc::new(Fixed(Arc::default())), pictures: Box::new(|_| Arc::new(Blind)), work: w });
            let hands = Hands::new(shared.clone());
            f(&Program { s, shared, work, hands, gfx: Gfx::new().unwrap(), _drawing });
        };
        t.spawn(run).join()
    });
    if let Err(e) = done {
        std::panic::resume_unwind(e);
    }
}

/// One window without its frame: keys and clicks go the way they go in a real one.
struct Desk {
    gfx: Rc<Gfx>,
    st: State,
    page: Page,
    rec: Record<Do>,
    window: Handle,
}
impl Desk {
    fn paint(&mut self) {
        self.page.before(&mut self.st, self.window);
        let (t, page) = (Tokens::new(true, rgb(0x8b7cff)), &mut self.page);
        self.rec = offscreen::record(&self.gfx, &t, &mut self.st, 0, &mut |ui| page.view(ui, rect(0.0, 40.0, 900.0, 520.0))).unwrap();
    }
    fn until(&mut self, what: &str, is: impl Fn(&Desk) -> bool) {
        let end = Instant::now() + LONG;
        loop {
            self.paint();
            if is(self) {
                return;
            }
            assert!(Instant::now() < end, "{what}: {:?}, windows {:?}", self.words(), windows_here());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn words(&self) -> Vec<&str> {
        self.rec.spots.iter().map(|s| s.name.as_str()).collect()
    }
    fn took(&mut self, s: Step<Do>) {
        if let Some(a) = s.act {
            self.page.act(a, &mut self.st, self.window);
        }
        if let Some((id, a, x, y)) = s.menu {
            self.page.menu(id, a, x, y);
        }
        self.paint();
    }
    fn press(&mut self, k: Key, m: Mods) {
        let s = self.st.key(&self.rec, k, m);
        if s.used {
            return self.took(s);
        }
        self.page.key(k, m, &mut self.st, self.window);
        self.paint();
    }
    fn types(&mut self, s: &str) {
        for c in s.chars() {
            self.press(if c == ' ' { Key::Space } else { Key::Char(c) }, NONE);
        }
    }
    fn at(&self, name: &str) -> (f32, f32) {
        let s = self.rec.spots.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", self.words()));
        let r = self.rec.place(s, &self.st);
        (r.cx(), r.cy())
    }
    fn click(&mut self, name: &str, m: Mods) {
        let (x, y) = self.at(name);
        let s = self.st.pointer_down(&self.rec, x, y, m);
        self.took(s);
        let s = self.st.pointer_up(&self.rec, x, y);
        self.took(s);
    }
    fn go(&mut self, to: &Path) {
        self.page.act(Act { id: "path".into(), action: Do::Path, value: Some(Value::Text(to.to_str().unwrap().into())) }, &mut self.st, self.window);
        self.until("the other folder", |d| d.page.on_view().how == How::Ready && d.page.on_view().folder() == Some(to));
    }
    fn chosen(&self) -> Vec<&str> {
        self.rec.spots.iter().filter(|s| s.role == Role::Row && s.on == Some(true)).map(|s| s.name.as_str()).collect()
    }
    fn chooses(&mut self, all: &[&str]) {
        self.until(&format!("{all:?} is chosen"), |d| d.chosen() == all);
    }
    fn names(&self) -> Vec<String> {
        let v = self.page.on_view();
        (0..v.count()).map(|i| v.item(i).name.to_string_lossy().into_owned()).collect()
    }
    fn lists(&mut self, all: &[&str]) {
        self.until(&format!("{all:?} is there"), |d| d.names() == all);
    }
    fn field(&self) -> Option<String> {
        self.rec.spots.iter().find(|s| s.name == "Name" && s.role == Role::Field).and_then(|s| s.value.clone())
    }
    fn says(&mut self, words: &str) {
        self.until(words, |d| d.words().iter().any(|w| w.contains(words)));
    }
    fn undoes(&mut self, what: &str) {
        self.press(Key::Char('z'), CTRL);
        self.says(&format!("Undone: {what}"));
    }
    fn undo_button(&self) -> bool {
        self.words().contains(&"Undo")
    }
    /// Until Windows asks something. That gets this answer.
    fn answers(&mut self, word: &str) {
        let end = Instant::now() + LONG;
        let q = loop {
            self.paint();
            if let Some(q) = question() {
                break q;
            }
            assert!(Instant::now() < end, "no question: {:?}", self.words());
        };
        q.answer(word);
    }
    /// Holds these over something, and lets them go there.
    fn drops(&mut self, files: &[PathBuf], mods: Mods, name: &str) -> (Effect, Option<Arc<AtomicBool>>) {
        let at = if name.is_empty() { (500.0, 480.0) } else { self.at(name) };
        let held = Held { files: Rc::new(files.to_vec()), at, mods, may: May { copy: true, moves: true } };
        let over = |d: &Desk| d.rec.hit(at.0, at.1, &d.st).and_then(|s| s.action);
        let a = self.page.held(&held, over(self), &mut self.st);
        self.paint();
        let done = self.page.let_go(&held, over(self), &mut self.st, self.window);
        self.paint();
        (a.effect, done)
    }
}

#[test]
fn doing_names_and_new_folders() {
    on_a_desk("doing_names_and_new_folders", real, |p| {
        p.s.make(&["a\\boat.txt=1", "a\\dock.txt=2", "a\\New folder\\x=3"]);
        let before = p.s.all();
        let mut d = p.window("a");
        d.click("boat.txt", NONE);
        d.press(Key::F(2), NONE);
        d.types("dock");
        d.press(Key::Enter, NONE);
        d.says("There is already");
        assert_eq!((p.s.all(), p.asked()), (before.clone(), 0));
        d.press(Key::Char('a'), CTRL);
        d.types("ship.txt");
        d.press(Key::Enter, NONE);
        d.chooses(&["ship.txt"]);
        assert_eq!(p.s.under("a"), ["New folder\\", "New folder\\x=3", "dock.txt=2", "ship.txt=1"]);
        // Only the size of the letters.
        d.press(Key::F(2), NONE);
        d.types("SHIP");
        d.press(Key::Enter, NONE);
        d.chooses(&["SHIP.txt"]);
        d.undoes("rename of \u{201c}ship.txt\u{201d}");
        d.undoes("rename of \u{201c}boat.txt\u{201d}");
        d.chooses(&["boat.txt"]);
        assert_eq!(p.s.all(), before);

        // The name is taken, so it gets a number, and it is that one whose name is written.
        d.press(Key::Char('n'), Mods { shift: true, ..CTRL });
        d.until("its name", |d| d.field().as_deref() == Some("New folder (2)"));
        assert_eq!(p.s.under("a"), ["New folder (2)\\", "New folder\\", "New folder\\x=3", "boat.txt=1", "dock.txt=2"]);
        d.types("Sails");
        d.press(Key::Enter, NONE);
        d.chooses(&["Sails"]);
        assert_eq!(p.s.under("a"), ["New folder\\", "New folder\\x=3", "Sails\\", "boat.txt=1", "dock.txt=2"]);
        d.undoes("rename of \u{201c}New folder (2)\u{201d}");
        d.undoes("new folder \u{201c}New folder (2)\u{201d}");
        assert_eq!((p.s.all(), p.s.bin(), p.work.last()), (before, vec![], None));
        d.lists(&["New folder", "boat.txt", "dock.txt"]);
        // Nothing is left, and one more press does nothing.
        d.press(Key::Char('z'), CTRL);
        assert_eq!(p.asked(), 4);
    });
}

#[test]
fn doing_copy_and_paste() {
    on_a_desk("doing_copy_and_paste", real, |p| {
        p.s.make(&["a\\boat.txt=1", "a\\dock.txt=2", "a\\Sails\\x=3", "a\\left=4", "b\\"]);
        let before = p.s.all();
        let mut d = p.window("a");
        d.click("Sails", NONE);
        d.click("boat.txt", CTRL);
        d.click("dock.txt", CTRL);
        d.press(Key::Char('c'), CTRL);
        assert!(pasted().is_some_and(|c| !c.cut && c.paths == [p.s.at("a\\Sails"), p.s.at("a\\boat.txt"), p.s.at("a\\dock.txt")]));
        d.go(&p.s.at("b"));
        d.press(Key::Char('v'), CTRL);
        d.chooses(&["Sails", "boat.txt", "dock.txt"]);
        assert_eq!(
            (p.s.under("b"), p.s.under("a")),
            (
                vec!["Sails\\".into(), "Sails\\x=3".into(), "boat.txt=1".into(), "dock.txt=2".to_string()],
                vec!["Sails\\".into(), "Sails\\x=3".into(), "boat.txt=1".into(), "dock.txt=2".into(), "left=4".to_string()]
            )
        );
        d.undoes("copy of 3 items");
        d.lists(&[]);
        assert_eq!((p.s.all(), p.s.bin()), (before.clone(), vec!["b\\Sails".into(), "b\\boat.txt".into(), "b\\dock.txt".to_string()]));
        // Beside itself. What was copied can be pasted again.
        d.go(&p.s.at("a"));
        d.press(Key::Char('v'), CTRL);
        d.chooses(&["Sails - Copy", "boat - Copy.txt", "dock - Copy.txt"]);
        let copies = ["Sails - Copy\\", "Sails - Copy\\x=3", "Sails\\", "Sails\\x=3", "boat - Copy.txt=1", "boat.txt=1", "dock - Copy.txt=2", "dock.txt=2", "left=4"];
        assert_eq!(p.s.under("a"), copies);
        d.undoes("copy of 3 items");
        assert_eq!(p.s.all(), before);
        assert!(pasted().is_some());
    });
}

#[test]
fn doing_cut_and_paste() {
    on_a_desk("doing_cut_and_paste", real, |p| {
        p.s.make(&["a\\boat.txt=1", "a\\dock.txt=2", "b\\"]);
        let before = p.s.all();
        let mut d = p.window("a");
        // Taken back before anything has come of it.
        d.click("boat.txt", NONE);
        d.press(Key::Char('x'), CTRL);
        assert!(pasted().is_some_and(|c| c.cut));
        d.press(Key::Escape, NONE);
        assert_eq!((pasted(), p.s.all(), p.asked()), (None, before.clone(), 0));

        // Not the same one first: that would be a double-click.
        d.click("dock.txt", NONE);
        d.click("boat.txt", CTRL);
        assert_eq!(d.chosen(), ["boat.txt", "dock.txt"]);
        d.press(Key::Char('x'), CTRL);
        assert_eq!(p.s.all(), before);
        d.go(&p.s.at("b"));
        d.press(Key::Char('v'), CTRL);
        d.chooses(&["boat.txt", "dock.txt"]);
        assert_eq!(p.s.all(), ["a\\", "b\\", "b\\boat.txt=1", "b\\dock.txt=2"]);
        // Whoever has cut them hears of it first.
        d.until("nothing to paste", |_| pasted().is_none());
        d.press(Key::Char('v'), CTRL);
        assert_eq!(p.asked(), 1, "it can be pasted once");
        d.undoes("move of 2 items");
        assert_eq!((p.s.all(), p.s.bin()), (before, vec![]));

        // One of them is not moved, so it is still cut.
        p.s.make(&["b\\boat.txt=old"]);
        d.go(&p.s.at("a"));
        d.press(Key::Char('a'), CTRL);
        d.press(Key::Char('x'), CTRL);
        d.go(&p.s.at("b"));
        d.press(Key::Char('v'), CTRL);
        d.answers("Don't");
        d.lists(&["boat.txt", "dock.txt"]);
        d.says("Moved");
        assert_eq!(p.s.all(), ["a\\", "a\\boat.txt=1", "b\\", "b\\boat.txt=old", "b\\dock.txt=2"]);
        assert!(pasted().is_some_and(|c| c.cut));
        d.undoes("move of \u{201c}dock.txt\u{201d}");
        assert_eq!(p.s.all(), ["a\\", "a\\boat.txt=1", "a\\dock.txt=2", "b\\", "b\\boat.txt=old"]);
    });
}

#[test]
fn doing_delete_and_undo() {
    on_a_desk("doing_delete_and_undo", real, |p| {
        p.s.make(&["a\\boat.txt=1", "a\\crew.txt=2", "a\\dock.txt=3", "a\\Sails\\x=4"]);
        let before = p.s.all();
        let mut d = p.window("a");
        d.click("Sails", NONE);
        d.click("boat.txt", CTRL);
        d.press(Key::Delete, NONE);
        d.lists(&["crew.txt", "dock.txt"]);
        d.until("the button", |d| d.undo_button());
        // Nothing is chosen, so the key that was meant for one thing does not go on.
        d.press(Key::Delete, NONE);
        d.press(Key::Delete, SHIFT);
        assert_eq!((p.asked(), d.chosen().len()), (1, 0));
        assert_eq!((p.s.under("a"), p.s.bin()), (vec!["crew.txt=2".into(), "dock.txt=3".to_string()], vec!["a\\Sails".into(), "a\\boat.txt".to_string()]));
        d.click("Undo", NONE);
        d.chooses(&["Sails", "boat.txt"]);
        assert_eq!((p.s.all(), p.s.bin()), (before.clone(), vec![]));
        assert!(!d.undo_button());

        // For good: first asked, and then nothing brings it back.
        d.click("crew.txt", NONE);
        d.press(Key::Delete, SHIFT);
        d.says("for good?");
        d.press(Key::Escape, NONE);
        assert_eq!((p.s.all(), p.asked()), (before, 1));
        d.press(Key::Delete, SHIFT);
        d.click("Delete", NONE);
        d.lists(&["Sails", "boat.txt", "dock.txt"]);
        d.says("Deleted \u{201c}crew.txt\u{201d} for good");
        assert_eq!((p.s.under("a"), p.s.bin(), d.undo_button()), (vec!["Sails\\".into(), "Sails\\x=4".into(), "boat.txt=1".into(), "dock.txt=3".to_string()], vec![], false));
        assert_eq!(p.work.last(), None);
    });
}

#[test]
fn doing_moves_by_letting_go() {
    on_a_desk("doing_moves_by_letting_go", real, |p| {
        p.s.make(&["a\\Sails\\x=3", "a\\boat.txt=1", "b\\crew.txt=2"]);
        let before = p.s.all();
        let mut d = p.window("a");
        let ended = |f: Option<Arc<AtomicBool>>| {
            let f = f.expect("another program waits for it");
            // Not painted in between: a key at this moment counts as well.
            let end = Instant::now() + LONG;
            while !f.load(SeqCst) {
                assert!(Instant::now() < end, "the end");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // Onto a folder in the list, on the same drive.
        let (effect, f) = d.drops(&[p.s.at("a\\boat.txt")], NONE, "Sails");
        assert_eq!(effect, Effect::Move);
        ended(f);
        assert_eq!(p.s.under("a"), ["Sails\\", "Sails\\boat.txt=1", "Sails\\x=3"]);
        d.undoes("move of \u{201c}boat.txt\u{201d}");
        assert_eq!(p.s.all(), before);
        d.lists(&["Sails", "boat.txt"]);
        // From elsewhere into the open folder, as a copy.
        let (effect, f) = d.drops(&[p.s.at("b\\crew.txt")], CTRL, "");
        assert_eq!(effect, Effect::Copy);
        ended(f);
        d.chooses(&["crew.txt"]);
        assert_eq!((p.s.under("a"), p.s.under("b")), (vec!["Sails\\".into(), "Sails\\x=3".into(), "boat.txt=1".into(), "crew.txt=2".to_string()], vec!["crew.txt=2".to_string()]));
        d.undoes("copy of \u{201c}crew.txt\u{201d}");
        assert_eq!((p.s.all(), p.s.bin()), (before.clone(), vec!["a\\crew.txt".to_string()]));
        d.lists(&["Sails", "boat.txt"]);
        // Where it is already, and a folder onto itself.
        let n = p.asked();
        assert_eq!(d.drops(&[p.s.at("a\\boat.txt")], NONE, "").0, Effect::None);
        assert_eq!(d.drops(&[p.s.at("a\\Sails")], NONE, "Sails").0, Effect::None);
        assert_eq!((p.asked(), p.s.all()), (n, before));
    });
}

/// Another program writes into the open folder all the time. Whoever wants to rename or delete a folder above it is not held up by us.
#[test]
fn doing_above_a_folder_that_is_written_to() {
    on_a_desk("doing_above_a_folder_that_is_written_to", real, |p| {
        p.s.make(&["up\\above\\shown\\a=1"]);
        let mut d = p.window("up\\above\\shown");
        let stop = AtomicBool::new(false);
        std::thread::scope(|t| {
            let at = |n: &str| p.s.at(n);
            let (both, stop) = ([at("up\\above\\shown"), at("up\\other\\shown")], &stop);
            t.spawn(move || {
                let mut n = 0;
                while !stop.load(SeqCst) {
                    n += 1;
                    // Under either name; between them it is nowhere.
                    for f in &both {
                        if f.is_dir() {
                            let _ = std::fs::write(f.join("log"), n.to_string());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
            });
            for i in 0..12 {
                let (from, to) = if i % 2 == 0 { ("above", "other") } else { ("other", "above") };
                (0..20).for_each(|_| {
                    d.paint();
                    std::thread::sleep(Duration::from_millis(15));
                });
                let end = Instant::now() + Duration::from_secs(5);
                // The other program has it open for a moment now and then, which is not our doing.
                while let Err(e) = std::fs::rename(at("up").join(from), at("up").join(to)) {
                    assert!(Instant::now() < end, "{i}: {e}");
                    std::thread::sleep(Duration::from_millis(7));
                }
                d.go(&at("up").join(to).join("shown"));
            }
            stop.store(true, SeqCst);
        });
        // And by our own engine, which would ask if something had it open.
        for n in ["b", "c", "d"] {
            std::fs::write(p.s.at("up\\above\\shown").join(n), n).unwrap();
        }
        let job = Job::Recycle(vec![p.s.at("up\\above")]);
        assert_eq!(p.s.run(&p.work.real, job), done(&[]));
        assert_eq!(p.s.all(), ["up\\"]);
        // Once we look again. Nothing but this brings the window to it.
        d.paint();
    });
}

#[test]
fn doing_in_two_windows() {
    on_a_desk("doing_in_two_windows", real, |p| {
        p.s.make(&["a\\boat.txt=1", "a\\crew.txt=2", "b\\"]);
        let before = p.s.all();
        let (mut a, mut b) = (p.window("a"), p.window("b"));
        a.click("boat.txt", NONE);
        a.press(Key::Char('x'), CTRL);
        b.press(Key::Char('v'), CTRL);
        b.chooses(&["boat.txt"]);
        a.lists(&["crew.txt"]);
        b.until("the button", |d| d.undo_button());
        // The other window does something, so the button here is for nothing any more.
        a.click("crew.txt", NONE);
        a.press(Key::Delete, NONE);
        a.until("the button", |d| d.undo_button());
        b.until("no button", |d| !d.undo_button());
        assert_eq!((p.s.all(), p.s.bin()), (vec!["a\\".into(), "b\\".into(), "b\\boat.txt=1".to_string()], vec!["a\\crew.txt".to_string()]));
        // What was done last goes back first, in whichever window that is asked for.
        b.undoes("delete of \u{201c}crew.txt\u{201d}");
        a.lists(&["crew.txt"]);
        a.undoes("move of \u{201c}boat.txt\u{201d}");
        b.lists(&[]);
        assert_eq!((p.s.all(), p.s.bin(), p.work.last()), (before, vec![], None));
    });
}

/// A window goes while it copies. The copy goes on, and another window can take it back.
#[test]
fn doing_goes_on_when_its_window_closes() {
    on_a_desk(
        "doing_goes_on_when_its_window_closes",
        || real_but("slow"),
        |p| {
            p.s.make(&["a\\y=1", "a\\z=2", "b\\"]);
            large(&p.s.at("a\\y"), 20);
            let mut d = p.window("a");
            d.press(Key::Char('a'), CTRL);
            d.press(Key::Char('c'), CTRL);
            d.go(&p.s.at("b"));
            d.press(Key::Char('v'), CTRL);
            d.until("the first file", |_| p.s.at("b\\y").exists());
            d.says("Copying 2 items");
            let w = d.window;
            // Windows' own window about it does not lock ours.
            waits("how far it is", || windows_here().iter().any(|w| progress(&w.2)));
            // SAFETY: a plain question.
            assert!(unsafe { IsWindowEnabled(w.hwnd()) }.as_bool());
            drop(d);
            close(w.hwnd().0 as isize);
            assert!(!p.s.at("b\\z").exists(), "it was over already");
            let mut d = p.window("b");
            d.until("the end", |_| p.work.last().is_some());
            assert_eq!(p.s.under("b"), [format!("y:{}", 20 << 20), "z=2".into()]);
            d.undoes("copy of 2 items");
            assert_eq!(p.s.under("b"), [] as [String; 0]);
            // And it can be stopped, with nothing left half done.
            d.press(Key::Char('v'), CTRL);
            d.until("the first file", |_| p.s.at("b\\y").exists());
            d.says("Copying 2 items");
            d.click("Stop", NONE);
            d.says("Stopped");
            assert!(p.s.under("b").iter().all(|f| *f == format!("y:{}", 20 << 20)), "{:?}", p.s.under("b"));
            assert_eq!(p.s.under("a"), [format!("y:{}", 20 << 20), "z=2".into()]);
        },
    );
}
fn large(p: &Path, megabytes: u64) {
    std::fs::write(p, vec![7u8; (megabytes << 20) as usize]).unwrap();
}

// The whole program.

fn waits(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + LONG;
    while !is() {
        assert!(Instant::now() < end, "{what}: {:?}", windows_here());
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// Chooses all of these, as a program does that reads the screen.
fn chooses(w: HWND, all: &[String]) {
    // SAFETY: objects of this thread.
    unsafe {
        let a: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
        // It would try for two seconds each time to give the window the focus, which nothing has here.
        a.SetAutoSetFocus(false).unwrap();
        let root = a.ElementFromHandle(w).unwrap();
        for n in all {
            let is = a.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(BSTR::from(n))).unwrap();
            let end = Instant::now() + LONG;
            let row = loop {
                match root.FindFirst(TreeScope_Descendants, &is) {
                    Ok(r) => break r,
                    Err(e) => assert!(Instant::now() < end, "no {n}: {e}"),
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let row: IUIAutomationSelectionItemPattern = row.GetCurrentPatternAs(UIA_SelectionItemPatternId).unwrap();
            row.AddToSelection().unwrap();
            waits("it is chosen", || row.CurrentIsSelected().is_ok_and(|b| b.as_bool()));
        }
    }
}
/// Core starts the module as it is installed, and that opens real windows here. The last one closes while it deletes, and in the middle of
/// another job Core stops the module. Both jobs go on to their end.
#[test]
fn doing_goes_on_without_the_program() {
    use mantel_hub::{Core, Home, Times};
    use mantel_protocol::pipe::{connect, PipeName};
    use mantel_protocol::{json, Call, Connection, Hello, Outcome, Role as Who};
    if !hidden_on_a_desktop("doing_goes_on_without_the_program") {
        return;
    }
    let s = Scratch::new("doing_goes_on_without_the_program");
    let files: Vec<String> = (10..20).map(|i| format!("boat {i}.txt")).collect();
    for f in &files {
        s.make(&[&format!("b one\\{f}=1"), &format!("b two\\{f}=2")]);
    }
    s.make(&["b one\\stays=3", "b two\\stays=4"]);
    let to = s.at("home\\modules\\files");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-files"), to.join("mantel-files.exe")).unwrap();
    std::fs::write(to.join("module.json"), include_str!("../module.json")).unwrap();
    // It goes on to the module and from there to its jobs. This process is only for this test.
    std::env::set_var("MANTEL_FILES_MADE", "slow");
    let pipe = PipeName::for_test("files-doing");
    let core = Core::start(Home::at(s.at("home")), &pipe, Times::default()).unwrap_or_else(|e| panic!("{e:?}"));
    let conn = Connection::open(connect(&pipe, LONG).unwrap().ends().unwrap(), &Hello::new("Bar", "0.0.1", Who::Bar), Arc::new(()), LONG).unwrap();
    let find = |name: &str| windows_here().into_iter().find(|w| w.2 == name && w.1.starts_with("Mantel.Kit")).map(|w| w.0);
    let left = |name: &str| s.under(name).len() - 1;
    // A window on the folder, and in it all of them go into the bin. Comes back when some have gone and some have not.
    let begins = |name: &str| {
        let end = Instant::now() + LONG;
        loop {
            match conn.call(Call::new("files", "open", json!({ "folder": s.at(name) }))).wait_for(LONG) {
                Some(Outcome::Ok { .. }) => break,
                // It is still starting.
                other => assert!(Instant::now() < end, "{other:?}"),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        waits("the window", || find(name).is_some());
        let w = find(name).unwrap();
        chooses(w, &files);
        // SAFETY: the window above.
        unsafe { PostMessageW(Some(w), WM_KEYDOWN, WPARAM(VK_DELETE.0 as usize), LPARAM(0)) }.unwrap();
        waits("the first is gone", || left(name) < files.len());
        w
    };
    let bin = |name: &str| s.bin().iter().filter(|p| p.starts_with(name)).count();

    let w = begins("b one");
    close(w.0 as isize);
    waits("the end of the window", || find("b one").is_none());
    assert!(left("b one") > 0, "it was over already");
    waits("all of it", || left("b one") == 0);
    assert_eq!((s.under("b one"), bin("b one")), (vec!["stays=3".to_string()], files.len()));

    // The module is still there, without a window.
    begins("b two");
    let began = Instant::now();
    core.quit();
    core.wait();
    eprintln!("Core was done after {:?}, with {} left to do", began.elapsed(), left("b two"));
    assert!(find("b two").is_none(), "the module has ended");
    assert!(left("b two") > 0, "it was over already");
    waits("all of it", || left("b two") == 0);
    assert_eq!((s.under("b two"), bin("b two")), (vec!["stays=4".to_string()], files.len()));
    // The process of a job goes a second after it.
    std::thread::sleep(Duration::from_millis(1500));
}
