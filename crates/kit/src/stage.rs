//! Puts a view on the compositor: a piece of glass, the picture, the strips that scroll, and everything that moves.
//! It needs no window, so it can be tested without one.
use crate::offscreen::loop_passes;
use crate::record::*;
use crate::state::State;
use crate::tokens::*;
use crate::ui::{run, Pass, Ui};
use smooth_compose::glass::span;
use smooth_compose::parts::{glide, soft_edges, Caret, Frame};
use smooth_compose::{Backdrop, Gfx, Glass, GlassStyle, Layer};
use smooth_shapes::color::Color;
use smooth_shapes::rect;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// A picture with what moves under and over it.
struct Sheet {
    root: ContainerVisual,
    under: ContainerVisual,
    picture: Layer,
    strips: ContainerVisual,
    over: ContainerVisual,
}
impl Sheet {
    fn new(gfx: &Rc<Gfx>) -> Result<Sheet> {
        let c = &gfx.compositor;
        let s = Sheet { root: c.CreateContainerVisual()?, under: c.CreateContainerVisual()?, picture: gfx.layer()?, strips: c.CreateContainerVisual()?, over: c.CreateContainerVisual()? };
        let kids = s.root.Children()?;
        kids.InsertAtTop(&s.under)?;
        kids.InsertAtTop(&s.picture.visual)?;
        kids.InsertAtTop(&s.strips)?;
        kids.InsertAtTop(&s.over)?;
        Ok(s)
    }
}

struct StripView {
    clip: ContainerVisual,
    scroller: ContainerVisual,
    layer: Layer,
    bar: Frame,
    at: f32,
    fades: Option<(Strip, f32)>,
}

enum Moving {
    Slab(Frame, Color),
    Caret(Caret),
    Busy(Visual),
}
struct MoverView {
    moving: Moving,
    visual: Visual,
    was: Mover,
}

pub struct Stage {
    gfx: Rc<Gfx>,
    /// Goes into the window.
    pub root: ContainerVisual,
    glass: Glass,
    sheet: Sheet,
    /// For what paints itself, such as a video: over the view and under a popup. In pixels.
    pub guests: ContainerVisual,
    popup: Option<(Id, Glass, Sheet)>,
    /// Closed, but still fading out.
    old: Vec<Glass>,
    strips: HashMap<Id, StripView>,
    movers: HashMap<Id, MoverView>,
    top: ContainerVisual,
    marks: Option<(Frame, Frame)>,
    style: Option<GlassStyle>,
    looks: Option<(Tokens, bool)>,
    size: (f32, f32),
    scale: f32,
    corner: f32,
    /// How dark the shadow is. Something small over a picture that counts has none, with 0.
    pub shade: f32,
}

impl Stage {
    pub fn new(gfx: &Rc<Gfx>) -> Result<Stage> {
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        let glass = Glass::new(gfx, (1.0, 1.0))?;
        let sheet = Sheet::new(gfx)?;
        glass.content.Children()?.InsertAtTop(&sheet.root)?;
        let guests = c.CreateContainerVisual()?;
        glass.content.Children()?.InsertAtTop(&guests)?;
        let top = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&glass.root)?;
        root.Children()?.InsertAtTop(&top)?;
        glass.show()?;
        Ok(Stage {
            gfx: gfx.clone(),
            root,
            glass,
            sheet,
            guests,
            popup: None,
            old: vec![],
            strips: HashMap::new(),
            movers: HashMap::new(),
            top,
            marks: None,
            style: None,
            looks: None,
            size: (0.0, 0.0),
            scale: 1.0,
            corner: 0.0,
            shade: 1.0,
        })
    }
    /// A stage inside a window that has a picture of its own: the glass blurs what lies under it in the same window.
    pub fn over(gfx: &Rc<Gfx>) -> Result<Stage> {
        let s = Stage::new(gfx)?;
        s.glass.over()?;
        Ok(s)
    }
    /// `size` in units of the view. `corner` is the rounding the window gets from Windows.
    pub fn resize(&mut self, size: (f32, f32), scale: f32, corner: f32) -> Result<()> {
        if (size, scale, corner) == (self.size, self.scale, self.corner) {
            return Ok(());
        }
        if scale != self.scale {
            // Shadow and lines have a thickness of their own.
            self.looks = None;
        }
        (self.size, self.scale, self.corner) = (size, scale, corner);
        let r = rect(0.0, 0.0, size.0, size.1).scale(scale);
        self.glass.resize_overlay(r.w, r.h)?;
        if let Some((_, g, _)) = &self.popup {
            g.resize_overlay(r.w, r.h)?;
        }
        if let Some((a, b)) = &self.marks {
            a.visual.SetSize(v2(r.w, r.h))?;
            b.visual.SetSize(v2(r.w, r.h))?;
        }
        self.glass.move_to(smooth_compose::Shape { rect: r, radius: corner * scale }, None)
    }
    /// `live` is glass that shows what is behind the window; otherwise it is opaque.
    fn dress(&mut self, t: &Tokens, live: bool) -> Result<()> {
        let live = live && t.contrast.is_none();
        if self.looks == Some((*t, live)) {
            return Ok(());
        }
        let back = if live { Backdrop::Live } else { Backdrop::Solid };
        let style = GlassStyle::new(&self.gfx, back, self.scale, (self.shade * if t.palette.dark { 0.9 } else { 0.5 }, t.round(1.0)), (0.0, 1.0))?;
        self.glass.style(&style, &t.palette)?;
        if let Some((_, g, _)) = &self.popup {
            g.style(&style, &t.palette)?;
        }
        self.style = Some(style);
        // Colours are part of these, so they are made anew.
        if let Some((a, b)) = self.marks.take() {
            self.top.Children()?.Remove(&a.visual)?;
            self.top.Children()?.Remove(&b.visual)?;
        }
        let area = (self.size.0 * self.scale, self.size.1 * self.scale);
        let (col, line) = t.glow();
        let marks = (Frame::new(&self.gfx, area, line * self.scale, col)?, Frame::new(&self.gfx, area, 2.0 * self.scale, t.ring())?);
        self.top.Children()?.InsertAtTop(&marks.0.visual)?;
        self.top.Children()?.InsertAtTop(&marks.1.visual)?;
        self.marks = Some(marks);
        for (_, s) in self.strips.drain() {
            s.clip.Parent()?.Children()?.Remove(&s.clip)?;
            s.bar.visual.Parent()?.Children()?.Remove(&s.bar.visual)?;
        }
        self.looks = Some((*t, live));
        Ok(())
    }

    /// Paint a view and everything that belongs to it.
    pub fn paint<A>(&mut self, t: &Tokens, live: bool, st: &mut State, now: u64, view: &mut dyn FnMut(&mut Ui<A>)) -> Result<Record<A>> {
        self.dress(t, live)?;
        let (w, h) = self.size;
        let k = self.scale;
        let picture = &self.sheet.picture;
        let rec = loop_passes(st, |st| {
            let mut rec = None;
            picture.paint(w, h, k, |p| rec = Some(run(p, t, st, now, Pass::Main, view)))?;
            Ok(rec.unwrap_or_default())
        })?;
        self.open(t, &rec)?;
        for s in &rec.strips {
            self.strip(t, s, st, &mut |p| drop(run(p, t, st, now, Pass::Strip(*s), view)))?;
        }
        let gone: Vec<Id> = self.strips.keys().filter(|id| rec.strip(**id).is_none()).copied().collect();
        for s in gone.iter().filter_map(|id| self.strips.remove(id)) {
            leave(&s.clip)?;
            leave(&s.bar.visual)?;
        }
        if let (Some(p), Some((_, _, sheet))) = (&rec.popup, &self.popup) {
            sheet.picture.visual.SetOffset(v3((p.area.x * k).round(), (p.area.y * k).round()))?;
            sheet.picture.paint(p.area.w, p.area.h, k, |x| drop(run(x, t, st, now, Pass::Popup, view)))?;
        }
        self.movers(t, &rec.movers)?;
        self.look(t, st, &rec)?;
        Ok(rec)
    }

    fn open<A>(&mut self, t: &Tokens, rec: &Record<A>) -> Result<()> {
        let k = self.scale;
        if self.popup.as_ref().map(|p| p.0) != rec.popup.as_ref().map(|p| p.id) {
            if let Some((_, g, _)) = self.popup.take() {
                self.strips.retain(|_, s| s.fades.is_none_or(|f| !f.0.popup));
                self.movers.retain(|_, m| !m.was.popup);
                g.pop_out(t.time(Move::Press))?;
                self.old.push(g);
            }
            if let (Some(p), Some(style)) = (&rec.popup, &self.style) {
                let g = Glass::new(&self.gfx, (self.size.0 * k, self.size.1 * k))?;
                g.over()?;
                g.style(style, &t.palette)?;
                let sheet = Sheet::new(&self.gfx)?;
                g.content.Children()?.InsertAtTop(&sheet.root)?;
                self.root.Children()?.InsertBelow(&g.root, &self.top)?;
                let r = p.area.scale(k);
                g.move_to(smooth_compose::Shape { rect: r, radius: t.corner(Corner::Popup) * k }, None)?;
                g.pop_in((r.x, r.y), t.time(Move::Popup))?;
                self.popup = Some((p.id, g, sheet));
            }
        } else if let (Some(p), Some((_, g, _))) = (&rec.popup, &self.popup) {
            g.move_to(smooth_compose::Shape { rect: p.area.scale(k), radius: t.corner(Corner::Popup) * k }, t.spring(Move::Popup))?;
        }
        Ok(())
    }

    fn strip(&mut self, t: &Tokens, s: &Strip, st: &State, draw: &mut dyn FnMut(&mut smooth_compose::Painter)) -> Result<()> {
        let k = self.scale;
        let c = &self.gfx.compositor;
        if !self.strips.contains_key(&s.id) {
            let (clip, scroller, layer) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?, self.gfx.layer()?);
            clip.SetClip(&c.CreateInsetClip()?)?;
            clip.Children()?.InsertAtTop(&scroller)?;
            scroller.Children()?.InsertAtTop(&layer.visual)?;
            let bar = Frame::new(&self.gfx, (self.size.0 * k, self.size.1 * k), 0.0, t.ink(Ink::Faint))?;
            let home = match (&self.popup, s.popup) {
                (Some((_, _, sheet)), true) => sheet,
                _ => &self.sheet,
            };
            home.strips.Children()?.InsertAtTop(&clip)?;
            home.over.Children()?.InsertAtTop(&bar.visual)?;
            let at = st.scroll(s.id);
            glide(&scroller, 0.0, -(at * k).round(), None)?;
            self.strips.insert(s.id, StripView { clip, scroller, layer, bar, at, fades: None });
        }
        let v = self.strips.get_mut(&s.id).expect("it was just put there");
        v.clip.SetOffset(v3((s.view.x * k).round(), (s.view.y * k).round()))?;
        v.clip.SetSize(v2(s.view.w * k, s.view.h * k))?;
        v.bar.visual.SetSize(v2(self.size.0 * k, self.size.1 * k))?;
        v.layer.paint(s.view.w, (s.to - s.from).max(1.0), k, draw)?;
        v.layer.visual.SetOffset(v3(0.0, (s.from * k).round()))?;
        if v.fades != Some((*s, k)) {
            soft_edges(&self.gfx, &v.layer, &v.scroller.cast()?, (s.from * k).round(), s.view.h * k, s.total * k, SOFT * k)?;
            v.fades = Some((*s, k));
        }
        Ok(())
    }

    fn movers(&mut self, t: &Tokens, wanted: &[Mover]) -> Result<()> {
        let k = self.scale;
        let gone: Vec<Id> = self.movers.iter().filter(|(id, v)| !wanted.iter().any(|m| m.id == **id && same_kind(m, &v.was))).map(|m| *m.0).collect();
        for v in gone.iter().filter_map(|id| self.movers.remove(id)) {
            leave(&v.visual)?;
        }
        for m in wanted {
            let r = m.area.scale(k);
            if let Some(v) = self.movers.get_mut(&m.id) {
                match &mut v.moving {
                    Moving::Slab(f, col) => {
                        f.visual.SetSize(v2(self.size.0 * k, self.size.1 * k))?;
                        if *col != m.color {
                            f.color(&self.gfx, m.color)?;
                            *col = m.color;
                        }
                        f.go(r, radius(m) * k, t.spring(Move::Glide), Duration::ZERO)?;
                    }
                    // Placing it starts the blink over, which is only right if it moved.
                    Moving::Caret(c) if v.was.area != m.area => c.place(r)?,
                    Moving::Caret(_) => {}
                    Moving::Busy(_) => {}
                }
                v.was = *m;
                continue;
            }
            let c = &self.gfx.compositor;
            let moving = match m.shape {
                Shape::Slab { .. } => {
                    let f = Frame::new(&self.gfx, (self.size.0 * k, self.size.1 * k), 0.0, m.color)?;
                    f.go(r, radius(m) * k, None, Duration::ZERO)?;
                    Moving::Slab(f, m.color)
                }
                Shape::Caret => {
                    let c = Caret::new(&self.gfx, m.color)?;
                    c.place(r)?;
                    Moving::Caret(c)
                }
                Shape::Busy => {
                    let track = c.CreateContainerVisual()?;
                    track.SetOffset(v3(r.x, r.y))?;
                    track.SetSize(v2(r.w, r.h))?;
                    let round = c.CreateRoundedRectangleGeometry()?;
                    round.SetSize(v2(r.w, r.h))?;
                    round.SetCornerRadius(v2(r.h / 2.0, r.h / 2.0))?;
                    track.SetClip(&c.CreateGeometricClipWithGeometry(&round)?)?;
                    let run = Frame::new(&self.gfx, (r.w * 0.3, r.h), 0.0, m.color)?;
                    run.go(rect(0.0, 0.0, r.w * 0.3, r.h), r.h / 2.0, None, Duration::ZERO)?;
                    track.Children()?.InsertAtTop(&run.visual)?;
                    forever(&run.visual, h!("Offset.X"), -r.w * 0.3, r.w, Duration::from_millis(1500), false)?;
                    Moving::Busy(track.cast()?)
                }
                Shape::BusyRing(width) => {
                    let l = self.gfx.layer()?;
                    l.paint(m.area.w, m.area.h, k, |p| p.arc(m.area.w / 2.0, m.area.h / 2.0, (m.area.w - width) / 2.0, width, 0.0, 0.3, m.color))?;
                    l.visual.SetOffset(v3(r.x, r.y))?;
                    l.visual.SetCenterPoint(v3(r.w / 2.0, r.h / 2.0))?;
                    if !t.motion.reduced {
                        forever(&l.visual, h!("RotationAngleInDegrees"), 0.0, 360.0, Duration::from_millis(1100), true)?;
                    }
                    Moving::Busy(l.visual.cast()?)
                }
            };
            let visual: Visual = match &moving {
                Moving::Slab(f, _) => f.visual.cast()?,
                Moving::Caret(c) => c.visual.cast()?,
                Moving::Busy(v) => v.clone(),
            };
            let home = match (&self.popup, m.popup) {
                (Some((_, _, sheet)), true) => sheet,
                _ => &self.sheet,
            };
            let place = if matches!(m.shape, Shape::Slab { under: true, .. }) { &home.under } else { &home.over };
            place.Children()?.InsertAtTop(&visual)?;
            self.movers.insert(m.id, MoverView { moving, visual, was: *m });
        }
        Ok(())
    }

    /// Light, ring and scrolling follow the state. Paints nothing.
    pub fn look<A>(&mut self, t: &Tokens, st: &State, rec: &Record<A>) -> Result<()> {
        let k = self.scale;
        for s in &rec.strips {
            let Some(v) = self.strips.get_mut(&s.id) else { continue };
            let y = st.scroll(s.id);
            if v.at != y {
                // On a long way only empty glass would pass by.
                let near = (v.at - y).abs() < s.view.h * 0.5;
                glide(&v.scroller, 0.0, -(y * k).round(), t.spring(Move::Scroll).filter(|_| near))?;
                v.at = y;
            }
            match s.thumb(y) {
                Some(r) => v.bar.go(r.scale(k), 2.0 * k, t.spring(Move::Scroll), t.time(Move::Glide))?,
                None => v.bar.hide(Duration::ZERO)?,
            }
        }
        let m = st.marks(rec, t);
        if let Some((glow, ring)) = &self.marks {
            for (f, at) in [(glow, m.glow), (ring, m.ring)] {
                match at {
                    // The light does not travel between places far apart; it would sweep over all that is between them.
                    Some((r, q)) => {
                        let r = r.scale(k);
                        let near = f.at().is_some_and(|a| (a.cx() - r.cx()).abs() < a.w.max(r.w) * 1.2 && (a.cy() - r.cy()).abs() < a.h.max(r.h) * 1.6);
                        f.go(r, q * k, t.spring(Move::Glide).filter(|_| near), t.time(Move::Glide))?
                    }
                    None => f.hide(t.time(Move::Glide))?,
                }
            }
            glow.squeeze(if m.pressed { 2.0 * k } else { 0.0 }, t.spring(Move::Press))?;
        }
        Ok(())
    }

    /// Finish what faded out. Returns when to call again.
    pub fn tick(&mut self, now: Instant) -> Result<Option<Instant>> {
        let mut next: Option<Instant> = None;
        let mut kept = vec![];
        for g in std::mem::take(&mut self.old) {
            match g.tick(now)? {
                Some(at) => {
                    next = Some(next.map_or(at, |n| n.min(at)));
                    kept.push(g);
                }
                None => leave(&g.root)?,
            }
        }
        self.old = kept;
        Ok(next)
    }
    /// The graphics device was lost and is back: everything has to be painted again.
    pub fn stale(&self) -> bool {
        self.sheet.picture.stale()
    }
    /// Forget what was painted in colours or on a device that are no more.
    pub fn reset(&mut self) {
        self.looks = None;
    }
}

fn radius(m: &Mover) -> f32 {
    match m.shape {
        Shape::Slab { radius, .. } => radius,
        _ => 0.0,
    }
}
/// Whether the visual of one will do for the other.
fn same_kind(a: &Mover, b: &Mover) -> bool {
    let still = a.popup == b.popup;
    still
        && match (a.shape, b.shape) {
            (Shape::Slab { under: x, .. }, Shape::Slab { under: y, .. }) => x == y,
            (Shape::Caret, Shape::Caret) => a.color == b.color,
            _ => a == b,
        }
}
fn leave(v: &impl Interface) -> Result<()> {
    let v: Visual = v.cast()?;
    match v.Parent() {
        Ok(p) => p.Children()?.Remove(&v),
        Err(_) => Ok(()),
    }
}
fn forever(v: &impl Interface, name: &HSTRING, from: f32, to: f32, time: Duration, even: bool) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, from)?;
    if even {
        a.InsertKeyFrameWithEasingFunction(1.0, to, &c.CreateLinearEasingFunction()?)?;
    } else {
        a.InsertKeyFrameWithEasingFunction(1.0, to, &c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?)?;
    }
    a.SetDuration(span(time))?;
    a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    v.StartAnimation(name, &a)
}
