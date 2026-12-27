//! A grid with headings, worked with pointer and keyboard, without a window.
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::*;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Beside,
    Cell(u64),
}
struct Desk {
    gfx: Rc<Gfx>,
    st: State,
    keys: Vec<u64>,
    asked: usize,
    eager: bool,
    rec: Record<Do>,
    _drawing: system::Drawing,
}
impl Desk {
    fn new(n: u64) -> Self {
        let drawing = system::prepare_thread().unwrap();
        let mut d = Self { gfx: Gfx::new().unwrap(), st: State::default(), keys: (0..n).collect(), asked: 0, eager: false, rec: Record::default(), _drawing: drawing };
        d.pass();
        d
    }
    fn pass(&mut self) {
        let (keys, asked, eager) = (&self.keys, &mut self.asked, self.eager);
        // Seven to a day, three to a row.
        let parts: Vec<usize> = keys.chunks(7).map(<[u64]>::len).collect();
        let cells = Rc::new(Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &parts));
        let t = Tokens::new(true, rgb(0x8b7cff));
        self.rec = offscreen::record(&self.gfx, &t, &mut self.st, 0, &mut |ui| {
            let head = |ui: &mut Ui<Do>, i: usize, r| ui.text(r, &format!("Day {i}"), Type::Label, Ink::Dim);
            ui.grid("grid", rect(10.0, 10.0, 330.0, 300.0), "Files", &cells, &|i| keys[i], Do::Beside, head, |ui, i, id, r| {
                *asked += 1;
                ui.cell(id, r, 8.0, &format!("File {}", keys[i]), "", false, Do::Cell(keys[i]));
            });
            if eager {
                ui.eager("grid");
            }
        })
        .unwrap();
    }
    fn took(&mut self, s: Step<Do>) -> Option<(Do, Option<Value>)> {
        if s.paint {
            self.pass();
        }
        s.act.map(|a| (a.action, a.value))
    }
    fn press(&mut self, k: Key, m: Mods) -> Option<(Do, Option<Value>)> {
        let s = self.st.key(&self.rec, k, m);
        self.took(s)
    }
    fn focus(&self) -> String {
        self.st.focus().and_then(|f| self.rec.spot(f)).map_or_else(String::new, |s| s.name.clone())
    }
}
const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
const SHIFT: Mods = Mods { shift: true, ..NONE };

#[test]
fn a_grid_of_ten_thousand_asks_only_for_what_is_near_and_is_walked_by_keys() {
    let mut d = Desk::new(10_000);
    assert!(d.asked < 60, "{}", d.asked);
    d.press(Key::Tab, NONE);
    assert_eq!(d.focus(), "File 0");
    d.press(Key::Down, NONE);
    d.press(Key::Right, NONE);
    assert_eq!(d.focus(), "File 4");
    d.asked = 0;
    d.press(Key::End, NONE);
    assert_eq!(d.focus(), "File 9999");
    assert!(d.asked < 200, "{}", d.asked);
    let s = d.rec.spot(d.st.focus().unwrap()).unwrap();
    assert!(d.rec.seen(s, &d.st).is_some_and(|r| (r.h - s.area.h).abs() < 0.1), "all of it can be seen");
    assert_eq!(d.press(Key::Enter, NONE), Some((Do::Cell(9999), None)));
    assert_eq!(d.st.way(), Way::Key(Key::Enter, NONE));
    assert_eq!(d.press(Key::Up, SHIFT), Some((Do::Beside, Some(Value::Span(9999, 9996)))));
    // One comes in front of all others: the focus stays with its cell.
    assert_eq!(d.focus(), "File 9996");
    d.keys.insert(0, 77_777);
    d.pass();
    assert_eq!(d.focus(), "File 9996");
}
#[test]
fn a_cell_is_pulled_out_and_a_click_beside_the_cells_is_told() {
    let mut d = Desk::new(8);
    let c = d.rec.spots.iter().find(|s| s.name == "File 1").unwrap();
    let (r, id) = (d.rec.place(c, &d.st), c.id);
    let ctrl = Mods { ctrl: true, ..NONE };
    d.st.pointer_down(&d.rec, r.cx(), r.cy(), ctrl);
    assert_eq!(d.st.pointer_move(&d.rec, r.cx() + 3.0, r.cy()).drag, None, "a hand that shakes");
    assert_eq!(d.st.pointer_up(&d.rec, r.cx() + 3.0, r.cy()).act.map(|a| a.action), Some(Do::Cell(1)));
    assert_eq!(d.st.way(), Way::Pointer(ctrl));
    d.st.pointer_down(&d.rec, r.cx(), r.cy(), NONE);
    assert_eq!(d.st.pointer_move(&d.rec, r.cx() + 20.0, r.cy()).drag, Some((id, Do::Cell(1))));
    assert_eq!(d.st.pointer_up(&d.rec, r.cx() + 20.0, r.cy()).act, None, "it was no click");
    // In the last row there is one cell and then nothing.
    d.st.pointer_down(&d.rec, 300.0, 290.0, NONE);
    assert_eq!(d.st.pointer_up(&d.rec, 300.0, 290.0).act.map(|a| a.action), Some(Do::Beside));
    assert_eq!(d.focus(), "File 1", "the focus stays");
}
#[test]
fn in_an_eager_grid_every_arrow_and_a_right_click_beside_the_cells_are_told() {
    let mut d = Desk::new(8);
    d.press(Key::Tab, NONE);
    assert_eq!(d.press(Key::Right, NONE), None);
    assert_eq!(d.st.context(&d.rec, 300.0, 290.0).menu, None);
    d.eager = true;
    d.pass();
    assert_eq!(d.press(Key::Right, NONE), Some((Do::Beside, Some(Value::Span(1, 2)))));
    assert_eq!((d.st.way(), d.focus()), (Way::Key(Key::Right, NONE), "File 2".into()));
    let grid = "grid".into();
    assert_eq!(d.st.context(&d.rec, 300.0, 290.0).menu, Some((grid, Do::Beside, 300.0, 290.0)));
    assert_eq!(d.focus(), "File 2", "the focus stays");
}
#[test]
fn a_program_that_reads_the_screen_chooses_in_an_eager_grid_only() {
    let mut d = Desk::new(8);
    let id = d.rec.spots.iter().find(|s| s.name == "File 3").unwrap().id;
    assert_eq!(d.st.choose(&d.rec, id, Choose::Only).act, None);
    d.eager = true;
    d.pass();
    let act = |s: Step<Do>| s.act.map(|a| (a.action, a.value));
    assert_eq!(act(d.st.choose(&d.rec, id, Choose::Only)), Some((Do::Cell(3), Some(Value::Choose(Choose::Only)))));
    assert_eq!((d.focus(), d.st.way()), ("File 3".into(), Way::Other));
    let other = d.rec.spots.iter().find(|s| s.name == "File 5").unwrap().id;
    assert_eq!(act(d.st.choose(&d.rec, other, Choose::Add)), Some((Do::Cell(5), Some(Value::Choose(Choose::Add)))));
    assert_eq!(d.focus(), "File 3");
}
#[test]
fn a_frame_is_drawn_from_beside_the_cells() {
    let mut d = Desk::new(30);
    d.eager = true;
    d.pass();
    let act = |s: Step<Do>| s.act.map(|a| (a.action, a.value));
    // The last day has two, so beside them is nothing.
    d.press(Key::Tab, NONE);
    d.press(Key::End, NONE);
    let (id, y) = ("grid".into(), d.st.scroll("grid".into()));
    let spot = d.rec.spots.iter().find(|s| s.name == "File 29").unwrap();
    let last = d.rec.place(spot, &d.st);
    let (x0, y0) = (last.right() + 30.0, last.cy());
    d.st.pointer_down(&d.rec, x0, y0, NONE);
    assert_eq!(act(d.st.pointer_move(&d.rec, x0 - 3.0, y0)), None, "a hand that shakes");
    let r = rect(last.cx() - 10.0, y0 - 40.0 - 10.0 + y, x0 - last.cx(), 40.0);
    let Some((Do::Beside, Some(Value::Frame(f, true)))) = act(d.st.pointer_move(&d.rec, last.cx(), y0 - 40.0)) else { panic!() };
    assert!((f.x - r.x).abs() < 0.01 && (f.y - r.y).abs() < 0.01 && (f.w - r.w).abs() < 0.01 && (f.h - r.h).abs() < 0.01, "{f:?} {r:?}");
    // Scrolling makes it larger.
    d.st.scroll_to(id, y - 100.0);
    d.pass();
    assert_eq!(d.st.band().map(|b| (b.0, b.1.h.round())), Some((id, 140.0)));
    assert!(matches!(act(d.st.pointer_up(&d.rec, last.cx(), y0 - 40.0)), Some((Do::Beside, Some(Value::Frame(_, false))))));
    assert_eq!(d.st.band(), None);
    // Without a frame that is a click.
    d.st.pointer_down(&d.rec, x0, y0, NONE);
    d.st.pointer_lost();
    assert_eq!(act(d.st.pointer_up(&d.rec, x0, y0)), None);
}
#[test]
fn a_field_in_a_cell_keeps_the_focus_while_it_is_scrolled_away() {
    let d = Desk::new(300);
    let (keys, gfx) = (d.keys.clone(), d.gfx.clone());
    let cells = Rc::new(Cells::new(330.0, 100.0, 0.5, 10.0, 10.0, 30.0, &[300]));
    let t = Tokens::new(true, rgb(0x8b7cff));
    let pass = |st: &mut State| {
        offscreen::record(&gfx, &t, st, 0, &mut |ui| {
            ui.grid(
                "grid",
                rect(10.0, 10.0, 330.0, 300.0),
                "Files",
                &cells,
                &|i| keys[i],
                Do::Beside,
                |_: &mut Ui<Do>, _, _| {},
                |ui, i, id, r| {
                    ui.cell(id, r, 8.0, &format!("File {i}"), "", false, Do::Cell(keys[i]));
                    if i == 1 {
                        ui.inside(id, |ui| ui.field("name", r.inset(4.0, 10.0), Field { label: "Name", text: "boat", ..Default::default() }, Do::Beside));
                    }
                },
            );
        })
        .unwrap()
    };
    let st = &mut State::default();
    pass(st);
    st.set_focus("name", true);
    st.pin(Some("name".into()));
    let rec = pass(st);
    // A click in it goes to a letter, also after some scrolling.
    st.scroll_to("grid", 8.0);
    let at = rec.place(rec.spot("name".into()).unwrap(), st);
    assert_eq!(st.pointer_down(&rec, at.right() - 2.0, at.cy(), NONE).act.and_then(|a| a.value), Some(Value::Letter(4, false)));
    st.pointer_up(&rec, at.right() - 2.0, at.cy());
    st.scroll_to("grid", 4000.0);
    let rec = pass(st);
    assert!(rec.spot("name".into()).is_none() && st.focus() == Some("name".into()));
    assert!(!st.key(&rec, Key::Char('a'), NONE).used, "it goes to the program");
    st.scroll_to("grid", 0.0);
    pass(st);
    assert_eq!(st.focus(), Some("name".into()));
    st.pin(None);
    st.scroll_to("grid", 4000.0);
    pass(st);
    assert_ne!(st.focus(), Some("name".into()));
}
