//! A view as a program would write it, worked with pointer and keyboard. There is no window: the picture is painted into memory, and
//! the stage lives in a compositor that shows nothing.
use mantel_kit::compose::Gfx;
use mantel_kit::record::{Range, Shape};
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::stage::Stage;
use mantel_kit::*;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Save,
    Off,
    Replay,
    Volume,
    Area,
    Search,
    Open(u64),
    Remove(u64),
    Menu(usize),
    Dismiss,
}

struct Page {
    files: Vec<u64>,
    menu: bool,
    asked: usize,
    text: String,
    secret: bool,
}
impl Page {
    fn new(n: u64) -> Self {
        Self { files: (0..n).collect(), menu: false, asked: 0, text: "harbour".into(), secret: false }
    }
    fn view(&mut self, ui: &mut Ui<Do>) {
        let mut a = rect(0.0, 0.0, 400.0, 600.0).inset(10.0, 10.0);
        ui.button("save", a.cut_top(34.0), Button::primary("Save"), Do::Save);
        ui.button("off", a.cut_top(34.0), Button::new("Off").disabled(true), Do::Off);
        ui.switch("replay", a.cut_top(34.0), "Instant replay", true, false, Do::Replay);
        ui.slider("volume", a.cut_top(34.0), "Volume", None, Range { value: 0.5, min: 0.0, max: 1.0, step: 0.1 }, Do::Volume);
        ui.choice("area", a.cut_top(36.0), "Area", &["Screen", "Window", "Area"], 1, Do::Area);
        ui.field("search", a.cut_top(40.0), Field { label: "Search", text: &self.text, caret: 3, secret: self.secret, ..Default::default() }, Do::Search);
        let (files, asked) = (&self.files, &mut self.asked);
        let view = rect(a.x, a.y, a.w - 10.0, 200.0);
        ui.list("files", view, "Files", Rows { count: files.len(), height: 48.0, gap: 2.0, key: &|i| files[i] }, |ui, i, id, r| {
            *asked += 1;
            let name = format!("File {}", files[i]);
            ui.row(id, r, Row { title: &name, detail: "2 minutes", end: 30.0, ..Default::default() }, Some(Do::Open(files[i])), |ui, end| {
                ui.icon_button(id.with(1), end.center(30.0, 30.0), "trash", "Delete", false, Do::Remove(files[i]));
            });
        });
        if self.menu {
            let lines = [MenuLine::new("Open"), MenuLine { disabled: true, ..MenuLine::new("Send") }, MenuLine::new("Delete")];
            let (w, h) = ui.menu_size(&lines);
            let r = rect(100.0, 100.0, w, h);
            ui.popup("more", r, Do::Dismiss, |ui| ui.menu("menu", r, "File", &lines, Do::Menu));
        }
    }
}

struct Desk {
    gfx: Rc<Gfx>,
    t: Tokens,
    st: State,
    page: Page,
    rec: Record<Do>,
    _drawing: system::Drawing,
}
impl Desk {
    fn new(n: u64) -> Self {
        let drawing = system::prepare_thread().unwrap();
        let mut d = Self { gfx: Gfx::new().unwrap(), t: Tokens::new(true, rgb(0x8b7cff)), st: State::default(), page: Page::new(n), rec: Record::default(), _drawing: drawing };
        d.pass();
        d
    }
    fn pass(&mut self) {
        let page = &mut self.page;
        self.rec = offscreen::record(&self.gfx, &self.t, &mut self.st, 0, &mut |ui| page.view(ui)).unwrap();
    }
    fn press(&mut self, k: Key) -> Option<(Do, Option<Value>)> {
        self.press_with(k, Mods::default())
    }
    fn press_with(&mut self, k: Key, m: Mods) -> Option<(Do, Option<Value>)> {
        let s = self.st.key(&self.rec, k, m);
        if s.paint {
            self.pass();
        }
        s.act.map(|a| (a.action, a.value))
    }
    fn middle(&self, id: impl Into<Id>) -> (f32, f32) {
        let r = self.rec.place(self.rec.spot(id.into()).unwrap(), &self.st);
        (r.cx(), r.cy())
    }
    fn click(&mut self, x: f32, y: f32) -> Option<(Do, Option<Value>)> {
        let down = self.st.pointer_down(&self.rec, x, y, Mods::default()).act;
        let up = self.st.pointer_up(&self.rec, x, y).act;
        self.pass();
        down.or(up).map(|a| (a.action, a.value))
    }
    fn focus(&self) -> String {
        self.st.focus().and_then(|f| self.rec.spot(f)).map_or_else(String::new, |s| s.name.clone())
    }
}

#[test]
fn tab_stops_once_per_group_and_in_reading_order() {
    let mut d = Desk::new(50);
    let mut seen = vec![];
    for _ in 0..8 {
        d.press(Key::Tab);
        seen.push(d.focus());
    }
    // What is switched off is passed by, the choice is one stop at its chosen part, the list one row and what is in that row.
    assert_eq!(seen, ["Save", "Instant replay", "Volume", "Window", "Search", "File 0", "Delete", "Save"]);
    d.press_with(Key::Tab, Mods { shift: true, ..Default::default() });
    assert_eq!(d.focus(), "Delete");
    let marks = d.st.marks(&d.rec, &d.t);
    assert!(marks.ring.is_some(), "the keyboard was used, so the focus shows");
}

#[test]
fn the_keyboard_works_every_control() {
    let mut d = Desk::new(50);
    d.press(Key::Tab);
    assert_eq!(d.press(Key::Enter), Some((Do::Save, None)));
    assert_eq!(d.press_with(Key::Enter, Mods { repeat: true, ..Default::default() }), None, "a held key presses once");
    d.press(Key::Tab);
    assert_eq!(d.press(Key::Space), Some((Do::Replay, Some(Value::On(false)))));
    d.press(Key::Tab);
    assert_eq!(d.press(Key::Right), Some((Do::Volume, Some(Value::At(0.6)))));
    assert_eq!(d.press(Key::Home), Some((Do::Volume, Some(Value::At(0.0)))));
    d.press(Key::Tab);
    assert_eq!(d.press(Key::Right), Some((Do::Area, Some(Value::Pick(2)))));
    // A field leaves its keys to the program, all but the one that leads out.
    d.press(Key::Tab);
    assert!(!d.st.key(&d.rec, Key::Left, Mods::default()).used && !d.st.key(&d.rec, Key::Space, Mods::default()).used);
    d.press(Key::Tab);
    assert_eq!((d.focus().as_str(), d.press(Key::Enter)), ("File 0", Some((Do::Open(0), None))));
    // Keys with Alt or Ctrl are commands of the program.
    assert!(!d.st.key(&d.rec, Key::Down, Mods { ctrl: true, ..Default::default() }).used);
}

#[test]
fn a_long_list_paints_only_what_is_near_and_can_be_walked_to_its_end() {
    let mut d = Desk::new(100_000);
    assert!(d.page.asked < 20, "{} rows for a view of four", d.page.asked);
    d.st.set_focus("search", true);
    d.press(Key::Tab);
    d.press(Key::End);
    assert_eq!(d.focus(), "File 99999");
    let spot = d.rec.spot(d.st.focus().unwrap()).unwrap();
    assert!(d.rec.seen(spot, &d.st).unwrap().h > 40.0, "it is in view");
    assert!(d.rec.spots.iter().filter(|s| s.role == Role::Row).count() < 12);
    d.press(Key::PageUp);
    assert_eq!(d.focus(), "File 99995");
    d.press(Key::Home);
    assert_eq!((d.focus().as_str(), d.st.scroll("files".into())), ("File 0", 0.0));
}

#[test]
fn the_wheel_needs_no_painting_until_new_rows_come_near() {
    let mut d = Desk::new(1000);
    let (x, y) = d.middle("files");
    assert!(!d.st.wheel(&d.rec, x, y, 60.0).paint);
    // The record knows where the rows are now, without another pass.
    let id = d.rec.hit(x - 100.0, y, &d.st).unwrap().id;
    let before = d.rec.place(d.rec.spot(id).unwrap(), &d.st).y;
    d.st.wheel(&d.rec, x, y, 10.0);
    assert_eq!(d.rec.place(d.rec.spot(id).unwrap(), &d.st).y, before - 10.0);
    assert!(d.st.wheel(&d.rec, x, y, 5000.0).paint, "far away nothing is painted yet");
    d.st.wheel(&d.rec, x, y, 1e9);
    d.pass();
    assert_eq!(d.st.scroll("files".into()), 1000.0 * 50.0 - 2.0 - 200.0, "not past the end");
    assert!(!d.st.wheel(&d.rec, 5.0, 5.0, 60.0).used, "nothing scrolls there");
}

#[test]
fn the_focus_stays_with_its_row_when_the_list_changes() {
    let mut d = Desk::new(50);
    d.st.set_focus("search", true);
    d.press(Key::Tab);
    d.press(Key::Down);
    d.press(Key::Down);
    assert_eq!(d.focus(), "File 2");
    d.page.files.insert(0, 900);
    d.pass();
    assert_eq!(d.focus(), "File 2", "a new one came in above it");
    d.press(Key::Down);
    assert_eq!(d.focus(), "File 3");
    d.page.files.retain(|f| *f != 3);
    d.pass();
    assert_eq!(d.focus(), "File 4", "gone: the next one takes its place");
    d.page.files.clear();
    d.pass();
    assert_eq!(d.press(Key::Enter), None);
}

#[test]
fn the_pointer_presses_only_where_it_let_go() {
    let mut d = Desk::new(50);
    let (x, y) = d.middle("save");
    assert_eq!(d.click(x, y), Some((Do::Save, None)));
    assert!(d.st.marks(&d.rec, &d.t).ring.is_none(), "no ring for the mouse");
    d.st.pointer_down(&d.rec, x, y, Mods::default());
    assert!(d.st.marks(&d.rec, &d.t).pressed);
    d.st.pointer_move(&d.rec, x, y + 60.0);
    assert_eq!(d.st.marks(&d.rec, &d.t).glow, None, "nothing else lights up meanwhile");
    assert_eq!(d.st.pointer_up(&d.rec, x, y + 60.0).act, None);
    let (x, y) = d.middle("off");
    assert_eq!(d.click(x, y), None);
    // A button in a row goes before the row.
    let row = d.rec.spots.iter().find(|s| s.role == Role::Row).unwrap().id;
    let (x, y) = d.middle(row.with(1));
    assert_eq!(d.click(x, y), Some((Do::Remove(0), None)));
    let (x, y) = d.middle(row);
    assert_eq!(d.click(x, y), Some((Do::Open(0), None)));
    let s = d.st.context(&d.rec, x, y);
    assert_eq!((s.menu.map(|m| m.1), s.act), (Some(Do::Open(0)), None));
}

#[test]
fn a_slider_follows_the_pointer_beyond_its_ends() {
    let mut d = Desk::new(5);
    let r = d.rec.spot("volume".into()).unwrap().area;
    let v = |s: Step<Do>| s.act.and_then(|a| a.value);
    assert_eq!(v(d.st.pointer_down(&d.rec, r.cx(), r.cy(), Mods::default())), Some(Value::At(0.5)));
    assert_eq!(v(d.st.pointer_move(&d.rec, r.cx() + 1.0, r.cy())), None, "still the same step");
    assert_eq!(v(d.st.pointer_move(&d.rec, r.right() + 500.0, r.cy() + 300.0)), Some(Value::At(1.0)));
    d.st.pointer_up(&d.rec, 0.0, 0.0);
    assert_eq!(v(d.st.pointer_move(&d.rec, r.cx(), r.cy())), None);
}

#[test]
fn a_popup_has_everything_to_itself_and_gives_the_focus_back() {
    let mut d = Desk::new(50);
    d.press(Key::Tab);
    d.page.menu = true;
    d.pass();
    assert_eq!(d.focus(), "Open");
    d.press(Key::Down);
    assert_eq!(d.focus(), "Delete", "past what cannot be chosen");
    d.press(Key::Down);
    assert_eq!(d.focus(), "Open", "round and round");
    d.press(Key::Char('d'));
    assert_eq!(d.press(Key::Enter), Some((Do::Menu(2), None)));
    d.press(Key::Tab);
    assert_eq!(d.focus(), "Delete", "the Tab key does not leave it");
    let (x, y) = d.middle("save");
    assert_eq!(d.click(x, y), Some((Do::Dismiss, None)), "a click beside it only closes it");
    d.press(Key::Down);
    assert_eq!(d.press(Key::Escape), Some((Do::Dismiss, None)));
    d.page.menu = false;
    d.pass();
    assert_eq!(d.focus(), "Save");
    assert!(!d.st.key(&d.rec, Key::Escape, Mods::default()).used, "without a popup it belongs to the program");
}

#[test]
fn a_field_finds_the_letter_and_keeps_its_secret() {
    let mut d = Desk::new(5);
    let r = d.rec.spot("search".into()).unwrap().area;
    assert_eq!(d.click(r.x + 1.0, r.cy()), Some((Do::Search, Some(Value::Letter(0, false)))));
    assert!(d.rec.movers.iter().any(|m| m.shape == Shape::Caret), "the caret shows");
    assert_eq!(d.click(r.right() - 1.0, r.cy()), Some((Do::Search, Some(Value::Letter(7, false)))));
    d.st.pointer_down(&d.rec, r.x + 1.0, r.cy(), Mods::default());
    let s = d.st.pointer_move(&d.rec, r.right(), r.cy());
    assert_eq!(s.act.unwrap().value, Some(Value::Letter(7, true)), "dragging marks");
    d.st.away = true;
    d.pass();
    assert!(!d.rec.movers.iter().any(|m| m.shape == Shape::Caret), "another window has the keyboard");
    d.page.secret = true;
    d.pass();
    assert!(!format!("{:?}", d.rec).contains("harbour"));
}

/// Every call into the compositor reports its errors here. How it looks on a screen is another matter.
#[test]
fn a_stage_takes_every_state_without_a_window() {
    let mut d = Desk::new(500);
    let mut stage = Stage::new(&d.gfx).unwrap();
    let pass = |d: &mut Desk, stage: &mut Stage, busy: bool| {
        let Desk { t, st, page, rec, .. } = d;
        *rec = stage
            .paint(t, true, st, 0, &mut |ui| {
                if busy {
                    ui.ring("ring", rect(300.0, 550.0, 40.0, 40.0), "Busy", Level::Busy, "");
                    ui.progress("bar", rect(10.0, 550.0, 200.0, 20.0), "Busy", Level::Busy);
                }
                page.view(ui)
            })
            .unwrap();
    };
    let base = d.t;
    for (scale, t) in [(1.0, base), (1.5, Tokens::new(false, rgb(0x8b7cff))), (2.0, base.with_contrast(Contrast::sample()))] {
        d.t = t;
        stage.resize((400.0, 600.0), scale, 8.0).unwrap();
        pass(&mut d, &mut stage, true);
        assert!(!stage.stale());
        // Along the list, near and far, with the light and the ring on.
        for k in [Key::Tab, Key::PageDown, Key::End, Key::Home] {
            d.st.key(&d.rec, k, Mods::default());
            pass(&mut d, &mut stage, false);
        }
        let (x, y) = d.middle("files");
        d.st.wheel(&d.rec, x, y, 30.0);
        d.st.pointer_down(&d.rec, x, y, Mods::default());
        stage.look(&d.t, &d.st, &d.rec).unwrap();
        d.st.pointer_up(&d.rec, x, y);
        d.page.menu = true;
        pass(&mut d, &mut stage, true);
        d.st.key(&d.rec, Key::Down, Mods::default());
        stage.look(&d.t, &d.st, &d.rec).unwrap();
        d.page.menu = false;
        pass(&mut d, &mut stage, false);
        assert!(stage.tick(Instant::now()).unwrap().is_some(), "the menu is still fading");
        assert_eq!(stage.tick(Instant::now() + Duration::from_secs(5)).unwrap(), None);
        d.st = State::default();
    }
}
