//! What is asked for when somebody renames, moves, copies, deletes or makes something. No file is touched: [`Works`] writes the jobs down.
use super::*;
use crate::work::{self, Job};
use mantel_kit::dropped::May;

const HARBOUR: &str = r"C:\Harbour";
const DOWN: Mods = Mods { repeat: true, ..NONE };
const ALL: May = May { copy: true, moves: true };

fn paths(all: &[&str]) -> Vec<PathBuf> {
    all.iter().map(PathBuf::from).collect()
}
fn at_home(all: &[&str]) -> Vec<PathBuf> {
    all.iter().map(|n| Path::new(HARBOUR).join(n)).collect()
}
fn rename(from: &str, to: &str) -> Vec<Job> {
    vec![Job::Rename { what: Path::new(HARBOUR).join(from), name: to.into() }]
}
fn held(files: &[&str], mods: Mods) -> Held {
    Held { files: Rc::new(paths(files)), at: (500.0, 300.0), mods, may: ALL }
}
impl Desk {
    fn field(&self) -> Option<String> {
        self.rec.spots.iter().find(|s| s.name == "Name" && s.role == Role::Field).and_then(|s| s.value.clone())
    }
    fn says(&self, words: &str) -> bool {
        self.rec.spots.iter().any(|s| s.name.contains(words))
    }
    fn marked(&self) -> String {
        let l = &self.page.deeds.naming.as_ref().unwrap().line;
        let (from, to) = l.marked();
        l.text().chars().skip(from).take(to - from).collect()
    }
    fn swap(&self, from: &str, to: &str) {
        self.disk.change(HARBOUR, |a| a.iter_mut().filter(|i| i.name == from).for_each(|i| i.name = to.into()));
    }
    fn without(&self, gone: &[&str]) {
        self.disk.change(HARBOUR, |a| a.retain(|i| !gone.iter().any(|g| i.name == *g)));
    }
    fn with_new(&self, new: &[&str]) {
        self.disk.change(HARBOUR, |a| a.extend(new.iter().map(|n| item(n, 1, 1))));
    }
    fn beside(&mut self) {
        let s = self.st.pointer_down(&self.rec, 500.0, 480.0, NONE);
        self.took(s);
        let s = self.st.pointer_up(&self.rec, 500.0, 480.0);
        self.took(s);
    }
    /// Holds these over something by its name.
    fn over(&mut self, h: &Held, name: &str) -> Answer {
        let (x, y) = self.grip_of(name);
        let over = self.rec.hit(x, y, &self.st).and_then(|s| s.action);
        let a = self.page.held(&Held { at: (x, y), ..h.clone() }, over, &mut self.st);
        self.paint();
        a
    }
    fn lets_go(&mut self, h: &Held, name: &str) -> Option<Arc<AtomicBool>> {
        let (x, y) = self.grip_of(name);
        let over = self.rec.hit(x, y, &self.st).and_then(|s| s.action);
        let a = self.page.let_go(&Held { at: (x, y), ..h.clone() }, over, &mut self.st, Handle::default());
        self.paint();
        a
    }
    fn grip_of(&self, name: &str) -> (f32, f32) {
        if name.is_empty() {
            (500.0, 480.0)
        } else {
            self.at(name)
        }
    }
}

#[test]
fn rename_marks_the_name_and_asks_for_exactly_that() {
    let mut d = Desk::new(HARBOUR);
    d.press(Key::F(2), NONE);
    assert_eq!(d.field(), None, "nothing is chosen");
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    assert_eq!((d.field().as_deref(), d.marked().as_str(), d.focus().as_str()), (Some("boat.txt"), "boat", "Name"));
    // Letters and arrows are for the name now, and so is a key that deletes.
    d.types("red");
    d.press(Key::Delete, NONE);
    d.press(Key::Home, NONE);
    d.press(Key::Delete, NONE);
    assert_eq!(d.field().as_deref(), Some("edtxt"));
    d.press(Key::Escape, NONE);
    assert_eq!((d.field(), d.focus(), d.chosen(), d.work.asked()), (None, "boat.txt".into(), vec!["boat.txt".into()], vec![]));
    d.press(Key::F(2), NONE);
    d.types("ship");
    d.press(Key::Enter, NONE);
    assert_eq!((d.work.asked(), d.field(), d.focus()), (rename("boat.txt", "ship.txt"), None, "boat.txt".into()));
    d.swap("boat.txt", "ship.txt");
    d.paint();
    d.work.done(&[r"C:\Harbour\ship.txt"]);
    d.paint();
    assert_eq!((d.chosen(), d.focus()), (vec!["ship.txt".into()], "ship.txt".into()));
    // The same name is no job.
    d.press(Key::F(2), NONE);
    d.press(Key::Enter, NONE);
    assert_eq!((d.work.asked(), d.field()), (vec![], None));
    // Several have none in common.
    d.press(Key::Up, SHIFT);
    d.press(Key::F(2), NONE);
    assert_eq!(d.field(), None);
    // Of a folder all is marked.
    d.right("Sails");
    d.click("Rename", NONE);
    assert_eq!(d.marked(), "Sails");
}
#[test]
fn a_rename_ends_by_a_click_elsewhere_and_leaves_what_was_clicked() {
    for grid in [false, true] {
        let mut d = Desk::new(HARBOUR);
        if grid {
            d.click("Show as a grid", NONE);
        }
        d.click("boat.txt", NONE);
        d.press(Key::F(2), NONE);
        d.types("ship");
        d.click("dock.txt", NONE);
        assert_eq!((d.work.asked(), d.field(), d.chosen()), (rename("boat.txt", "ship.txt"), None, vec!["dock.txt".into()]), "{grid}");
        d.swap("boat.txt", "ship.txt");
        d.work.done(&[r"C:\Harbour\ship.txt"]);
        d.paint();
        assert_eq!(d.chosen(), ["dock.txt"]);
        // Beside everything.
        d.press(Key::F(2), NONE);
        d.types("pier");
        d.beside();
        assert_eq!((d.work.asked(), d.field()), (rename("dock.txt", "pier.txt"), None));
        // A slow second click begins nothing.
        d.click("echo.txt", NONE);
        d.page.click = None;
        d.click("echo.txt", NONE);
        assert_eq!(d.field(), None);
    }
}
#[test]
fn a_rename_that_cannot_be_says_why_and_stays() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    let write = |d: &mut Desk, s: &str| {
        d.press(Key::Char('a'), CTRL);
        d.press(Key::Delete, NONE);
        d.types(s);
        d.press(Key::Enter, NONE);
    };
    for (name, why) in [("a/b.txt", "cannot have any of these"), ("", "is needed"), ("boat.", "cannot end in"), ("nul.txt", "for itself"), ("DOCK.txt", "already \u{201c}dock.txt\u{201d}")] {
        write(&mut d, name);
        assert!(d.says(why), "{name}");
        assert_eq!((d.field().as_deref(), d.work.asked(), d.focus().as_str()), (Some(name), vec![], "Name"));
        d.press(Key::End, NONE);
        assert!(!d.says(why), "it goes with the next key");
    }
    // A click elsewhere does not make it possible either.
    write(&mut d, "a/b.txt");
    d.click("dock.txt", NONE);
    assert_eq!((d.field().as_deref(), d.work.asked()), (Some("a/b.txt"), vec![]));
    // Its own name in other letters is a new one.
    write(&mut d, "BOAT.txt");
    assert_eq!(d.work.asked(), rename("boat.txt", "BOAT.txt"));
}
#[test]
fn a_rename_asks_before_the_ending_changes() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    d.press(Key::Char('a'), CTRL);
    d.types("boat.md");
    d.press(Key::Enter, NONE);
    assert!(d.says("Change the ending from .txt to .md?") && d.work.asked().is_empty());
    assert_eq!(d.focus(), "Cancel");
    d.press(Key::Enter, NONE);
    assert_eq!((d.field().as_deref(), d.focus().as_str(), d.work.asked()), (Some("boat.md"), "Name", vec![]));
    d.press(Key::Enter, NONE);
    d.click("Change", NONE);
    assert_eq!((d.work.asked(), d.field()), (rename("boat.txt", "boat.md"), None));
    // By a click elsewhere, too. In a folder there is no ending, and large letters are none of another kind.
    d.click("dock.txt", NONE);
    d.press(Key::F(2), NONE);
    d.press(Key::Char('a'), CTRL);
    d.types("dock");
    d.click("echo.txt", NONE);
    assert!(d.says("Take off the ending .txt?"));
    d.press(Key::Escape, NONE);
    assert_eq!(d.field().as_deref(), Some("dock"));
    d.types(".TXT");
    d.press(Key::Enter, NONE);
    assert_eq!(d.work.asked(), rename("dock.txt", "dock.TXT"));
    d.click("Sails", NONE);
    d.press(Key::F(2), NONE);
    d.types("Sails.old");
    d.press(Key::Enter, NONE);
    assert_eq!(d.work.asked(), rename("Sails", "Sails.old"));
}
#[test]
fn a_rename_stays_with_its_file_whatever_the_folder_does() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    let ropes = r"C:\Harbour\Ropes";
    d.click("rope 005.txt", NONE);
    d.press(Key::F(2), NONE);
    d.types("long");
    // Others come before it, and it is far away.
    d.disk.change(ropes, |a| (0..40).for_each(|i| a.push(item(&format!("anchor {i}.txt"), 1, 1))));
    d.paint();
    let list = d.page.list();
    d.st.scroll_to(list, 9000.0);
    d.paint();
    d.paint();
    assert!(d.field().is_none() && d.page.deeds.naming.is_some() && d.work.asked().is_empty());
    d.press(Key::Char(' '), NONE);
    d.types("rope");
    assert_eq!(d.field().as_deref(), Some("long rope.txt"), "one sees what one writes");
    // Somebody else has renamed or deleted it: what was typed is still there, and no other file gets it.
    d.disk.change(ropes, |a| a.retain(|i| i.name != "rope 005.txt"));
    d.paint();
    assert_eq!(d.field().as_deref(), Some("long rope.txt"));
    d.press(Key::Enter, NONE);
    assert!(d.says("\u{201c}rope 005.txt\u{201d} is not here any more.") && d.work.asked().is_empty());
    d.disk.change(ropes, |a| a.push(item("rope 005.txt", 1, 1)));
    d.paint();
    d.press(Key::Enter, NONE);
    assert_eq!(d.work.asked(), [Job::Rename { what: Path::new(ropes).join("rope 005.txt"), name: "long rope.txt".into() }]);
    // Whoever leaves the folder means the file in that one.
    d.click("rope 007.txt", NONE);
    d.press(Key::F(2), NONE);
    d.types("short");
    d.press(Key::Back, NONE);
    d.press(Key::Up, ALT);
    assert_eq!(d.work.asked(), [Job::Rename { what: Path::new(ropes).join("rope 007.txt"), name: "short.txt".into() }]);
    assert_eq!((d.here().as_str(), d.field()), (HARBOUR, None));
}
#[test]
fn names_that_differ_only_in_case_are_two() {
    let disk = Folders::default();
    disk.put(r"C:\Two", vec![item("boat.txt", 1, 1), item("Boat.txt", 2, 1), item("rope.txt", 2, 1)]);
    let mut d = Desk::with(disk, r"C:\Two");
    d.click("Boat.txt", NONE);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(paths(&[r"C:\Two\Boat.txt"]))]);
    d.click("boat.txt", NONE);
    d.press(Key::Char('x'), CTRL);
    let more = |d: &Desk, n: &str| d.rec.spots.iter().find(|s| s.name == n).unwrap().value.clone().unwrap();
    assert!(more(&d, "boat.txt").ends_with("cut") && !more(&d, "Boat.txt").ends_with("cut"));
    d.press(Key::F(2), NONE);
    d.types("BOAT");
    d.press(Key::Enter, NONE);
    assert!(d.says("There is already \u{201c}Boat.txt\u{201d} here.") && d.work.asked().is_empty());
}
#[test]
fn a_new_folder_is_chosen_and_its_name_is_open() {
    let mut d = Desk::new(HARBOUR);
    d.press(Key::Char('f'), CTRL);
    d.types("boat");
    d.press(Key::Enter, NONE);
    let new = Mods { shift: true, ..CTRL };
    d.press(Key::Char('n'), Mods { repeat: true, ..new });
    assert_eq!(d.work.asked(), []);
    d.press(Key::Char('n'), new);
    d.press(Key::Char('n'), new);
    assert_eq!(d.work.asked(), [Job::Folder { inside: HARBOUR.into(), name: "New folder".into() }], "one at a time");
    assert_eq!(d.names().len(), 8, "a search would hide it");
    // It may be there before one hears of it, and the other way round.
    d.work.done(&[r"C:\Harbour\New folder (2)"]);
    d.paint();
    assert_eq!(d.field(), None);
    d.with_new(&["New folder (2)\\"]);
    d.paint();
    assert_eq!((d.chosen(), d.field().as_deref(), d.marked().as_str()), (vec!["New folder (2)".into()], Some("New folder (2)"), "New folder (2)"));
    d.types("Crew");
    d.press(Key::Enter, NONE);
    assert_eq!(d.work.asked(), rename("New folder (2)", "Crew"));
    // Whoever has begun with something else is not called away.
    d.beside();
    let s = d.st.context(&d.rec, 500.0, 500.0);
    d.took(s);
    d.click("New folder", NONE);
    d.click("boat.txt", NONE);
    d.with_new(&["New folder\\"]);
    d.work.done(&[r"C:\Harbour\New folder"]);
    d.paint();
    assert_eq!((d.chosen(), d.field()), (vec!["boat.txt".into()], None));
}
#[test]
fn delete_takes_what_is_chosen_once_and_nothing_after_it() {
    let mut d = Desk::new(HARBOUR);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [], "the focus alone is not enough");
    d.click("boat.txt", NONE);
    d.press(Key::Delete, NONE);
    d.press(Key::Delete, DOWN);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["boat.txt"]))]);
    d.without(&["boat.txt"]);
    d.paint();
    d.work.done(&[]);
    d.paint();
    assert_eq!((d.focus(), d.chosen()), ("buoy.txt".into(), vec![]), "the next one has the focus and is not chosen");
    assert!(d.says("Deleted \u{201c}boat.txt\u{201d}"));
    for m in [NONE, DOWN, SHIFT] {
        d.press(Key::Delete, m);
    }
    assert!(d.work.asked().is_empty() && d.rec.popup.is_none());
    // Enter there only says which one it would be.
    d.press(Key::Enter, NONE);
    assert_eq!((d.told.all().len(), d.chosen()), (0, vec!["buoy.txt".into()]));
    // Several, with some before and behind the one with the focus.
    d.click("anchor.png", NONE);
    d.click("crew.zip", SHIFT);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["anchor.png", "buoy.txt", "crew.zip"]))]);
    d.without(&["anchor.png", "buoy.txt", "crew.zip"]);
    d.work.done(&[]);
    d.paint();
    assert_eq!((d.focus(), d.chosen()), ("dock.txt".into(), vec![]));
    d.click("echo.txt", NONE);
    d.press(Key::Delete, NONE);
    d.without(&["echo.txt"]);
    d.paint();
    assert_eq!(d.focus(), "dock.txt", "at the end the one before");
}
#[test]
fn delete_leaves_what_the_search_or_the_view_hides() {
    let mut d = Desk::new(HARBOUR);
    d.press(Key::Char('a'), CTRL);
    d.press(Key::Char('f'), CTRL);
    d.types("bo");
    d.press(Key::Enter, NONE);
    assert_eq!(d.chosen(), ["boat.txt"]);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["boat.txt"]))]);
    // Hidden files were not seen, so all are only those that are.
    let mut d = Desk::new(HARBOUR);
    d.press(Key::Char('a'), CTRL);
    d.press(Key::Char('h'), CTRL);
    assert_eq!((d.names().len(), d.chosen().len()), (9, 8));
    d.press(Key::Char('h'), CTRL);
    d.press(Key::Delete, NONE);
    let Some(Job::Recycle(all)) = d.work.asked().pop() else { panic!() };
    assert!(all.len() == 8 && !all.contains(&Path::new(HARBOUR).join(".secret")));
    // One that has become hidden in the meantime is not chosen any more.
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.click("dock.txt", CTRL);
    d.disk.change(HARBOUR, |a| a.iter_mut().filter(|i| i.name == "dock.txt").for_each(|i| i.hidden = true));
    d.paint();
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["boat.txt"]))]);
}
#[test]
fn a_menu_never_ends_up_on_another_file() {
    let mut d = Desk::new(HARBOUR);
    d.right("boat.txt");
    d.without(&["boat.txt"]);
    d.paint();
    d.click("Delete", NONE);
    assert_eq!(d.work.asked(), []);
    // What comes while the menu is open is not chosen under it.
    d.told.board(&[r"C:\Else\new.txt"], false);
    d.press(Key::Char('v'), CTRL);
    d.work.asked();
    d.right("dock.txt");
    d.with_new(&["new.txt"]);
    d.work.done(&[r"C:\Harbour\new.txt"]);
    d.paint();
    d.click("Delete", NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["dock.txt"]))]);
    // While the next folder is on its way, one still sees the last one. Nothing is done to that.
    d.disk.say(r"C:\Harbour\Sails", None, How::Reading);
    d.click("Sails", NONE);
    d.press(Key::Enter, NONE);
    assert_eq!((d.here().as_str(), d.chosen()), (HARBOUR, vec!["Sails".into()]));
    for (k, m) in [(Key::Delete, NONE), (Key::Delete, SHIFT), (Key::F(2), NONE), (Key::Char('x'), CTRL), (Key::Char('v'), CTRL), (Key::Char('n'), Mods { shift: true, ..CTRL })] {
        // However slow this computer is, it has only just been opened.
        d.page.since = Instant::now() + Duration::from_secs(60);
        d.press(k, m);
    }
    assert!(d.work.asked().is_empty() && d.rec.popup.is_none() && d.field().is_none());
    assert_eq!((d.here().as_str(), d.chosen()), (HARBOUR, vec!["Sails".into()]));
    // After that one sees the next folder, and it is what the keys are for.
    d.page.since = Instant::now().checked_sub(HOLD).unwrap();
    d.paint();
    assert_eq!((d.here().as_str(), d.chosen()), (r"C:\Harbour\Sails", vec![]));
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), []);
    d.press(Key::Char('v'), CTRL);
    assert_eq!(d.work.asked(), [Job::Copy { what: vec![r"C:\Else\new.txt".into()], to: r"C:\Harbour\Sails".into() }]);
}
#[test]
fn deleting_for_good_is_asked_about_first() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::Delete, SHIFT);
    assert!(d.says("Delete \u{201c}boat.txt\u{201d} for good?"));
    assert_eq!((d.focus().as_str(), d.work.asked()), ("Cancel", vec![]));
    d.press(Key::Delete, Mods { repeat: true, ..SHIFT });
    d.press(Key::Delete, NONE);
    d.press(Key::Enter, NONE);
    assert_eq!((d.work.asked(), d.chosen(), d.rec.popup.is_some()), (vec![], vec!["boat.txt".into()], false));
    d.click("dock.txt", CTRL);
    d.press(Key::Delete, SHIFT);
    assert!(d.says("Delete 2 items for good?"));
    // What was named is what goes, even if the folder has changed.
    d.with_new(&["cable.txt"]);
    d.paint();
    d.click("Delete", NONE);
    assert_eq!((d.work.asked(), d.chosen()), (vec![Job::Erase(at_home(&["boat.txt", "dock.txt"]))], vec![]));
    d.without(&["boat.txt", "dock.txt"]);
    d.work.done(&[]);
    d.paint();
    assert!(d.says("Deleted 2 items for good") && !d.says("Undo"));
}
/// Two windows are done at the same moment, and this one hears of it after both.
#[test]
fn undo_beside_a_line_is_never_for_the_job_of_another_window() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::Delete, NONE);
    let _other = d.page.shared.parts.work.begin(Job::Recycle(at_home(&["crew.zip"])), 0, Arc::new(|| {}));
    d.work.say_of(0, work::State::Done(vec![]));
    d.work.say_of(1, work::State::Done(vec![]));
    d.paint();
    assert!(!d.rec.spots.iter().any(|s| s.name == "Undo"), "that would be the other one");
    // A menu that is open names one, and takes back that or nothing.
    let s = d.st.context(&d.rec, 500.0, 480.0);
    d.took(s);
    let _more = d.page.shared.parts.work.begin(Job::Recycle(at_home(&["dock.txt"])), 0, Arc::new(|| {}));
    d.work.done(&[]);
    d.click("Undo delete of \u{201c}crew.zip\u{201d}", NONE);
    assert_eq!(d.work.undone(), [] as [String; 0]);
}
#[test]
fn undo_takes_back_the_last_thing_and_the_button_only_its_own() {
    let mut d = Desk::new(HARBOUR);
    d.press(Key::Char('z'), CTRL);
    assert_eq!(d.work.count().0, 0);
    d.click("boat.txt", NONE);
    d.press(Key::Delete, NONE);
    d.press(Key::Char('z'), CTRL);
    assert_eq!(d.work.undone(), [] as [String; 0], "that is still under way, and before it was another one");
    d.without(&["boat.txt"]);
    d.work.done(&[]);
    d.paint();
    d.click("Undo", NONE);
    assert_eq!(d.work.undone(), ["Delete of \u{201c}boat.txt\u{201d}"]);
    d.with_new(&["boat.txt"]);
    d.work.done(&[r"C:\Harbour\boat.txt"]);
    d.paint();
    assert_eq!(d.chosen(), ["boat.txt"]);
    assert!(d.says("Undone: delete of \u{201c}boat.txt\u{201d}") && !d.rec.spots.iter().any(|s| s.name == "Undo"));
    // In the menu with its words, and by the key only once.
    for name in ["dock.txt", "echo.txt"] {
        d.click(name, NONE);
        d.press(Key::Delete, NONE);
        d.without(&[name]);
        d.work.done(&[]);
        d.paint();
    }
    let s = d.st.context(&d.rec, 500.0, 480.0);
    d.took(s);
    assert!(d.says("Undo delete of \u{201c}echo.txt\u{201d}"));
    d.press(Key::Escape, NONE);
    d.press(Key::Char('z'), Mods { repeat: true, ..CTRL });
    d.press(Key::Char('z'), CTRL);
    assert_eq!(d.work.undone().len(), 1);
    d.work.done(&[]);
    d.paint();
    // Another window has done something in the meantime: the button beside the line is gone with it.
    d.click("crew.zip", NONE);
    d.press(Key::Delete, NONE);
    d.work.done(&[]);
    d.paint();
    assert!(d.rec.spots.iter().any(|s| s.name == "Undo"));
    let other = d.page.shared.parts.work.begin(Job::Recycle(at_home(&["crew.zip"])), 0, Arc::new(|| {}));
    d.work.done(&[]);
    assert!(matches!(other.state(), work::State::Done(_)));
    d.page.act(Act { id: "undo".into(), action: Do::Undo, value: None }, &mut d.st, Handle::default());
    assert_eq!(d.work.undone(), [] as [String; 0]);
}
#[test]
fn cut_and_copy_and_paste() {
    let mut d = Desk::new(HARBOUR);
    for k in ['x', 'c'] {
        d.press(Key::Char(k), CTRL);
    }
    d.press(Key::Char('v'), CTRL);
    assert_eq!((d.told.all().len(), d.work.count().0), (0, 0), "nothing chosen, nothing on the clipboard");
    let pale = |d: &Desk| d.names().iter().filter(|n| d.page.deeds.pale(key(n.as_ref()))).cloned().collect::<Vec<_>>();
    d.click("boat.txt", NONE);
    d.click("dock.txt", CTRL);
    d.press(Key::Char('x'), CTRL);
    assert_eq!((d.told.all(), pale(&d)), (vec![r"cut C:\Harbour\boat.txt | C:\Harbour\dock.txt".into()], vec!["boat.txt".into(), "dock.txt".into()]));
    // Into where they are: nothing.
    d.press(Key::Char('v'), CTRL);
    assert_eq!(d.work.asked(), []);
    // Esc takes it back and leaves what is chosen.
    d.press(Key::Escape, NONE);
    assert_eq!((pale(&d).len(), d.chosen().len(), d.page.hands.pasted()), (0, 2, None));
    d.press(Key::Char('x'), CTRL);
    d.told.board(&[], false);
    d.paint();
    assert_eq!(pale(&d).len(), 0, "something else was copied elsewhere");
    // Into a chosen folder by its menu.
    d.press(Key::Char('x'), CTRL);
    d.told.all();
    d.right("Sails");
    d.click("Paste", NONE);
    d.press(Key::Char('v'), CTRL);
    assert_eq!(d.work.asked(), [Job::Move { what: at_home(&["boat.txt", "dock.txt"]), to: r"C:\Harbour\Sails".into() }]);
    d.work.done(&[r"C:\Harbour\Sails\boat.txt", r"C:\Harbour\Sails\dock.txt"]);
    d.without(&["boat.txt", "dock.txt"]);
    d.paint();
    assert_eq!(d.told.all(), [r"cut done C:\Harbour\boat.txt | C:\Harbour\dock.txt"]);
    assert!(d.says("Moved 2 items to \u{201c}Sails\u{201d}") && d.page.hands.pasted().is_none());
    assert_eq!(d.chosen(), ["Sails"]);
    // A copy, also of something in the same folder, is chosen once all of it is there.
    d.click("crew.zip", NONE);
    d.press(Key::Char('c'), CTRL);
    d.press(Key::Char('v'), CTRL);
    assert_eq!(d.work.asked(), [Job::Copy { what: at_home(&["crew.zip"]), to: HARBOUR.into() }]);
    d.told.board(&[r"D:\a.txt", r"D:\b.txt"], false);
    d.press(Key::Char('v'), CTRL);
    assert_eq!(d.work.asked(), [Job::Copy { what: paths(&[r"D:\a.txt", r"D:\b.txt"]), to: HARBOUR.into() }]);
    d.with_new(&["a.txt"]);
    d.work.done(&[r"C:\Harbour\a.txt", r"C:\Harbour\b.txt"]);
    d.paint();
    assert_eq!(d.chosen(), ["crew.zip"]);
    d.with_new(&["b.txt"]);
    d.paint();
    assert_eq!((d.chosen(), d.focus()), (vec!["a.txt".into(), "b.txt".into()], "a.txt".into()));
    // Never a folder into itself.
    d.told.board(&[HARBOUR], true);
    d.right("Sails");
    d.click("Paste", NONE);
    assert!(d.work.asked().is_empty() && d.says("A folder cannot go into itself."));
}
#[test]
fn what_was_only_partly_moved_stays_on_the_clipboard() {
    let mut d = Desk::new(HARBOUR);
    d.told.board(&[r"D:\a.txt", r"D:\b.txt"], true);
    d.press(Key::Char('v'), CTRL);
    d.work.say(work::State::Stopped(paths(&[r"C:\Harbour\a.txt"])));
    d.paint();
    assert!(d.says("Stopped") && d.page.hands.pasted().is_some());
    d.press(Key::Char('v'), CTRL);
    d.work.say(work::State::Failed("The disk is full.".into()));
    d.paint();
    assert!(d.says("The disk is full.") && d.page.hands.pasted().is_some());
}
#[test]
fn a_drop_moves_on_one_drive_and_copies_to_another() {
    use Effect::*;
    let (ctrl, shift, alt) = (CTRL, SHIFT, ALT);
    let of = |files: &[&str], to: &str, m| effect(&paths(files), Path::new(to), m, ALL);
    for (files, to, m, want) in [
        (&[r"C:\a\x.txt"][..], r"C:\b", NONE, Move),
        (&[r"c:\a\x.txt"], r"C:\b", NONE, Move),
        (&[r"C:\a\x.txt"], r"D:\b", NONE, Copy),
        (&[r"C:\a\x.txt", r"D:\a\y.txt"], r"D:\b", NONE, Copy),
        (&[r"C:\a\x.txt"], r"D:\b", shift, Move),
        (&[r"C:\a\x.txt"], r"C:\b", ctrl, Copy),
        (&[r"\\pier\one\x.txt"], r"\\PIER\one\b", NONE, Move),
        (&[r"\\pier\one\x.txt"], r"\\pier\two", NONE, Copy),
        // Where they are already.
        (&[r"C:\a\x.txt"], r"C:\A", NONE, None),
        (&[r"C:\a\x.txt"], r"C:\a", shift, None),
        (&[r"C:\a\x.txt"], r"C:\a", ctrl, Copy),
        (&[r"C:\a\x.txt", r"C:\b\y.txt"], r"C:\a", NONE, Move),
        // A folder into itself, or into something in it.
        (&[r"C:\a"], r"C:\a", ctrl, None),
        (&[r"C:\a"], r"C:\A\b\c", ctrl, None),
        (&[r"C:\a"], r"C:\ab", NONE, Move),
        (&[r"C:\a\x.txt"], r"C:\b", alt, None),
        (&[r"C:\a\x.txt"], r"C:\b", Mods { shift: true, ..ctrl }, None),
        (&[], r"C:\b", NONE, None),
    ] {
        assert_eq!(of(files, to, m), want, "{files:?} to {to} with {m:?}");
    }
    let lent = |m| effect(&paths(&[r"C:\a\x.txt"]), Path::new(r"C:\b"), m, May { copy: true, moves: false });
    assert_eq!((lent(NONE), lent(shift)), (Copy, None), "whoever only lends them");
}
#[test]
fn files_are_let_go_over_folders_places_and_the_path() {
    let mut d = Desk::new(HARBOUR);
    let new = held(&[r"C:\Else\new.txt"], NONE);
    let say = |a: Answer| a.words.map(|w| w.0.replace("%1", &w.1)).unwrap_or_default();
    for (over, words, to) in [
        ("Sails", "Move to Sails", r"C:\Harbour\Sails"),
        ("boat.txt", "Move to Harbour", HARBOUR),
        ("", "Move to Harbour", HARBOUR),
        ("Downloads", "Move to Downloads", r"C:\Users\someone\Downloads"),
        ("Work (D:)", "Copy to Work (D:)", r"D:\"),
    ] {
        assert_eq!(say(d.over(&new, over)), words);
        d.lets_go(&new, over);
        let what = paths(&[r"C:\Else\new.txt"]);
        let want = if to == r"D:\" { Job::Copy { what, to: to.into() } } else { Job::Move { what, to: to.into() } };
        assert_eq!(d.work.asked(), [want]);
    }
    // The first part of the path, which is the drive. "Harbour" alone is the last one.
    let own = held(&[r"C:\Harbour\boat.txt", r"C:\Harbour\Sails"], NONE);
    let c = |d: &Desk| Do::Crumb(1 + (d.page.hidden_crumbs.len()));
    let a = d.page.held(&own, Some(c(&d)), &mut d.st);
    assert_eq!(say(a), "Move to Windows (C:)");
    // Its own folder, itself, and what is no place at all.
    for over in ["", "boat.txt", "Sails", "Search", "Up"] {
        assert_eq!(d.over(&own, over), Answer::default(), "{over}");
        assert!(d.lets_go(&own, over).is_none());
    }
    assert_eq!(d.work.asked(), []);
    let copy = held(&[r"C:\Harbour\boat.txt"], CTRL);
    assert_eq!(say(d.over(&copy, "")), "Copy to Harbour");
    d.lets_go(&copy, "");
    assert_eq!(d.work.asked(), [Job::Copy { what: at_home(&["boat.txt"]), to: HARBOUR.into() }]);
    // Under a question nothing is taken, and where nothing is open there are only the places.
    d.click("boat.txt", NONE);
    d.press(Key::Delete, SHIFT);
    assert_eq!(d.page.held(&new, d.rec.hit(500.0, 480.0, &d.st).and_then(|s| s.action), &mut d.st), Answer::default());
    let mut d = Desk::new("");
    assert_eq!(say(d.over(&new, "Music")), "Move to Music");
    assert_eq!(d.page.held(&new, Some(Do::Beside), &mut d.st), Answer::default());
}
#[test]
fn whoever_lends_files_waits_until_they_are_there() {
    let mut d = Desk::new(HARBOUR);
    let done = d.lets_go(&held(&[r"D:\Temp\new.txt"], NONE), "").unwrap();
    d.paint();
    assert!(!done.load(std::sync::atomic::Ordering::SeqCst));
    d.with_new(&["new.txt"]);
    d.work.done(&[r"C:\Harbour\new.txt"]);
    d.paint();
    assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(d.chosen(), ["new.txt"]);
    assert!(d.says("Copied \u{201c}new.txt\u{201d}") && d.says("Undo"));
    // One of our own windows does not take them away, and is not to stand still.
    d.page.shared.pulling.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(d.lets_go(&held(&[r"D:\Temp\two.txt"], NONE), "").is_none());
    assert_eq!(d.work.asked().len(), 2);
}
#[test]
fn folders_spring_open_and_the_list_moves_near_its_edge() {
    let mut d = Desk::new(HARBOUR);
    let h = held(&[r"C:\Else\new.txt"], NONE);
    let late = Duration::from_millis(950);
    d.over(&h, "Ropes");
    assert!(d.page.deeds.marked(Do::Item(key("Ropes".as_ref()))));
    d.over(&h, "Ropes");
    assert_eq!(d.here(), HARBOUR);
    d.page.deeds.rested(late);
    d.over(&h, "Ropes");
    assert_eq!(d.here(), r"C:\Harbour\Ropes");
    let list = d.page.list();
    let v = d.page.area;
    let low = Held { at: (v.cx(), v.bottom() - 4.0), ..h.clone() };
    for _ in 0..4 {
        d.page.held(&low, Some(Do::List), &mut d.st);
        std::thread::sleep(Duration::from_millis(12));
        d.paint();
    }
    assert!(d.st.scroll(list) > 5.0, "{}", d.st.scroll(list));
    d.page.unheld(&mut d.st);
    let y = d.st.scroll(list);
    d.paint();
    assert_eq!((d.st.scroll(list), d.page.deeds.rolls(), d.page.deeds.marked(Do::List)), (y, false, false));
    // What is held does not open itself.
    d.press(Key::Backspace, NONE);
    let own = held(&[r"C:\Harbour\Sails"], NONE);
    d.over(&own, "Sails");
    d.page.deeds.rested(late);
    d.over(&own, "Sails");
    assert_eq!(d.here(), HARBOUR);
}
#[test]
fn a_frame_chooses_what_it_touches() {
    for grid in [false, true] {
        let mut d = Desk::new(HARBOUR);
        if grid {
            d.click("Show as a grid", NONE);
        }
        let draw = |d: &mut Desk, from: (f32, f32), to: (f32, f32), m: Mods| {
            let s = d.st.pointer_down(&d.rec, from.0, from.1, m);
            d.took(s);
            let s = d.st.pointer_move(&d.rec, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            d.took(s);
            let s = d.st.pointer_move(&d.rec, to.0, to.1);
            d.took(s);
        };
        let end = |d: &mut Desk, to: (f32, f32)| {
            let s = d.st.pointer_up(&d.rec, to.0, to.1);
            d.took(s);
        };
        let empty = (850.0, 500.0);
        let to = d.grip("dock.txt");
        draw(&mut d, empty, to, NONE);
        assert!(d.chosen().contains(&"dock.txt".into()) && d.chosen().contains(&"echo.txt".into()), "{grid} {:?}", d.chosen());
        assert!(!d.chosen().contains(&"boat.txt".into()));
        // It follows back, too.
        let s = d.st.pointer_move(&d.rec, empty.0 - 10.0, empty.1 - 10.0);
        d.took(s);
        assert_eq!(d.chosen().len(), 0);
        end(&mut d, empty);
        // With Ctrl what was chosen stays.
        d.click("boat.txt", NONE);
        draw(&mut d, empty, to, CTRL);
        end(&mut d, to);
        assert!(d.chosen().len() >= 3 && d.chosen()[0] == "boat.txt", "{:?}", d.chosen());
        assert_eq!((d.told.all().len(), d.work.count().0), (0, 0));
    }
    // Beside a name is empty space as well, but not once the row is chosen.
    let mut d = Desk::new(HARBOUR);
    let (x, y) = d.at("boat.txt");
    let s = d.st.pointer_down(&d.rec, x, y, NONE);
    d.took(s);
    let s = d.st.pointer_move(&d.rec, x, y + 40.0);
    d.took(s);
    assert_eq!((d.chosen(), d.told.all().len()), (vec!["boat.txt".into(), "buoy.txt".into()], 0));
    let s = d.st.pointer_up(&d.rec, x, y + 40.0);
    d.took(s);
    let s = d.st.pointer_down(&d.rec, x, y, NONE);
    d.took(s);
    let s = d.st.pointer_move(&d.rec, x, y + 40.0);
    d.took(s);
    assert_eq!(d.told.all(), [r"drag C:\Harbour\boat.txt | C:\Harbour\buoy.txt"]);
}
#[test]
fn a_frame_goes_on_beyond_the_edge() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    let list = d.page.list();
    let (x, y) = d.at("rope 003.txt");
    let s = d.st.pointer_down(&d.rec, x, y, NONE);
    d.took(s);
    for _ in 0..6 {
        let s = d.st.pointer_move(&d.rec, x + 9.0, d.page.area.bottom() + 40.0);
        d.took(s);
        std::thread::sleep(Duration::from_millis(12));
    }
    assert!(d.st.scroll(list) > 20.0 && d.page.deeds.rolls());
    let n = d.chosen().len();
    let s = d.st.pointer_up(&d.rec, x + 9.0, d.page.area.bottom() + 40.0);
    d.took(s);
    d.paint();
    assert!(!d.page.deeds.rolls() && d.chosen().len() >= n && d.chosen()[0] == "rope 003.txt");
}
#[test]
fn the_middle_button_opens_folders_in_another_window() {
    let mut d = Desk::new(HARBOUR);
    for name in ["Ropes", "boat.txt", "Music"] {
        let (x, y) = d.at(name);
        let a = d.rec.hit(x, y, &d.st).and_then(|s| s.action).unwrap();
        d.page.middle(a, &mut d.st, Handle::default());
    }
    assert_eq!((d.told.all(), d.chosen().len(), d.here().as_str()), (vec![r"window C:\Harbour\Ropes".into(), r"window C:\Users\someone\Music".into()], 0, HARBOUR));
}
#[test]
fn what_is_under_way_can_be_seen_and_stopped() {
    let mut d = Desk::new(HARBOUR);
    d.told.board(&[r"D:\a.mp4", r"D:\b.mp4"], false);
    d.press(Key::Char('v'), CTRL);
    d.work.say(work::State::Going(Some(500)));
    d.paint();
    assert!(!d.says("Copying"), "what is quick needs no line");
    let late = |d: &mut Desk| {
        d.page.deeds.doing.iter_mut().for_each(|x| x.since = x.since.checked_sub(QUICK).unwrap());
        d.paint();
    };
    late(&mut d);
    assert!(d.says("Copying 2 items"));
    d.press(Key::Char('v'), CTRL);
    d.work.say(work::State::Going(Some(100)));
    late(&mut d);
    assert!(d.says("Copying 4 items"));
    assert_eq!(doing_share(&d.page.deeds.doing), Some(0.3));
    // It is still there where nothing is open.
    d.page.go(Place::Start, Jump::Top, &d.st);
    d.paint();
    assert!(d.says("Copying 4 items"));
    d.click("Stop", NONE);
    assert_eq!(d.work.count(), (2, 2));
    d.press(Key::Back, NONE);
    // What went wrong stays until it is read, one after the other, or until one leaves.
    for (i, why) in ["No room.", "Not allowed."].iter().enumerate() {
        d.work.say_of(i, work::State::Failed(why.to_string()));
    }
    d.paint();
    assert!(d.says("No room.") && !d.says("Not allowed."));
    d.click("Dismiss", NONE);
    assert!(d.says("Not allowed."));
    d.press(Key::Backspace, NONE);
    assert!(!d.says("Not allowed."));
}
#[test]
fn a_folder_that_cannot_be_read_is_not_changed() {
    let mut d = Desk::new(HARBOUR);
    d.disk.say(r"C:\Closed", None, How::Failed(Why::Denied));
    d.told.board(&[r"D:\a.txt"], false);
    for at in [r"C:\Closed", ""] {
        d.page.go(if at.is_empty() { Place::Start } else { Place::Folder(at.into()) }, Jump::Top, &d.st);
        d.paint();
        for (k, m) in [(Key::Char('v'), CTRL), (Key::Char('n'), Mods { shift: true, ..CTRL }), (Key::Delete, NONE), (Key::F(2), NONE)] {
            d.press(k, m);
        }
        assert_eq!(d.page.held(&held(&[r"D:\a.txt"], NONE), Some(Do::List), &mut d.st), Answer::default());
        assert_eq!(d.work.count().0, 0, "{at}");
    }
    let disk = Folders::default();
    disk.say(r"C:\Closed", None, How::Failed(Why::Denied));
    let mut d = Desk::with(disk, r"C:\Closed");
    d.told.board(&[r"D:\a.txt"], false);
    let s = d.st.context(&d.rec, 600.0, 480.0);
    d.took(s);
    assert!(d.rec.popup.is_some() && !d.says("New folder") && !d.says("Paste"));
}
#[test]
fn a_new_folder_leaves_the_field_that_one_writes_in() {
    let new = Mods { shift: true, ..CTRL };
    for (k, field) in [('f', SEARCH), ('l', PATH)] {
        let mut d = Desk::new(HARBOUR);
        d.press(Key::Char('n'), new);
        d.work.asked();
        d.press(Key::Char(k), CTRL);
        d.types("bo");
        d.with_new(&["New folder\\"]);
        d.work.done(&[r"C:\Harbour\New folder"]);
        d.paint();
        d.types("a");
        d.press(Key::Backspace, NONE);
        assert_eq!((d.field(), d.st.focus(), d.chosen(), d.work.asked()), (None, Some(field.into()), vec![], vec![]), "{field}");
        let text = if k == 'f' { d.page.search.text() } else { d.page.path.as_ref().unwrap().text() };
        assert_eq!(text, "bo");
        // Asked for from in there, its name is what one writes next.
        let mut d = Desk::new(HARBOUR);
        d.press(Key::Char(k), CTRL);
        d.press(Key::Char('n'), new);
        d.with_new(&["New folder\\"]);
        d.work.done(&[r"C:\Harbour\New folder"]);
        d.paint();
        assert_eq!(d.field().as_deref(), Some("New folder"), "{field}");
    }
}
#[test]
fn a_name_that_was_left_behind_is_done_with_after_no() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    d.press(Key::End, NONE);
    d.types("x");
    d.press(Key::Up, ALT);
    assert!(d.here() == r"C:\" && d.says("Change the ending from .txt to .txtx?"));
    d.click("Cancel", NONE);
    d.paint();
    assert_eq!((d.rec.popup.is_some(), d.field(), d.work.asked()), (false, None, vec![]));
    d.press(Key::Down, NONE);
    assert_eq!((d.chosen().len(), d.work.asked()), (1, vec![]), "the keys are for the list again");
    // Where one still is, the field stays.
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    d.press(Key::End, NONE);
    d.types("x");
    d.press(Key::Enter, NONE);
    d.click("Cancel", NONE);
    assert_eq!((d.field().as_deref(), d.focus().as_str()), (Some("boat.txtx"), "Name"));
}
#[test]
fn whoever_lends_files_hears_of_the_end_also_if_nothing_is_painted() {
    for end in [work::State::Done(vec![]), work::State::Stopped(vec![]), work::State::Failed("No room.".into())] {
        let mut d = Desk::new(HARBOUR);
        let done = d.lets_go(&held(&[r"D:\Temp\new.txt"], NONE), "").unwrap();
        d.work.say(work::State::Going(Some(3)));
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst));
        d.work.say(end);
        assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    }
}
#[test]
fn letters_for_the_name_of_a_new_folder_may_come_early() {
    let new = Mods { shift: true, ..CTRL };
    let begun = |enter: bool| {
        let mut d = Desk::new(HARBOUR);
        d.click("boat.txt", NONE);
        d.press(Key::Char('n'), new);
        d.work.asked();
        d.press(Key::Delete, NONE);
        d.types("Red sea");
        d.press(Key::Backspace, NONE);
        if enter {
            d.press(Key::Enter, NONE);
        }
        assert_eq!((d.here().as_str(), d.chosen(), d.work.asked(), d.told.all().len()), (HARBOUR, vec!["boat.txt".into()], vec![], 0));
        d
    };
    let comes = |d: &mut Desk| {
        d.work.done(&[r"C:\Harbour\New folder"]);
        d.paint();
        d.with_new(&["New folder\\"]);
        d.paint();
    };
    let mut d = begun(false);
    comes(&mut d);
    assert_eq!(d.field().as_deref(), Some("Red se"));
    let mut d = begun(true);
    comes(&mut d);
    assert_eq!((d.field(), d.work.asked()), (None, rename("New folder", "Red se")));
    // Esc, or something else that one does, is the end of that.
    let mut d = begun(false);
    d.press(Key::Escape, NONE);
    comes(&mut d);
    assert_eq!((d.field(), d.chosen()), (None, vec!["New folder".into()]));
    let mut d = begun(false);
    d.click("dock.txt", NONE);
    comes(&mut d);
    assert_eq!((d.field(), d.chosen(), d.work.asked()), (None, vec!["dock.txt".into()], vec![]));
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked(), [Job::Recycle(at_home(&["dock.txt"]))]);
    // It could not be made, so they were for nothing.
    let mut d = begun(true);
    d.work.say(work::State::Failed("Not allowed.".into()));
    d.paint();
    d.press(Key::Delete, NONE);
    assert_eq!((d.field(), d.work.asked()), (None, vec![Job::Recycle(at_home(&["boat.txt"]))]));
}
#[test]
fn only_what_was_done_is_said() {
    let mut d = Desk::new(HARBOUR);
    let of = |done, over| work::Tally { done, of: 3, over };
    d.told.board(&[r"D:\a.txt", r"D:\b.txt", r"D:\c.txt"], true);
    d.press(Key::Char('v'), CTRL);
    d.work.partly(&[], of(0, 0));
    d.paint();
    assert!(d.says("Nothing was moved") && !d.says("Undo"));
    assert_eq!(d.told.all(), [""; 0], "it is still cut");
    d.press(Key::Char('v'), CTRL);
    d.with_new(&["a.txt"]);
    d.work.partly(&[r"C:\Harbour\a.txt"], of(1, 0));
    d.paint();
    assert!(d.says("Moved 1 of 3 items") && d.says("Undo"));
    assert_eq!((d.told.all(), d.chosen()), (vec![], vec!["a.txt".into()]));
    d.press(Key::Char('v'), CTRL);
    d.work.partly(&[], of(3, 0));
    d.paint();
    assert!(d.says("Moved 3 items"));
    // What was replaced on the way there does not come back.
    d.press(Key::Char('z'), CTRL);
    d.work.partly(&[], of(3, 1));
    d.paint();
    assert!(d.says("Undone: move of 3 items") && d.says("The file it had replaced is not back."));
}
#[test]
fn nothing_goes_into_what_has_just_come_under_the_pointer() {
    for moves in [false, true] {
        let mut d = Desk::new(HARBOUR);
        d.disk.put(r"C:\Harbour\Sails", (0..30).map(|i| item(&format!("sail {i:02}\\"), 0, 1)).collect());
        let h = held(&[r"C:\Else\new.txt"], NONE);
        let (x, y) = d.at("Sails");
        let on = |d: &mut Desk, y: f32, go: bool| {
            let (over, h) = (d.rec.hit(x, y, &d.st).and_then(|s| s.action), Held { at: (x, y), ..h.clone() });
            if go {
                d.page.let_go(&h, over, &mut d.st, Handle::default());
            } else {
                d.page.held(&h, over, &mut d.st);
            }
            d.paint();
            over
        };
        on(&mut d, y, false);
        d.page.deeds.rested(Duration::from_millis(950));
        on(&mut d, y, false);
        assert_eq!(d.here(), r"C:\Harbour\Sails");
        let over = on(&mut d, y, false);
        assert!(matches!(over, Some(Do::Item(_))) && d.page.deeds.marked(Do::List), "another folder lies there now");
        let y = if moves { y + 9.0 } else { y + 2.0 };
        on(&mut d, y, false);
        on(&mut d, y, true);
        let Some(Job::Move { to, .. }) = d.work.asked().pop() else { panic!() };
        assert_eq!(to != Path::new(r"C:\Harbour\Sails"), moves, "{to:?}");
    }
}
#[test]
fn what_was_not_deleted_is_chosen_again() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.click("dock.txt", CTRL);
    d.press(Key::Delete, NONE);
    assert_eq!(d.chosen(), [""; 0]);
    d.work.say(work::State::Failed("In use.".into()));
    d.paint();
    assert_eq!(d.chosen(), ["boat.txt", "dock.txt"]);
    d.press(Key::Delete, NONE);
    d.without(&["boat.txt"]);
    d.paint();
    d.work.say(work::State::Stopped(vec![]));
    d.paint();
    assert_eq!(d.chosen(), ["dock.txt"]);
    d.press(Key::Delete, NONE);
    d.work.partly(&[], work::Tally { done: 0, of: 1, over: 0 });
    d.paint();
    assert!(d.says("Nothing was deleted"));
    assert_eq!(d.chosen(), ["dock.txt"]);
    // Not if one has chosen something else since.
    d.press(Key::Delete, NONE);
    d.click("echo.txt", NONE);
    d.work.say(work::State::Failed("In use.".into()));
    d.paint();
    assert_eq!(d.chosen(), ["echo.txt"]);
}
#[test]
fn keys_at_the_left_do_nothing_to_what_is_chosen() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.st.set_focus(Id::from("places").with(key(r"C:\Users\someone\Music".as_ref())), true);
    d.paint();
    assert_eq!(d.focus(), "Music");
    for (k, m) in [(Key::Delete, NONE), (Key::Delete, SHIFT), (Key::F(2), NONE), (Key::Char('x'), CTRL)] {
        d.press(k, m);
    }
    assert_eq!((d.work.asked(), d.told.all().len(), d.field(), d.rec.popup.is_some()), (vec![], 0, None, false));
    // Whoever chooses all of them means the list.
    d.press(Key::Char('a'), CTRL);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.asked().len(), 1);
}
#[test]
fn undo_works_where_no_folder_is_open() {
    let mut d = Desk::new("");
    for by_key in [false, true] {
        d.lets_go(&held(&[r"C:\Else\new.txt"], NONE), "Music");
        d.work.done(&[r"C:\Users\someone\Music\new.txt"]);
        d.paint();
        if by_key {
            d.press(Key::Char('z'), CTRL);
        } else {
            d.click("Undo", NONE);
        }
        assert_eq!(d.work.undone(), ["Move of \u{201c}new.txt\u{201d}"], "{by_key}");
        d.work.done(&[]);
        d.paint();
    }
}
#[test]
fn an_undo_that_failed_can_be_tried_again() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::Delete, NONE);
    d.work.done(&[]);
    d.paint();
    d.press(Key::Char('z'), CTRL);
    assert!(d.page.shared.parts.work.last().is_none(), "one after the other");
    d.work.say(work::State::Failed("There is already another one here.".into()));
    d.paint();
    d.press(Key::Char('z'), CTRL);
    assert_eq!(d.work.undone().len(), 2);
}
#[test]
fn a_new_folder_first_ends_the_name_that_is_written() {
    let new = Mods { shift: true, ..CTRL };
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::F(2), NONE);
    d.types("a:");
    d.press(Key::Char('n'), new);
    assert_eq!((d.field().as_deref(), d.work.asked()), (Some("a:.txt"), vec![]), "first this one has to be right");
    d.press(Key::Backspace, NONE);
    d.press(Key::Char('n'), new);
    let folder = Job::Folder { inside: HARBOUR.into(), name: "New folder".into() };
    assert_eq!((d.field(), d.work.asked()), (None, [rename("boat.txt", "a.txt"), vec![folder]].concat()));
    d.swap("boat.txt", "a.txt");
    d.work.say_of(0, work::State::Done(paths(&[r"C:\Harbour\a.txt"])));
    d.with_new(&["New folder\\"]);
    d.work.say_of(1, work::State::Done(paths(&[r"C:\Harbour\New folder"])));
    d.paint();
    assert_eq!((d.field().as_deref(), d.chosen()), (Some("New folder"), vec!["New folder".into()]));
}
#[test]
fn deleting_for_good_is_about_the_files_of_the_question() {
    let mut d = Desk::new(HARBOUR);
    d.click("boat.txt", NONE);
    d.press(Key::Delete, NONE);
    assert_eq!(d.work.remembered(), paths(&[]));
    d.click("dock.txt", NONE);
    d.press(Key::Delete, SHIFT);
    assert_eq!(d.work.remembered(), at_home(&["dock.txt"]));
}
