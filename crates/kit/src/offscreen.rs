//! A view as pixels, put together the way the compositor does it. For tests and for looking at things without a window.
use crate::record::*;
use crate::state::State;
use crate::tokens::*;
use crate::ui::{draw_mover, run, Pass, Ui};
use smooth_compose::{Bitmap, Gfx, Painter};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use windows::core::Result;

/// Passes over the view until nothing changes any more, which is at most a few times.
pub fn record<A>(gfx: &Gfx, t: &Tokens, st: &mut State, now: u64, view: &mut dyn FnMut(&mut Ui<A>)) -> Result<Record<A>> {
    loop_passes(st, |st| {
        let mut rec = None;
        gfx.offscreen(1, 1, 1.0, |p| rec = Some(run(p, t, st, now, Pass::Main, view)))?;
        Ok(rec.unwrap_or_default())
    })
}
pub(crate) fn loop_passes<A>(st: &mut State, mut pass: impl FnMut(&State) -> Result<Record<A>>) -> Result<Record<A>> {
    let mut rec = pass(st)?;
    for _ in 0..3 {
        if !st.settle(&rec) {
            break;
        }
        rec = pass(st)?;
    }
    Ok(rec)
}

/// Premultiplied BGRA, `size` times `scale` large. `back` paints what is behind the window, already blurred.
#[allow(clippy::too_many_arguments)]
pub fn picture<A>(gfx: &Gfx, t: &Tokens, st: &mut State, size: (f32, f32), scale: f32, now: u64, back: &dyn Fn(&mut Painter), view: &mut dyn FnMut(&mut Ui<A>)) -> Result<(Vec<u8>, Record<A>)> {
    let px = |v: f32| (v * scale).ceil().max(1.0) as u32;
    let layer = |w: f32, h: f32, draw: &mut dyn FnMut(&mut Painter)| -> Result<Rc<Bitmap>> { Ok(Bitmap::new(px(w), px(h), gfx.offscreen(px(w), px(h), scale, |p| draw(p))?)) };
    // Passes until it holds still, then the one that is kept.
    let mut rec = record(gfx, t, st, now, view)?;
    let main = layer(size.0, size.1, &mut |p| rec = run(p, t, st, now, Pass::Main, view))?;
    let mut strips = vec![];
    for s in &rec.strips {
        let (w, h) = (s.view.w, (s.to - s.from).max(1.0));
        let mut b = layer(w, h, &mut |p| drop(run(p, t, st, now, Pass::Strip(*s), view)))?;
        soften(Rc::get_mut(&mut b).unwrap(), s, st.scroll(s.id), scale);
        strips.push((*s, b));
    }
    let popup = match rec.popup.as_ref().map(|p| p.area) {
        Some(a) => Some((a, layer(a.w, a.h, &mut |p| drop(run(p, t, st, now, Pass::Popup, view)))?)),
        None => None,
    };
    let marks = st.marks(&rec, t);
    let put = |p: &Painter, b: &Bitmap, x: f32, y: f32| p.image(b, rect(x, y, b.w as f32 / scale, b.h as f32 / scale), 0.0, 1.0);
    let sheet = |p: &mut Painter, popup: bool, main: &Bitmap, at: Rect| {
        let movers = || rec.movers.iter().filter(move |m| m.popup == popup);
        let under = |m: &&Mover| matches!(m.shape, Shape::Slab { under: true, .. });
        movers().filter(under).for_each(|m| draw_mover(p, m));
        put(p, main, at.x, at.y);
        for (s, b) in strips.iter().filter(|s| s.0.popup == popup) {
            p.clip(s.view);
            put(p, b, s.view.x, s.view.y + s.from - st.scroll(s.id));
            p.unclip();
            if let Some(r) = s.thumb(st.scroll(s.id)) {
                p.fill(r, 2.0, t.ink(Ink::Faint));
            }
        }
        movers().filter(|m| !under(m)).for_each(|m| draw_mover(p, m));
    };
    let out = gfx.offscreen(px(size.0), px(size.1), scale, |p| {
        let area = p.area();
        back(p);
        glass(p, area, 0.0, &t.palette);
        sheet(p, false, &main, area);
        if let Some((a, b)) = &popup {
            // What lies under it is blurred on a screen. Here it is only covered.
            let radius = t.corner(Corner::Popup);
            for i in 1..8 {
                p.fill(a.inset(-2.0 * i as f32, -2.0 * i as f32).offset(0.0, 3.0), radius + 2.0 * i as f32, Color::BLACK.alpha(0.03));
            }
            p.fill(*a, radius, t.palette.solid);
            glass(p, *a, radius, &t.palette);
            sheet(p, true, b, *a);
        }
        let (col, line) = t.glow();
        if let Some((r, q)) = marks.glow {
            let r = if marks.pressed { r.inset(2.0, 2.0) } else { r };
            if line > 0.0 {
                p.stroke(r, q, line, col)
            } else {
                p.fill(r, q, col)
            }
        }
        if let Some((r, q)) = marks.ring {
            p.stroke(r, q, 2.0, t.ring());
        }
    })?;
    Ok((out, rec))
}

fn glass(p: &Painter, r: Rect, radius: f32, c: &Palette) {
    p.fill_gradient(r, radius, &[(0.0, c.tint.0), (1.0, c.tint.1)], false);
    p.stroke(r, radius, 1.0, c.rim.0.alpha(c.rim.0.a * 0.6));
}

/// Fades an end of the view out while there is more behind it.
fn soften(b: &mut Bitmap, s: &Strip, scroll: f32, scale: f32) {
    let (top, bottom) = (SOFT.min(scroll), SOFT.min(s.most() - scroll));
    let row = b.w as usize * 4;
    for (i, line) in b.bgra.chunks_exact_mut(row).enumerate() {
        let y = s.from + (i as f32 + 0.5) / scale - scroll;
        let a = if top > 0.0 { (y / top).clamp(0.0, 1.0) } else { 1.0 };
        let z = if bottom > 0.0 { ((s.view.h - y) / bottom).clamp(0.0, 1.0) } else { 1.0 };
        let k = a.min(z);
        if k < 1.0 {
            line.iter_mut().for_each(|v| *v = (*v as f32 * k).round() as u8);
        }
    }
}
