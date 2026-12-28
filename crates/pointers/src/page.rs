//! The window: whether they are used, what they look like, their colour and size.
use crate::app::Face;
use crate::draw::draw;
use crate::plan::*;
use crate::shapes::{Shape, ALL, STYLES};
use mantel_kit::compose::{Align, Bitmap, TextStyle};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{App, Handle};
use mantel_kit::{Act, Button, Corner, Fill, Height, Ink, Space, State as Ui_, Tone, Type, Ui, Value};
use mantel_protocol::{json, Value as Json};
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::w;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const SIZE: (f32, f32) = (420.0, 540.0);
const ACROSS: usize = 6;
/// The largest they are shown here, in units.
const MOST: f32 = 64.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    On,
    Instead,
    Set,
    Colour,
    Size,
    Windows,
}
/// Has a setting kept, by its name in the manifest.
type Keep = Box<dyn Fn(&str, Json)>;

pub struct Page {
    face: Rc<RefCell<Face>>,
    keep: Keep,
    closed: Box<dyn Fn()>,
    /// The pictures, for the look and size that they were drawn for.
    drawn: Option<(Look, Vec<Rc<Bitmap>>)>,
    /// The arrow of each set.
    arrows: Option<(Look, Vec<Rc<Bitmap>>)>,
}
impl Page {
    pub fn new(face: Rc<RefCell<Face>>, keep: Keep, closed: Box<dyn Fn()>) -> Page {
        Page { face, keep, closed, drawn: None, arrows: None }
    }
    /// So many pixels to a side.
    fn pictures(&mut self, look: Look) -> &[Rc<Bitmap>] {
        if self.drawn.as_ref().is_none_or(|d| d.0 != look) {
            let one = |s: Shape| {
                let i = draw(look.set, s, look.size, look.colours, true).remove(0);
                Bitmap::new(i.size, i.size, i.multiplied())
            };
            self.drawn = Some((look, ALL.map(one).into()));
        }
        self.drawn.as_ref().map_or(&[], |d| &d.1)
    }
    fn arrows(&mut self, look: Look) -> Vec<Rc<Bitmap>> {
        if self.arrows.as_ref().is_none_or(|a| a.0 != look) {
            let one = |s: &(crate::shapes::Style, &str, &str)| {
                let i = draw(s.0, Shape::Arrow, look.size, look.colours, true).remove(0);
                Bitmap::new(i.size, i.size, i.multiplied())
            };
            self.arrows = Some((look, STYLES.iter().map(one).collect()));
        }
        self.arrows.as_ref().map_or(vec![], |a| a.1.clone())
    }
    /// The sets side by side, each with its arrow and its name.
    fn sets(&mut self, ui: &mut Ui<Do>, area: Rect, face: &Face) {
        let (k, t) = (ui.scale(), *ui.t);
        let px = (32.0 * k).round();
        let all = self.arrows(Look { set: Default::default(), size: px as u32, made_for: 0, still: true, ..face.look });
        let cells = area.columns(STYLES.len(), t.space(Space::Tight));
        let chosen = face.settings.set;
        for ((set, _, name), (cell, b)) in STYLES.iter().zip(cells.iter().zip(&all)) {
            let on = *set == chosen;
            ui.surface(*cell, Corner::Control, if on { Fill::Raised } else { Fill::Card });
            let mut c = *cell;
            let word = c.cut_bottom(t.line(Type::Caption) + 8.0);
            let whole = |v: f32| (v * k).round() / k;
            // The arrows stand in the corner of their picture, so that is moved to where they look centred.
            let push = if *set == crate::shapes::Style::Dot { 0.0 } else { 6.0 };
            ui.paint(|p| p.image(b, rect(whole(c.cx() - px / k / 2.0 + push), whole(c.cy() - px / k / 2.0 + push / 2.0), px / k, px / k), 0.0, 1.0));
            // Only painted: a screen reader has the names from the choice.
            let style = TextStyle { align: Align::Center, ..t.style(Type::Caption, if on { Ink::OnRaised } else { Ink::Dim }) };
            ui.paint(|p| p.text(name, word, style));
        }
        let signs: Vec<_> = STYLES.iter().zip(&cells).map(|(s, c)| (*c, s.2.to_string(), s.0 == chosen)).collect();
        ui.signs("set-choice", area, "Set", &signs, Do::Set);
    }
    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let face = self.face.borrow().clone();
        let t = *ui.t;
        let (edge, gap) = (t.space(Space::Edge), t.space(Space::Gap));
        let mut a = rect(area.x + edge, area.y, area.w - 2.0 * edge, area.h - edge);

        let line = a.cut_top(t.height(Height::Control));
        let name = "Use these pointers";
        ui.text(rect(line.x + 4.0, line.y, line.w - 4.0 - ui.switch_size().0, line.h), name, Type::Body, Ink::Text);
        ui.switch("on", line, name, face.settings.on, false, Do::On);

        if face.offered {
            let line = a.cut_top(t.height(Height::Control));
            let name = "Use instead of your Windows pointer style";
            ui.text(rect(line.x + 4.0, line.y, line.w - 4.0 - ui.switch_size().0, line.h), name, Type::Body, Ink::Text);
            ui.switch("instead", line, name, face.settings.instead, false, Do::Instead);
            // Otherwise the way there is next to the note.
            if face.state != State::Away(Why::Own) || face.trouble.is_some() {
                let mut line = a.cut_top(t.height(Height::Control));
                let b = Button::new("Settings");
                let end = line.cut_right(ui.button_width(&b));
                ui.text(rect(line.x + 4.0, line.y, line.w - 4.0, line.h), "Windows pointer style", Type::Body, Ink::Text);
                ui.button("windows", end, b, Do::Windows);
            }
        }
        a.cut_top(gap);
        let sets = a.cut_top(56.0 + t.line(Type::Caption));
        self.sets(ui, sets, &face);
        a.cut_top(gap);

        // From the bottom, so that the pictures get the room that is left.
        for (id, name, options, chosen, act) in
            [("size", "Size", SIZES.map(|s| s.2).to_vec(), face.settings.size as usize, Do::Size), ("colour", "Colour", COLOURS.map(|c| c.2).to_vec(), face.settings.colour as usize, Do::Colour)]
        {
            let mut line = a.cut_bottom(t.height(Height::Choice));
            let word = line.cut_left(ui.width("Colour", Type::Body) + gap + 4.0);
            ui.text(rect(word.x + 4.0, word.y, word.w - 4.0, word.h), name, Type::Body, Ink::Text);
            ui.choice(id, line, name, &options, chosen, act);
            a.cut_bottom(gap);
        }
        match (&face.trouble, face.state) {
            (Some(why), _) => {
                ui.note(&mut a, Tone::Bad, why);
                a.cut_top(gap);
            }
            (None, State::Away(why)) => {
                let b = Button::new("Settings");
                let mut line = a;
                let end = line.cut_right(if why == Why::Own { ui.button_width(&b) } else { 0.0 });
                if why == Why::Own {
                    line.cut_right(t.space(Space::Tight));
                }
                let from = line.y;
                ui.note(&mut line, Tone::Neutral, why.text());
                let r = a.cut_top(line.y - from);
                if why == Why::Own {
                    let h = t.height(Height::Control);
                    ui.button("windows", rect(end.x, r.cy() - h / 2.0, end.w, h), b, Do::Windows);
                }
                a.cut_top(gap);
            }
            _ => {}
        }
        ui.surface(a, Corner::Card, Fill::Card);
        ui.picture("set", a, "The pointers");
        let k = ui.scale();
        let rows = ALL.len().div_ceil(ACROSS);
        let (w, h) = ((a.w - 2.0 * gap) / ACROSS as f32, (a.h - 2.0 * gap) / rows as f32);
        // As large as they are on this screen, as long as there is room.
        let size = match face.settings.size {
            Size::Windows => face.look.size as f32 / k,
            Size::Normal => 32.0,
            Size::Large => 48.0,
            Size::Larger => 64.0,
        };
        let px = (size.min(MOST).min(w).min(h).max(16.0) * k).round();
        let all: Vec<_> = self.pictures(Look { size: px as u32, made_for: 0, still: true, ..face.look }).to_vec();
        ui.paint(|p| {
            for (i, b) in all.iter().enumerate() {
                let (x, y) = (a.x + gap + w * ((i % ACROSS) as f32 + 0.5), a.y + gap + h * ((i / ACROSS) as f32 + 0.5));
                // On whole pixels, as on the screen.
                let whole = |v: f32| (v * k - px / 2.0).round() / k;
                p.image(b, rect(whole(x), whole(y), px / k, px / k), 0.0, 1.0);
            }
        });
    }
    fn done(&mut self, d: Do, v: Option<Value>) {
        match (d, v) {
            (Do::On, Some(Value::On(on))) => (self.keep)("on", json!(on)),
            (Do::Instead, Some(Value::On(on))) => (self.keep)("instead", json!(on)),
            (Do::Set, Some(Value::Pick(i))) => (self.keep)("set", json!(STYLES[i.min(STYLES.len() - 1)].1)),
            (Do::Colour, Some(Value::Pick(i))) => (self.keep)("colour", json!(COLOURS[i.min(2)].1)),
            (Do::Size, Some(Value::Pick(i))) => (self.keep)("size", json!(SIZES[i.min(3)].1)),
            // SAFETY: opens a page of the settings of Windows; the texts are ours.
            (Do::Windows, _) => unsafe {
                ShellExecuteW(None, w!("open"), w!("ms-settings:easeofaccess-mousepointer"), None, None, SW_SHOWNORMAL);
            },
            _ => {}
        }
    }
}
impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area);
    }
    fn act(&mut self, act: Act<Do>, _: &mut Ui_, _: Handle) {
        self.done(act.action, act.value);
    }
    fn closed(&mut self) {
        (self.closed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_kit::compose::Gfx;
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::{offscreen, system, Tokens};

    #[test]
    fn the_way_to_the_style_of_windows_is_there_while_one_is_set() {
        let _drawing = system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let t = Tokens::new(true, rgb(0x8b7cff));
        let ways = |on, instead, own, trouble: Option<&str>| {
            let (s, f) = (Settings { on, instead, ..Settings::default() }, Facts { own, ..Facts::default() });
            let face = Face { settings: s, state: decide(&s, &f), offered: offered(&s, &f), look: look(&s, &f), trouble: trouble.map(String::from) };
            let mut p = Page::new(Rc::new(RefCell::new(face)), Box::new(|_, _| {}), Box::new(|| {}));
            let area = rect(0.0, 0.0, SIZE.0, SIZE.1);
            let rec = offscreen::record(&gfx, &t, &mut Ui_::default(), 0, &mut |ui| p.draw(ui, area)).unwrap();
            rec.spots.iter().filter(|s| s.id == "windows".into()).count()
        };
        assert_eq!(ways(true, false, true, None), 1, "next to the note");
        assert_eq!(ways(true, true, true, None), 1, "ours are used instead");
        assert_eq!(ways(true, true, true, Some("It did not work.")), 1);
        assert_eq!(ways(true, false, true, Some("It did not work.")), 1);
        assert_eq!(ways(true, true, false, None), 0, "there is none");
        assert_eq!(ways(false, false, true, None), 0);
    }

    #[test]
    fn what_is_chosen_is_what_the_manifest_calls_it() {
        let s = Settings::default();
        let face = Face { settings: s, state: State::Off, offered: false, look: look(&s, &Facts::default()), trouble: None };
        let kept: Rc<RefCell<Vec<(String, Json)>>> = Rc::default();
        let to = kept.clone();
        let mut p = Page::new(Rc::new(RefCell::new(face)), Box::new(move |k, v| to.borrow_mut().push((k.into(), v))), Box::new(|| {}));
        p.done(Do::On, Some(Value::On(true)));
        p.done(Do::Instead, Some(Value::On(true)));
        p.done(Do::Set, Some(Value::Pick(4)));
        p.done(Do::Colour, Some(Value::Pick(2)));
        p.done(Do::Size, Some(Value::Pick(3)));
        let all: Json = kept.borrow().iter().cloned().collect::<mantel_protocol::Map<_, _>>().into();
        assert_eq!(Settings::read(&all), Settings { on: true, instead: true, set: crate::shapes::Style::Dot, colour: Colour::Accent, size: Size::Larger });
    }
}
