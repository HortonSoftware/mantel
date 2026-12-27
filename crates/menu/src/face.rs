//! How a menu looks: a row of icons and the lines under it, with the menu of the kit.
use crate::entry::Pixels;
use crate::order::{At, Line, Sheet};
use mantel_kit::compose::Bitmap;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::{Corner, Fill, Height, Id, MenuLine, Space, Ui};
use std::rc::Rc;

/// What the entries have brought along, ready to be painted.
#[derive(Default)]
pub struct Pics {
    quick: Vec<Option<Rc<Bitmap>>>,
    lines: Vec<Option<Rc<Bitmap>>>,
}
impl Pics {
    pub fn of(s: &Sheet) -> Pics {
        let one = |p: &Option<Pixels>| p.as_ref().filter(|p| p.fits()).map(|p| Bitmap::new(p.w, p.h, p.bgra.clone()));
        let all = |l: &[Line]| l.iter().map(|l| one(&l.picture)).collect();
        Pics { quick: all(&s.quick), lines: all(&s.lines) }
    }
}

pub fn id(at: At) -> Id {
    match at {
        At::Quick(i) => Id::from("quick").with(i as u64),
        At::Line(i) => Id::from("lines").with(i as u64),
    }
}
/// The other way round.
pub fn at(s: &Sheet, wanted: Id) -> Option<At> {
    (0..s.quick.len()).map(At::Quick).chain((0..s.lines.len()).map(At::Line)).find(|a| id(*a) == wanted)
}
fn lines<'a>(s: &'a Sheet, p: &'a Pics) -> Vec<MenuLine<'a>> {
    let one = |(i, l): (usize, &'a Line)| MenuLine {
        picture: p.lines.get(i).and_then(Option::as_deref),
        glyph: if l.hidden { Some("hide".into()) } else { (!l.glyph.is_empty()).then(|| l.glyph.into()) },
        keys: &l.keys,
        checked: l.chosen,
        disabled: l.off,
        apart: l.apart,
        strong: l.strong,
        opens: l.opens,
        ..MenuLine::new(&l.text)
    };
    s.lines.iter().enumerate().map(one).collect()
}
/// Side of a button in the row, and what lies around the row.
fn row<A>(ui: &Ui<A>) -> (f32, f32) {
    (ui.t.height(Height::MenuLine) + 4.0, ui.t.space(Space::Tight).max(4.0))
}

pub fn size<A: Clone>(ui: &Ui<A>, s: &Sheet, p: &Pics) -> (f32, f32) {
    let (mut w, mut h) = if s.lines.is_empty() { (0.0, 0.0) } else { ui.menu_size(&lines(s, p)) };
    if !s.quick.is_empty() {
        let (side, pad) = row(ui);
        w = w.max(side * s.quick.len() as f32 + 2.0 * pad);
        h += side + if s.lines.is_empty() { 2.0 * pad } else { pad + 1.0 };
    }
    // Names of files can be as long as they like.
    (w.min(420.0 * ui.t.text_scale.max(1.0)).ceil(), h.ceil())
}
pub fn draw(ui: &mut Ui<At>, s: &Sheet, p: &Pics, (w, h): (f32, f32), name: &str) {
    let all = lines(s, p);
    let mut a = rect(0.0, 0.0, w, h);
    if !s.quick.is_empty() {
        let (side, pad) = row(ui);
        let top = a.cut_top(side + pad);
        for (i, l) in s.quick.iter().enumerate() {
            let r = rect(pad + i as f32 * side, top.y + pad, side, side);
            ui.icon_button(id(At::Quick(i)), r, l.glyph, &l.text, l.off, At::Quick(i));
            if let Some(b) = p.quick.get(i).and_then(Option::as_deref).filter(|_| l.glyph.is_empty()) {
                ui.paint(|to| to.image_fit(b, r.center(16.0, 16.0), if l.off { 0.4 } else { 1.0 }));
            }
        }
        if !s.lines.is_empty() {
            let line = a.cut_top(1.0);
            ui.surface(rect(line.x + 12.0, line.y, line.w - 24.0, 1.0), Corner::Full, Fill::Track);
        }
    }
    if s.lines.is_empty() {
        return;
    }
    let total = ui.menu_size(&all).1;
    let menu = |ui: &mut Ui<At>, r: Rect| ui.menu("lines", r, name, &all, At::Line);
    if total <= a.h + 1.0 {
        menu(ui, a);
    } else {
        ui.scroll("view", a, |ui| {
            menu(ui, rect(0.0, 0.0, a.w, total));
            total
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::{arrange, tests::file, Wish};
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::{compose::Gfx, offscreen, system, State, Tokens};

    #[test]
    fn a_menu_that_was_cut_short_scrolls_to_its_last_line() {
        let _drawing = system::prepare_thread().unwrap();
        let (gfx, t) = (Gfx::new().unwrap(), Tokens::new(true, rgb(0x4cc2ff)));
        let s = arrange(&file(), &[], Wish { more: true, ..Wish::default() });
        let (p, mut st, mut whole) = (Pics::of(&s), State::default(), (0.0, 0.0));
        offscreen::record::<At>(&gfx, &t, &mut st, 0, &mut |ui| whole = size(ui, &s, &p)).unwrap();
        let low = (whole.0, whole.1 / 2.0);
        let last = id(At::Line(s.lines.len() - 1));
        let rec = offscreen::record(&gfx, &t, &mut st, 0, &mut |ui| draw(ui, &s, &p, low, "Menu")).unwrap();
        assert!(rec.spot(last).is_none_or(|l| rec.seen(l, &st).is_none()), "it does not fit");
        st.set_focus(last, true);
        st.show(&rec, last);
        let rec = offscreen::record(&gfx, &t, &mut st, 0, &mut |ui| draw(ui, &s, &p, low, "Menu")).unwrap();
        let r = rec.seen(rec.spot(last).unwrap(), &st).expect("it has come into view");
        assert!(r.bottom() <= low.1 + 0.5 && rec.hit(r.cx(), r.cy(), &st).is_some_and(|h| h.id == last));
    }
}
