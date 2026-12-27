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
