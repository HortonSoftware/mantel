//! A window without one: keys and clicks go the way they go in a real one, and what it does is written down.
use super::*;
use crate::made::{item, Blind, Fixed, Folders, Works};
use crate::out;
use crate::window::Parts;
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE, WM_CLOSE};

#[path = "deed_tests.rs"]
mod deeds;

const SIZE: (f32, f32) = (900.0, 560.0);
const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
const SHIFT: Mods = Mods { shift: true, ..NONE };
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const ALT: Mods = Mods { alt: true, ..NONE };

struct Desk {
    gfx: Rc<Gfx>,
    st: State,
    page: Page,
    rec: Record<Do>,
    disk: Folders,
    told: Arc<out::Told>,
    work: Works,
    _drawing: system::Drawing,
}
impl Desk {
    fn new(at: &str) -> Desk {
        let disk = Folders::default();
        disk.put(r"C:\", vec![item(r"Harbour\", 0, 1), item(r"Windows\", 0, 1), item("log.txt", 5, 1)]);
        let boats = ["anchor.png", "boat.txt", "buoy.txt", "crew.zip", "dock.txt", "echo.txt"];
        let mut all: Vec<Item> = boats.iter().enumerate().map(|(i, n)| item(n, 100 * (i as u64 + 1), 9 - i as u64)).collect();
        all.extend([item(r"Sails\", 0, 3), item(r"Ropes\", 0, 2), item(".secret", 1, 1)]);
        disk.put(r"C:\Harbour", all);
        disk.put(r"C:\Harbour\Sails", vec![]);
        disk.put(r"C:\Harbour\Ropes", (0..500).map(|i| item(&format!("rope {i:03}.txt"), i, i)).collect());
        Desk::with(disk, at)
    }
    fn with(disk: Folders, at: &str) -> Desk {
        let drawing = system::prepare_thread().unwrap();
        let (d, work) = (disk.clone(), Works::default());
        let shared = Shared::new(None, |_| Parts { disk: Arc::new(d), places: Arc::new(Fixed::some()), pictures: Box::new(|_| Arc::new(Blind)), work: Arc::new(work.clone()) });
        let told = Arc::new(out::Told::default());
        let place = if at.is_empty() { Place::Start } else { Place::Folder(at.into()) };
        let page = Page::new(shared, Arc::default(), told.clone(), place);
        let mut d = Desk { gfx: Gfx::new().unwrap(), st: State::default(), page, rec: Record::default(), disk, told, work, _drawing: drawing };
        d.paint();
        d
    }
    fn paint(&mut self) {
        self.page.before(&mut self.st, Handle::default());
        let t = Tokens::new(true, rgb(0x8b7cff));
        let page = &mut self.page;
        self.rec = offscreen::record(&self.gfx, &t, &mut self.st, 0, &mut |ui| page.view(ui, rect(0.0, 40.0, SIZE.0, SIZE.1 - 40.0))).unwrap();
    }
    fn took(&mut self, s: Step<Do>) {
        if let Some(a) = s.act {
            self.page.act(a, &mut self.st, Handle::default());
        }
        if let Some((id, a, x, y)) = s.menu {
            self.page.menu(id, a, x, y);
        }
        if let Some((id, a)) = s.drag {
            self.page.drag(id, a, &mut self.st, Handle::default());
        }
        if let Some(f) = self.page.late() {
            f();
        }
        self.paint();
    }
    /// The same as the window does with a key.
    fn press(&mut self, k: Key, m: Mods) {
        let s = self.st.key(&self.rec, k, m);
        if s.used {
            return self.took(s);
        }
        self.page.key(k, m, &mut self.st, Handle::default());
        self.paint();
    }
    fn types(&mut self, s: &str) {
        for c in s.chars() {
            self.press(if c == ' ' { Key::Space } else { Key::Char(c) }, NONE);
        }
    }
    fn at(&self, name: &str) -> (f32, f32) {
        let s = self.rec.spots.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", self.rec.spots.iter().map(|s| &s.name).collect::<Vec<_>>()));
        let r = self.rec.place(s, &self.st);
        (r.cx(), r.cy())
    }
    /// On its icon.
    fn grip(&self, name: &str) -> (f32, f32) {
        let s = self.rec.spots.iter().find(|s| s.name == name && s.role == Role::Row).unwrap();
        let r = self.rec.place(s, &self.st);
        (r.x + 20.0, r.cy())
    }
    fn click(&mut self, name: &str, m: Mods) {
        let (x, y) = self.at(name);
        let s = self.st.pointer_down(&self.rec, x, y, m);
        self.took(s);
        let s = self.st.pointer_up(&self.rec, x, y);
        self.took(s);
    }
    fn twice(&mut self, name: &str) {
        self.click(name, NONE);
        self.click(name, NONE);
    }
    fn right(&mut self, name: &str) {
        let (x, y) = self.at(name);
        let s = self.st.context(&self.rec, x, y);
        self.took(s);
    }
    fn focus(&self) -> String {
        self.st.focus().and_then(|f| self.rec.spot(f)).map_or_else(String::new, |s| s.name.clone())
    }
    fn chosen(&self) -> Vec<String> {
        self.page.picked_rows().iter().map(|i| self.page.shown.item(*i).name.to_string_lossy().into_owned()).collect()
    }
    fn names(&self) -> Vec<String> {
        (0..self.page.shown.count()).map(|i| self.page.shown.item(i).name.to_string_lossy().into_owned()).collect()
    }
    fn here(&self) -> String {
        self.page.shown.folder().map_or_else(|| "start".into(), |p| p.to_string_lossy().into_owned())
    }
    /// Those that can be seen, with where they are.
    fn seen(&self) -> Vec<(String, f32)> {
        let list = self.page.list();
        let inside = |s: &&Spot<Do>| s.group == Some(list) && self.rec.seen(s, &self.st).is_some();
        self.rec.spots.iter().filter(inside).map(|s| (s.name.clone(), self.rec.place(s, &self.st).y)).collect()
    }
}

#[test]
fn keys_walk_and_choose() {
    let mut d = Desk::new(r"C:\Harbour");
    assert_eq!(d.names(), ["Ropes", "Sails", "anchor.png", "boat.txt", "buoy.txt", "crew.zip", "dock.txt", "echo.txt"]);
    assert_eq!((d.focus(), d.chosen().len()), ("Ropes".into(), 0), "nothing is chosen before somebody does it");
    d.press(Key::Down, NONE);
    d.press(Key::Down, NONE);
    assert_eq!((d.focus(), d.chosen()), ("anchor.png".into(), vec!["anchor.png".into()]));
    d.press(Key::Down, SHIFT);
    d.press(Key::Down, SHIFT);
    assert_eq!(d.chosen(), ["anchor.png", "boat.txt", "buoy.txt"]);
    d.press(Key::Up, SHIFT);
    assert_eq!(d.chosen(), ["anchor.png", "boat.txt"]);
    // With Ctrl the focus goes alone, and Ctrl+Space chooses there.
    d.press(Key::Down, CTRL);
    d.press(Key::Down, CTRL);
    assert_eq!((d.focus(), d.chosen().len()), ("crew.zip".into(), 2));
    d.press(Key::Space, CTRL);
    assert_eq!(d.chosen(), ["anchor.png", "boat.txt", "crew.zip"]);
    assert_eq!(d.page.picked, Picked { count: 3, bytes: 700, folders: 0 });
    d.press(Key::End, NONE);
    assert_eq!((d.focus(), d.chosen()), ("echo.txt".into(), vec!["echo.txt".into()]));
    d.press(Key::Char('a'), CTRL);
    assert_eq!(d.page.picked, Picked { count: 8, bytes: 2100, folders: 2 });
    d.press(Key::Escape, NONE);
    assert_eq!(d.chosen().len(), 0);
    // Letters go to a name, more of them further, and the same one again and again around.
    d.types("bu");
    assert_eq!(d.chosen(), ["buoy.txt"]);
    d.page.letters.1 = None;
    d.types("b");
    assert_eq!(d.chosen(), ["boat.txt"]);
    d.types("b");
    assert_eq!(d.chosen(), ["buoy.txt"]);
}
#[test]
fn the_mouse_chooses_and_opens() {
    let mut d = Desk::new(r"C:\Harbour");
    d.click("boat.txt", NONE);
    d.click("dock.txt", CTRL);
    assert_eq!(d.chosen(), ["boat.txt", "dock.txt"]);
    d.click("crew.zip", SHIFT);
    assert_eq!(d.chosen(), ["crew.zip", "dock.txt"]);
    d.page.click = None;
    d.twice("boat.txt");
    assert_eq!(d.told.all(), [r"open C:\Harbour\boat.txt"]);
    d.click("boat.txt", NONE);
    assert_eq!(d.told.all(), [] as [String; 0], "a third click is no double one");
    d.page.click = None;
    d.twice("Ropes");
    assert_eq!(d.here(), r"C:\Harbour\Ropes");
    // Beside the items.
    d.press(Key::Back, NONE);
    d.click("boat.txt", NONE);
    let s = d.st.pointer_down(&d.rec, 500.0, 500.0, NONE);
    d.took(s);
    let s = d.st.pointer_up(&d.rec, 500.0, 500.0);
    d.took(s);
    assert_eq!(d.chosen().len(), 0);
}
#[test]
fn a_program_that_reads_the_screen_chooses_and_opens() {
    let mut d = Desk::new(r"C:\Harbour");
    let choose = |d: &mut Desk, name: &str, how: Choose| {
        let id = d.rec.spots.iter().find(|s| s.name == name).unwrap().id;
        let s = d.st.choose(&d.rec, id, how);
        d.took(s);
        d.chosen().join(" ")
    };
    assert_eq!(choose(&mut d, "boat.txt", Choose::Only), "boat.txt");
    assert_eq!(choose(&mut d, "dock.txt", Choose::Add), "boat.txt dock.txt");
    assert_eq!(choose(&mut d, "dock.txt", Choose::Add), "boat.txt dock.txt");
    assert_eq!(choose(&mut d, "boat.txt", Choose::Remove), "dock.txt");
    assert_eq!(choose(&mut d, "Sails", Choose::Only), "Sails");
    assert_eq!((d.here().as_str(), d.told.all().len()), (r"C:\Harbour", 0));
    for name in ["boat.txt", "Sails"] {
        let id = d.rec.spots.iter().find(|s| s.name == name).unwrap().id;
        let s = d.st.press(&d.rec, id);
        d.took(s);
    }
    assert_eq!((d.told.all(), d.here().as_str()), (vec![r"open C:\Harbour\boat.txt".into()], r"C:\Harbour\Sails"));
}
#[test]
fn names_made_to_be_taken_for_each_other_are_not() {
    let pair = ["photo-lhql63a62ctwe.jpg", "setup-w7ze3csard2bk.exe"];
    assert_eq!(words::steady(pair[0].as_ref()), words::steady(pair[1].as_ref()), "with a number that is always the same they would be");
    let disk = Folders::default();
    disk.put(r"C:\Mail", pair.map(|n| item(n, 1, 1)).to_vec());
    let mut d = Desk::with(disk, r"C:\Mail");
    d.click(pair[0], NONE);
    assert_eq!(d.chosen(), [pair[0]]);
    d.press(Key::Enter, NONE);
    d.press(Key::Char('c'), CTRL);
    assert_eq!(d.told.all(), [format!(r"open C:\Mail\{}", pair[0]), format!(r"copy C:\Mail\{}", pair[0])]);
}
#[test]
fn what_windows_would_take_for_another_file_is_not_handed_over() {
    let disk = Folders::default();
    disk.put(r"C:\Odd", vec![item(r"tools\", 0, 1), item(r"tools.\", 0, 1), item("boat.txt", 1, 1), item("boat.txt.", 1, 1)]);
    disk.put(r"C:\Odd\tools.", vec![item("rope.txt", 1, 1)]);
    let mut d = Desk::with(disk, r"C:\Odd");
    let refused = |d: &mut Desk, what: &str| {
        assert_eq!(d.told.all(), [] as [String; 0], "{what}");
        assert!(d.page.trouble.take().is_some_and(|t| t.contains("so nothing was handed over")), "{what}");
        d.paint();
    };
    d.click("boat.txt.", NONE);
    for (k, m) in [(Key::Enter, NONE), (Key::Char('c'), CTRL), (Key::Char('c'), Mods { shift: true, ..CTRL })] {
        d.press(k, m);
        refused(&mut d, &format!("{k:?}"));
    }
    d.right("boat.txt.");
    d.click("Show in Explorer", NONE);
    refused(&mut d, "show");
    d.right("tools.");
    d.click("Open in terminal", NONE);
    refused(&mut d, "terminal");
    // One of several is enough.
    d.click("boat.txt", NONE);
    d.click("boat.txt.", CTRL);
    let (x, y) = d.at("boat.txt");
    let s = d.st.pointer_down(&d.rec, x, y, NONE);
    d.took(s);
    let s = d.st.pointer_move(&d.rec, x + 30.0, y);
    d.took(s);
    refused(&mut d, "drag");
    // Here such a folder opens like any other, but what is in it has the same trouble.
    d.page.click = None;
    d.twice("tools.");
    assert_eq!(d.here(), r"C:\Odd\tools.");
    d.twice("rope.txt");
    refused(&mut d, "in it");
    d.press(Key::Back, NONE);
    d.page.click = None;
    d.twice("boat.txt");
    assert_eq!(d.told.all(), [r"open C:\Odd\boat.txt"]);
}
#[test]
fn keys_do_nothing_with_the_neighbour_of_a_file_that_went() {
    let mut d = Desk::new(r"C:\Harbour");
    d.click("boat.txt", NONE);
    d.disk.change(r"C:\Harbour", |a| a.retain(|i| i.name != "boat.txt"));
    d.paint();
    assert_eq!((d.focus(), d.chosen().len()), ("buoy.txt".into(), 0));
    d.press(Key::Char('c'), CTRL);
    d.press(Key::Enter, NONE);
    assert_eq!((d.told.all().len(), d.chosen()), (0, vec!["buoy.txt".into()]), "the first time it only says which one it would be");
    d.press(Key::Enter, NONE);
    assert_eq!(d.told.all(), [r"open C:\Harbour\buoy.txt"]);
    // Whoever goes on by an arrow knows where that leads.
    d.disk.change(r"C:\Harbour", |a| a.retain(|i| i.name != "buoy.txt"));
    d.paint();
    d.press(Key::Down, NONE);
    d.press(Key::Enter, NONE);
    assert_eq!(d.told.all(), [r"open C:\Harbour\dock.txt"]);
    // Nothing chosen, nothing copied, also with the focus on something.
    d.press(Key::Escape, NONE);
    d.press(Key::Char('c'), CTRL);
    assert_eq!(d.told.all().len(), 0);
}
#[test]
fn keys_reach_what_is_scrolled_away() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    d.click("rope 003.txt", NONE);
    let list = d.page.list();
    let away = |d: &mut Desk| {
        d.st.scroll_to(list, 9000.0);
        d.paint();
        assert!(!d.rec.spots.iter().any(|s| s.name == "rope 003.txt"));
    };
    away(&mut d);
    d.press(Key::Enter, Mods { repeat: true, ..NONE });
    assert_eq!(d.told.all().len(), 0, "a key that is held");
    d.press(Key::Enter, NONE);
    assert_eq!(d.told.all(), [r"open C:\Harbour\Ropes\rope 003.txt"]);
    away(&mut d);
    d.press(Key::Menu, NONE);
    assert!(d.rec.popup.is_some() && d.seen().iter().any(|s| s.0 == "rope 003.txt"), "one sees what the menu is for");
    assert_eq!(d.focus(), "Open");
    d.press(Key::Escape, NONE);
    assert_eq!(d.focus(), "rope 003.txt");
}
#[test]
fn leaving_the_search_leads_back_to_where_one_was() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    let list = d.page.list();
    d.st.scroll_to(list, 9000.0);
    d.paint();
    let name = d.seen()[5].0.clone();
    d.click(&name, NONE);
    // The field first, with the number of the row in the short list.
    d.press(Key::Char('f'), CTRL);
    d.types(&name[5..8]);
    assert!(d.names().len() < 20);
    d.press(Key::Escape, NONE);
    assert_eq!((d.names().len(), d.focus(), d.chosen()), (500, name.clone(), vec![name.clone()]));
    assert!(d.seen().iter().any(|s| s.0 == name));
    // And from the list.
    d.press(Key::Char('f'), CTRL);
    d.types("45");
    d.press(Key::Enter, NONE);
    d.press(Key::End, NONE);
    assert_eq!(d.focus(), "rope 459.txt");
    d.press(Key::Escape, NONE);
    assert_eq!((d.names().len(), d.focus()), (500, "rope 459.txt".into()));
    assert!(d.seen().iter().any(|s| s.0 == "rope 459.txt"));
}
#[test]
fn who_has_begun_with_a_folder_is_not_called_back_while_it_is_read() {
    for scrolls in [false, true] {
        let mut d = Desk::new(r"C:\Harbour\Ropes");
        let list = d.page.list();
        d.st.scroll_to(list, 5000.0);
        d.paint();
        d.press(Key::Backspace, NONE);
        let part = |n: u64| Some((0..n).map(|i| item(&format!("rope {i:03}.txt"), i, i)).collect::<Vec<_>>());
        d.disk.say(r"C:\Harbour\Ropes", part(300), How::Reading);
        d.press(Key::Back, NONE);
        d.page.since = d.page.since.checked_sub(HOLD).unwrap();
        d.paint();
        let list = d.page.list();
        assert!(d.page.jump.is_some() && d.st.scroll(list) > 4900.0, "{}", d.st.scroll(list));
        // Without the person it stays where it leads, however much comes.
        d.disk.say(r"C:\Harbour\Ropes", part(350), How::Reading);
        d.paint();
        assert!(d.page.jump.is_some() && d.st.scroll(list) > 4900.0);
        d.st.scroll_to(list, 1000.0);
        d.paint();
        let name = d.seen()[4].0.clone();
        if !scrolls {
            d.click(&name, NONE);
        }
        let y = d.st.scroll(list);
        d.disk.say(r"C:\Harbour\Ropes", part(500), How::Ready);
        d.paint();
        assert_eq!((d.page.shown.count(), d.st.scroll(list)), (500, y));
        assert_eq!(d.chosen(), if scrolls { vec![] } else { vec![name] });
    }
}
#[test]
fn an_empty_folder_has_a_menu_and_says_what_is_hidden() {
    let mut d = Desk::new(r"C:\Harbour\Sails");
    let lines = ["New folder", "Copy path", "Open in Explorer", "Open in terminal", "Hidden files"];
    let has = |d: &Desk| d.rec.spots.iter().filter(|s| s.role == Role::MenuLine).map(|s| s.name.clone()).collect::<Vec<_>>();
    let s = d.st.context(&d.rec, 600.0, 400.0);
    d.took(s);
    assert_eq!(has(&d), lines);
    // A right click elsewhere closes it, and the next one is for what is there.
    for open in [false, true] {
        let s = d.st.context(&d.rec, 600.0, 200.0);
        d.took(s);
        assert_eq!(d.rec.popup.is_some(), open);
    }
    d.press(Key::Escape, NONE);
    d.press(Key::Menu, NONE);
    assert_eq!(has(&d), lines);
    d.press(Key::Escape, NONE);
    assert!(d.rec.spots.iter().any(|s| s.name == "This folder is empty"));
    d.disk.put(r"C:\Harbour\Sails", vec![item(".one", 1, 1), item(".two", 1, 1)]);
    d.paint();
    assert!(d.rec.spots.iter().any(|s| s.name == "Only hidden: 2 items"));
    d.click("Show hidden", NONE);
    assert_eq!(d.names(), [".one", ".two"]);
}
#[test]
fn a_hidden_file_can_be_gone_to_by_its_path() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    let write = |d: &mut Desk, s: &str| {
        d.press(Key::Char('l'), CTRL);
        d.types(s);
        d.press(Key::Enter, NONE);
    };
    write(&mut d, r"C:\Harbour\.secret");
    assert_eq!((d.here().as_str(), d.chosen(), d.page.trouble.clone()), (r"C:\Harbour", vec![".secret".into()], None));
    assert!(!d.page.shared.kept().order.hidden, "only for this visit");
    d.click("Sort by size", NONE);
    assert!(d.names().contains(&".secret".into()));
    d.press(Key::Char('h'), CTRL);
    assert_eq!((d.names().len(), d.page.shared.kept().order.hidden), (8, false));
    d.press(Key::Back, NONE);
    write(&mut d, r"C:\Harbour\.nothing");
    assert_eq!((d.here().as_str(), d.page.trouble.as_deref()), (r"C:\Harbour\Ropes", Some("There is no \u{201c}.nothing\u{201d}.")));
}
#[test]
fn shift_and_a_click_begin_where_the_focus_was() {
    let mut d = Desk::new(r"C:\Harbour");
    d.click("boat.txt", SHIFT);
    assert_eq!(d.chosen(), ["Ropes", "Sails", "anchor.png", "boat.txt"]);
}
#[test]
fn small_letters_lead_to_the_same_place() {
    let mut d = Desk::new(r"C:\Harbour");
    d.disk.put(r"C:\Users\someone\Music", vec![]);
    d.press(Key::Char('l'), CTRL);
    d.types(r"c:\users\SOMEONE\music");
    d.press(Key::Enter, NONE);
    let steps = d.page.back.len();
    assert!(d.rec.spots.iter().any(|s| s.name == "Music" && s.on == Some(true)));
    d.click("Music", NONE);
    assert_eq!(d.page.back.len(), steps, "one is there already");
}
#[test]
fn a_folder_opens_in_a_window_of_its_own() {
    let mut d = Desk::new(r"C:\Harbour");
    d.right("Ropes");
    d.click("Open in new window", NONE);
    d.press(Key::Enter, CTRL);
    assert_eq!(d.told.all(), [r"window C:\Harbour\Ropes"; 2]);
    d.click("boat.txt", NONE);
    d.press(Key::Enter, CTRL);
    assert_eq!((d.told.all().len(), d.here().as_str()), (0, r"C:\Harbour"));
    // Without a window the word for it stays with this thread.
    d.press(Key::Char('w'), CTRL);
    let mut m = Default::default();
    // SAFETY: a message of this thread.
    assert!(unsafe { PeekMessageW(&mut m, None, WM_CLOSE, WM_CLOSE, PM_REMOVE) }.as_bool());
}
#[test]
fn going_back_is_where_one_was() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    d.st.scroll_to(d.page.list(), 5000.0);
    d.paint();
    let row = d.seen()[5].0.clone();
    d.click(&row, NONE);
    let (seen, chosen) = (d.seen(), d.chosen());
    d.press(Key::Backspace, NONE);
    assert_eq!((d.here().as_str(), d.chosen(), d.focus()), (r"C:\Harbour", vec!["Ropes".into()], "Ropes".into()), "the one that one comes from");
    d.press(Key::Up, ALT);
    assert_eq!((d.here().as_str(), d.chosen()), (r"C:\", vec!["Harbour".into()]));
    d.press(Key::Up, ALT);
    assert_eq!(d.here(), "start");
    d.press(Key::Up, ALT);
    for _ in 0..2 {
        d.press(Key::Left, ALT);
    }
    assert_eq!(d.here(), r"C:\Harbour");
    d.press(Key::Back, NONE);
    assert_eq!((d.here().as_str(), d.seen(), d.chosen(), d.focus()), (r"C:\Harbour\Ropes", seen.clone(), chosen.clone(), row));
    d.press(Key::Back, NONE);
    assert_eq!(d.here(), r"C:\Harbour\Ropes", "there is nothing before it");
    d.press(Key::Right, ALT);
    d.press(Key::Forward, NONE);
    assert_eq!(d.here(), r"C:\");
    // Something has come in front of it in the meantime.
    d.press(Key::Left, ALT);
    d.disk.change(r"C:\Harbour\Ropes", |a| a.extend((0..40).map(|i| item(&format!("a {i}"), 1, 1))));
    d.press(Key::Left, ALT);
    assert_eq!((d.seen(), d.chosen()), (seen, chosen));
    // Whoever goes on from here has no way forward any more.
    d.click("Pictures", NONE);
    assert!(d.page.forward.is_empty());
}
#[test]
fn what_changes_outside_moves_nothing() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    d.st.scroll_to(d.page.list(), 3000.0);
    d.paint();
    let name = d.seen()[4].0.clone();
    d.click(&name, NONE);
    let (seen, focus) = (d.seen(), d.focus());
    d.disk.change(r"C:\Harbour\Ropes", |a| {
        a.retain(|i| i.size > 20);
        a.extend((0..70).map(|i| item(&format!("anchor {i}"), 1, 1)));
    });
    d.paint();
    assert_eq!((d.seen(), d.focus(), d.chosen()), (seen.clone(), focus, vec![name.clone()]));
    // The upper one goes: the next one takes its place.
    let top = seen[0].0.clone();
    d.disk.change(r"C:\Harbour\Ropes", |a| a.retain(|i| *i.name != *top));
    d.paint();
    assert_eq!(d.seen()[1].0, seen[2].0);
    // The chosen one goes.
    d.disk.change(r"C:\Harbour\Ropes", |a| a.retain(|i| *i.name != *name));
    d.paint();
    assert_eq!(d.chosen().len(), 0);
    assert_ne!(d.focus(), "");
    // At the top one sees what is new there.
    d.st.scroll_to(d.page.list(), 0.0);
    d.paint();
    d.disk.change(r"C:\Harbour\Ropes", |a| a.push(item("a", 1, 1)));
    d.paint();
    assert_eq!(d.seen()[0].0, "a");
}
#[test]
fn the_old_view_stays_until_the_next_is_read() {
    let mut d = Desk::new(r"C:\Harbour");
    d.disk.say(r"C:\Slow", Some(vec![item("one", 1, 1)]), How::Reading);
    d.page.go(Place::Folder(r"C:\Slow".into()), Jump::Top, &d.st);
    d.paint();
    assert_eq!((d.here().as_str(), d.page.title()), (r"C:\Harbour", Some("Slow".into())));
    assert!(d.page.waiting.is_some() && d.rec.wake.is_some());
    d.page.since = d.page.since.checked_sub(HOLD).unwrap();
    d.paint();
    assert_eq!((d.here().as_str(), d.names()), (r"C:\Slow", vec!["one".into()]), "then what there is so far");
    d.press(Key::Back, NONE);
    d.disk.say(r"C:\Slow", None, How::Ready);
    d.press(Key::Forward, NONE);
    assert_eq!(d.here(), r"C:\Slow", "one that is there at once is shown at once");
}
#[test]
fn a_folder_that_goes_leads_to_the_one_above() {
    let mut d = Desk::new(r"C:\Harbour");
    d.twice("Sails");
    assert_eq!(d.here(), r"C:\Harbour\Sails");
    d.disk.say(r"C:\Harbour\Sails", None, How::Failed(Why::Gone));
    d.disk.say(r"C:\Harbour", None, How::Failed(Why::Gone));
    d.paint();
    assert_eq!((d.here().as_str(), d.page.trouble.as_deref()), (r"C:\", Some("\u{201c}Sails\u{201d} is not there any more.")));
    // One that may not be read is shown as such.
    d.disk.say(r"C:\Windows", None, How::Failed(Why::Denied));
    d.page.click = None;
    d.twice("Windows");
    assert_eq!((d.here().as_str(), d.names().len(), d.page.trouble.clone()), (r"C:\Windows", 0, None));
    d.click("Open in Explorer", NONE);
    assert_eq!(d.told.all(), [r"explorer in C:\Windows"]);
    d.disk.say(r"C:\Windows", None, How::Failed(Why::Away));
    d.paint();
    d.disk.read();
    d.click("Try again", NONE);
    assert_eq!(d.disk.read(), [PathBuf::from(r"C:\Windows")]);
}
#[test]
fn the_path_can_be_written() {
    let mut d = Desk::new(r"C:\Harbour");
    let write = |d: &mut Desk, s: &str| {
        d.press(Key::Char('l'), CTRL);
        assert_eq!(d.focus(), "Path");
        d.types(s);
        d.press(Key::Enter, NONE);
    };
    write(&mut d, "sails");
    assert_eq!((d.here().as_str(), d.page.path.is_some()), (r"C:\Harbour\sails", false), "all of it was marked, so it is written over");
    d.press(Key::Back, NONE);
    write(&mut d, "\"C:/Harbour/Ropes\"");
    assert_eq!(d.here(), r"C:\Harbour\Ropes");
    // A file is shown in its folder.
    write(&mut d, r"c:\harbour\CREW.zip");
    assert_eq!((d.here().as_str(), d.chosen(), d.page.trouble.clone()), (r"c:\harbour", vec!["crew.zip".into()], None));
    write(&mut d, r"C:\Harbour\Nothing");
    assert_eq!((d.here().as_str(), d.page.trouble.as_deref()), (r"c:\harbour", Some("There is no \u{201c}Nothing\u{201d}.")), "back where one was");
    write(&mut d, r"C:\No\Such\Way");
    assert_eq!((d.here().as_str(), d.page.trouble.as_deref()), (r"c:\harbour", Some("There is no \u{201c}Way\u{201d}.")));
    write(&mut d, "https://example.com");
    assert_eq!(d.page.trouble.as_deref(), Some("That is not the path of a folder."));
    write(&mut d, r"\\server");
    assert!(d.page.trouble.as_deref().is_some_and(|t| t.contains("share")), "{:?}", d.page.trouble);
    d.press(Key::Escape, NONE);
    assert!(d.page.path.is_none());
    // As it was: there is nothing to do, and one is back in the list.
    d.press(Key::Char('l'), CTRL);
    d.press(Key::Enter, NONE);
    assert_eq!((d.page.path.is_some(), d.focus(), d.here().as_str()), (false, "crew.zip".into(), r"c:\harbour"));
    // A click beside the parts does the same, and one on a part goes there.
    let r = d.rec.spot(PATH.into()).unwrap().area;
    for up in [false, true] {
        let s = if up { d.st.pointer_up(&d.rec, r.right() - 8.0, r.cy()) } else { d.st.pointer_down(&d.rec, r.right() - 8.0, r.cy(), NONE) };
        d.took(s);
    }
    assert_eq!(d.page.path.as_ref().map(|l| (l.text(), l.marked().1)), Some((r"c:\harbour".into(), 10)));
    d.press(Key::Tab, NONE);
    assert!(d.page.path.is_none(), "whoever goes on is done with it");
    d.click("Windows (C:)", NONE);
    assert!(d.here().eq_ignore_ascii_case(r"C:\"));
    d.click("Back", NONE);
    d.click("This PC", NONE);
    assert_eq!(d.here(), "start");
}
#[test]
fn the_search_leaves_what_fits() {
    let mut d = Desk::new(r"C:\Harbour");
    d.press(Key::Char('f'), CTRL);
    d.types("txt");
    assert_eq!(d.names(), ["boat.txt", "buoy.txt", "dock.txt", "echo.txt"]);
    d.press(Key::Enter, NONE);
    d.press(Key::Down, NONE);
    assert_eq!(d.chosen(), ["buoy.txt"]);
    d.press(Key::Char('a'), CTRL);
    assert_eq!(d.page.picked.count, 4, "only what can be seen");
    d.press(Key::Escape, NONE);
    assert_eq!((d.names().len(), d.page.search.text()), (8, String::new()));
    d.press(Key::Char('f'), CTRL);
    d.types("zz");
    assert!(d.rec.spots.iter().any(|s| s.name == "Nothing found"));
    d.click("Clear the search", NONE);
    assert_eq!(d.names().len(), 8);
}
#[test]
fn a_menu_has_only_what_can_be_done() {
    let mut d = Desk::new(r"C:\Harbour");
    let lines = |d: &Desk| d.rec.spots.iter().filter(|s| s.role == Role::MenuLine).map(|s| s.name.clone()).collect::<Vec<_>>();
    d.right("Ropes");
    assert_eq!(
        (lines(&d), d.chosen()),
        (["Open", "Open in new window", "Cut", "Copy", "Copy path", "Rename", "Delete", "Show in Explorer", "Open in terminal"].map(String::from).to_vec(), vec!["Ropes".into()])
    );
    d.click("Open in terminal", NONE);
    d.right("boat.txt");
    d.click("Show in Explorer", NONE);
    d.click("crew.zip", CTRL);
    d.right("boat.txt");
    assert_eq!(lines(&d), ["Open", "Cut", "Copy", "Copy path", "Delete"]);
    d.click("Copy", NONE);
    d.press(Key::Char('c'), Mods { shift: true, ..CTRL });
    assert_eq!(
        d.told.all(),
        [r"terminal C:\Harbour\Ropes", r"explorer at C:\Harbour\boat.txt", r"copy C:\Harbour\boat.txt | C:\Harbour\crew.zip", "text C:\\Harbour\\boat.txt\r\nC:\\Harbour\\crew.zip"]
    );
    // Beside the items it is about the folder.
    let s = d.st.context(&d.rec, 500.0, 500.0);
    d.took(s);
    assert_eq!(lines(&d), ["New folder", "Copy path", "Open in Explorer", "Open in terminal", "Hidden files"]);
    d.click("Hidden files", NONE);
    assert_eq!(d.names().iter().filter(|n| *n == ".secret").count(), 1);
    assert!(d.page.shared.kept().order.hidden, "and stays so for the next window");
    d.press(Key::Char('h'), CTRL);
    assert_eq!(d.names().len(), 8);
    d.right("Downloads");
    assert_eq!(lines(&d), ["Open", "Open in new window", "Copy path", "Open in Explorer", "Open in terminal"]);
    d.press(Key::Escape, NONE);
    assert!(lines(&d).is_empty());
}
#[test]
fn files_are_sent_to_the_phone_while_it_is_there_and_folders_never() {
    let mut d = Desk::new(r"C:\Harbour");
    let lines = |d: &Desk| d.rec.spots.iter().filter(|s| s.role == Role::MenuLine).map(|s| s.name.clone()).collect::<Vec<_>>();
    d.told.phone(true);
    d.right("boat.txt");
    assert_eq!(lines(&d), ["Open", "Cut", "Copy", "Copy path", "Send to phone", "Rename", "Delete", "Show in Explorer"]);
    d.click("Send to phone", NONE);
    d.click("crew.zip", CTRL);
    d.right("boat.txt");
    d.click("Send to phone", NONE);
    assert_eq!(d.told.all(), [r"to phone C:\Harbour\boat.txt", r"to phone C:\Harbour\boat.txt | C:\Harbour\crew.zip"]);
    d.click("Ropes", CTRL);
    d.right("boat.txt");
    assert!(d.chosen().len() == 3 && !lines(&d).contains(&"Send to phone".into()), "a folder is among them");
    d.press(Key::Escape, NONE);
    // It goes while the menu is open: the module says so afterwards.
    d.right("dock.txt");
    d.told.phone(false);
    d.click("Send to phone", NONE);
    assert_eq!(d.told.all().len(), 1);
    d.right("dock.txt");
    assert!(!lines(&d).contains(&"Send to phone".into()));
    d.press(Key::Escape, NONE);
    d.told.phone(true);
    let mut d2 = Desk::new(r"C:\Harbour\Ropes");
    d2.told.phone(true);
    d2.press(Key::Char('a'), CTRL);
    d2.right("rope 000.txt");
    assert!(d2.chosen().len() == 500 && !lines(&d2).contains(&"Send to phone".into()), "too many at once");
}
#[test]
fn many_at_once_are_asked_about() {
    let mut d = Desk::new(r"C:\Harbour");
    d.press(Key::Char('a'), CTRL);
    d.press(Key::Enter, NONE);
    assert_eq!(
        d.told.all(),
        [
            r"window C:\Harbour\Ropes",
            r"window C:\Harbour\Sails",
            r"open C:\Harbour\anchor.png | C:\Harbour\boat.txt | C:\Harbour\buoy.txt | C:\Harbour\crew.zip | C:\Harbour\dock.txt | C:\Harbour\echo.txt"
        ]
    );
    d.click("Ropes", NONE);
    d.press(Key::Enter, NONE);
    d.press(Key::Char('a'), CTRL);
    d.press(Key::Enter, NONE);
    assert_eq!((d.told.all().len(), d.rec.popup.is_some()), (0, true));
    d.click("Cancel", NONE);
    d.press(Key::Enter, NONE);
    d.click("Open", NONE);
    assert_eq!(d.told.all()[0].split(" | ").count(), 500);
}
#[test]
fn a_link_to_a_folder_opens_here() {
    let mut d = Desk::new(r"C:\Harbour");
    d.disk.change(r"C:\Harbour", |a| a.push(item("Ropes.lnk", 1, 1)));
    d.paint();
    d.twice("Ropes.lnk");
    assert_eq!(d.here(), r"C:\Harbour\Ropes");
    // Whoever has gone elsewhere stays there.
    let tell = d.page.tell.clone();
    d.press(Key::Backspace, NONE);
    tell.go(r"C:\Windows".into());
    d.paint();
    assert_eq!(d.here(), r"C:\Harbour");
    d.page.tell.trouble("No.".into());
    d.paint();
    assert_eq!(d.page.trouble.as_deref(), Some("No."));
}
#[test]
fn headings_put_it_in_order_and_a_grid_shows_the_same() {
    let mut d = Desk::new(r"C:\Harbour");
    d.click("Sort by size", NONE);
    assert_eq!(d.names()[2..4], ["echo.txt", "dock.txt"], "the largest first");
    d.click("Sort by size, descending", NONE);
    assert_eq!(d.names()[2..4], ["anchor.png", "boat.txt"]);
    d.click("Sort by name", NONE);
    d.click("boat.txt", NONE);
    d.click("Show as a grid", NONE);
    assert_eq!((d.chosen(), d.page.shared.kept().grid), (vec!["boat.txt".into()], true));
    d.press(Key::Left, NONE);
    d.press(Key::Left, SHIFT);
    assert_eq!(d.chosen(), ["Sails", "anchor.png"], "from the one that was chosen last");
    let more = |d: &Desk| d.rec.spots.iter().find(|s| s.name == "boat.txt").and_then(|s| s.value.clone()).unwrap();
    assert!(more(&d).starts_with("TXT file, 200 B"), "{}", more(&d));
    assert!(d.rec.spots.iter().any(|s| s.name == "Harbour, 8 items"), "a screen reader knows how many there are");
}
#[test]
fn an_order_that_changes_nothing_does_not_move_the_list_later() {
    let mut d = Desk::new(r"C:\Harbour\Ropes");
    let list = d.page.list();
    d.st.scroll_to(list, 900.0);
    d.paint();
    // All are of one kind, so nothing new comes for this.
    d.click("Sort by kind", NONE);
    assert_eq!(d.st.scroll(list), 0.0);
    d.st.scroll_to(list, 900.0);
    d.paint();
    d.disk.change(r"C:\Harbour\Ropes", |a| a.push(item("rope 900.txt", 1, 1)));
    d.paint();
    assert!(d.page.shown.count() == 501 && d.st.scroll(list) > 800.0, "{}", d.st.scroll(list));
}
#[test]
fn a_drive_that_comes_is_looked_for() {
    #[derive(Default)]
    struct Counts(Mutex<usize>);
    impl Places for Counts {
        fn all(&self) -> Arc<Vec<Shortcut>> {
            Arc::default()
        }
        fn again(&self) {
            *lock(&self.0) += 1;
        }
    }
    let places = Arc::new(Counts::default());
    let shared = Shared::new(None, |_| Parts { disk: Arc::new(Folders::default()), places: places.clone(), pictures: Box::new(|_| Arc::new(Blind)), work: Arc::new(Works::default()) });
    let mut p = Page::new(shared, Arc::default(), Arc::new(out::Told::default()), Place::Folder(r"C:\".into()));
    let before = *lock(&places.0);
    p.devices();
    assert_eq!(*lock(&places.0), before + 1);
}
#[test]
fn what_is_pulled_out_is_what_is_chosen() {
    let mut d = Desk::new(r"C:\Harbour");
    d.click("boat.txt", NONE);
    d.click("crew.zip", CTRL);
    let pull = |d: &mut Desk, name: &str| {
        let (x, y) = d.grip(name);
        let s = d.st.pointer_down(&d.rec, x, y, NONE);
        d.took(s);
        let s = d.st.pointer_move(&d.rec, x + 30.0, y);
        d.took(s);
    };
    pull(&mut d, "boat.txt");
    pull(&mut d, "dock.txt");
    assert_eq!(d.told.all(), [r"drag C:\Harbour\boat.txt | C:\Harbour\crew.zip", r"drag C:\Harbour\dock.txt"]);
}
#[test]
fn a_hundred_thousand_are_walked_near_the_view_only() {
    let disk = Folders::default();
    disk.put(r"C:\Large", (0..100_000).map(|i| item(&format!("file {i:06}.txt"), i, i)).collect());
    let mut d = Desk::with(disk, r"C:\Large");
    assert_eq!(d.page.shown.count(), 100_000);
    assert!(d.rec.spots.len() < 120, "{}", d.rec.spots.len());
    d.press(Key::End, NONE);
    assert_eq!((d.focus(), d.chosen()), ("file 099999.txt".into(), vec!["file 099999.txt".into()]));
    assert!(d.rec.spots.len() < 160 && d.page.cut.len() < 400, "{} {}", d.rec.spots.len(), d.page.cut.len());
}
