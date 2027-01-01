//! One frozen screen on the compositor: the picture, the dark around what is chosen, the marks, handles and the magnifier. Only what
//! is painted anew costs anything; the dark, the outline and the handles hang on four numbers and are moved by the compositor.
//! It needs no window, so a test or a picture of it needs none either.
use crate::geom::*;
use crate::mark::{in_order, Mark};
use crate::session::Session;
use crate::shots::{Shot, Shots};
use mantel_kit::compose::glass::{drive, fade, ui_color};
use mantel_kit::compose::parts::{Caret, Frame};
use mantel_kit::compose::{Align, Bitmap, Gfx, Layer, Painter, TextStyle};
use mantel_kit::motion::{Animated, Spring};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::{Ink, Move, Tokens};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const DARK: f32 = 0.46;
/// Pixels across the magnifier, an odd number, so that one is in the middle.
const LOUPE: i32 = 17;

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// The chosen area as four numbers, and everything that follows them.
struct Light {
    props: CompositionPropertySet,
    values: RefCell<[Animated; 4]>,
    dark: ContainerVisual,
    outline: ShapeVisual,
    handles: ContainerVisual,
    size: (f32, f32),
    lit: bool,
    held: bool,
    _dot: Layer,
}
const NAMES: [&HSTRING; 4] = [h!("x"), h!("y"), h!("w"), h!("h")];
/// Whether each edge of the area is on this screen.
const HERE: [&HSTRING; 4] = [h!("left"), h!("top"), h!("right"), h!("bottom")];

impl Light {
    fn new(gfx: &Rc<Gfx>, size: (f32, f32), scale: f32, t: &Tokens) -> Result<Light> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        NAMES.iter().chain(&HERE).try_for_each(|n| props.InsertScalar(n, 0.0))?;
        let tie = |o: &CompositionObject, what: &HSTRING, formula: String| -> Result<()> {
            let x = c.CreateExpressionAnimationWithExpression(&HSTRING::from(formula))?;
            x.SetReferenceParameter(h!("a"), &props)?;
            o.StartAnimation(what, &x)
        };
        let (w, h) = size;
        // Whole pixels, also on the way, or a bright seam would show between the parts.
        let (l, t0) = (format!("Clamp(Round(a.x), 0, {w})"), format!("Clamp(Round(a.y), 0, {h})"));
        let (r, b) = (format!("Clamp(Round(a.x + a.w), 0, {w})"), format!("Clamp(Round(a.y + a.h), 0, {h})"));
        let dark = c.CreateContainerVisual()?;
        let black = c.CreateColorBrushWithColor(ui_color(Color::BLACK.alpha(DARK)))?;
        for (x, y, dx, dy) in [
            ("0".into(), "0".into(), format!("{w}"), t0.clone()),
            ("0".into(), b.clone(), format!("{w}"), format!("{h} - {b}")),
            ("0".to_string(), t0.clone(), l.clone(), format!("{b} - {t0}")),
            (r.clone(), t0.clone(), format!("{w} - {r}"), format!("{b} - {t0}")),
        ] {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&black)?;
            tie(&v.cast()?, h!("Offset"), format!("Vector3({x}, {y}, 0)"))?;
            tie(&v.cast()?, h!("Size"), format!("Vector2({dx}, {dy})"))?;
            dark.Children()?.InsertAtTop(&v)?;
        }
        // Around the area and not on it, because the pixels at the edge matter.
        let line = (1.5 * scale).round().max(1.0);
        let outline = c.CreateShapeVisual()?;
        outline.SetSize(v2(w, h))?;
        outline.SetOpacity(0.0)?;
        let geo = c.CreateRectangleGeometry()?;
        // Where the area ends with the screen there is no room outside, and the line goes in, also when a spring goes too far. Edges
        // on another screen stay away; which ones those are only the caller knows.
        let half = line / 2.0;
        let low = |v: &str, here: &str| format!("({here} < 0.5 ? Round({v}) - {line} : Max(Round({v}) - {half}, {half}))");
        let high = |v: &str, here: &str, end: f32| format!("({here} < 0.5 ? Round({v}) + {line} : Min(Round({v}) + {half}, {end} - {half}))");
        let (x, y) = (low("a.x", "a.left"), low("a.y", "a.top"));
        tie(&geo.cast()?, h!("Offset"), format!("Vector2({x}, {y})"))?;
        tie(&geo.cast()?, h!("Size"), format!("Vector2({} - {x}, {} - {y})", high("a.x + a.w", "a.right", w), high("a.y + a.h", "a.bottom", h)))?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        shape.SetStrokeThickness(line)?;
        shape.SetStrokeBrush(&c.CreateColorBrushWithColor(ui_color(t.palette.accent))?)?;
        outline.Shapes()?.Append(&shape)?;

        let handles = c.CreateContainerVisual()?;
        handles.SetOpacity(0.0)?;
        let dot = gfx.layer()?;
        let d = (13.0 * scale).round();
        dot.paint(d, d, 1.0, |p| {
            let m = d / 2.0;
            p.circle(m, m, m, Color::BLACK.alpha(0.28));
            p.circle(m, m, m - 1.0, Color::WHITE);
            p.circle(m, m, m - 1.0 - 2.0 * scale, t.palette.accent);
        })?;
        for g in GRIPS {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(dot.brush())?;
            v.SetSize(v2(d, d))?;
            let at = |from: &str, len: &str, g: i8| format!("Round(a.{from} + a.{len} * {}) - {}", (g + 1) as f32 / 2.0, (d / 2.0).floor());
            tie(&v.cast()?, h!("Offset"), format!("Vector3({}, {}, 0)", at("x", "w", g.0), at("y", "h", g.1)))?;
            handles.Children()?.InsertAtTop(&v)?;
        }
        Ok(Light { props, values: RefCell::new([Animated::new(0.0); 4]), dark, outline, handles, size, lit: false, held: false, _dot: dot })
    }
    fn go(&mut self, gfx: &Gfx, to: Option<Rect>, handles: bool, spring: Option<Spring>, time: Duration) -> Result<()> {
        let was = self.lit;
        self.lit = to.is_some();
        let r = to.unwrap_or_default();
        let now = Instant::now();
        for (n, here) in HERE.iter().zip([r.x >= 0.0, r.y >= 0.0, r.right() <= self.size.0, r.bottom() <= self.size.1]) {
            self.props.InsertScalar(n, here as u8 as f32)?;
        }
        for ((a, v), n) in self.values.borrow_mut().iter_mut().zip([r.x, r.y, r.w, r.h]).zip(NAMES) {
            if a.target() != v || !(a.settled(now) || spring.is_some()) {
                // From nothing it does not grow, it is there.
                drive(&gfx.compositor, &self.props, n, a, v, spring.filter(|_| was && self.lit), now)?;
            }
        }
        if was != self.lit {
            fade(&self.outline, None, self.lit as u8 as f32, Duration::ZERO, Duration::ZERO)?;
        }
        if self.held != handles {
            self.held = handles;
            fade(&self.handles, None, handles as u8 as f32, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

pub struct Scene {
    gfx: Rc<Gfx>,
    pub screen: Screen,
    /// Goes into the window.
    pub root: ContainerVisual,
    _picture: Layer,
    light: Light,
    /// Cuts the marks off at the edge of the area.
    clip: ContainerVisual,
    still: Layer,
    live: Layer,
    frame: Frame,
    caret: Option<(Caret, Color)>,
    loupe: Layer,
    loupe_at: Option<(i32, i32, bool)>,
    /// For the bars.
    pub bars: ContainerVisual,
    /// The marks that were painted last: their revision, the one left out, and their place.
    painted: (u64, Option<usize>, Option<Area>),
}

impl Scene {
    /// The shot is of all of the screen, or of a part of it that is drawn on; around that it is empty.
    pub fn new(gfx: &Rc<Gfx>, shot: &Shot, screen: Screen, t: &Tokens) -> Result<Scene> {
        let (w, h) = (screen.area.w as f32, screen.area.h as f32);
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        root.SetSize(v2(w, h))?;
        let picture = gfx.layer()?;
        let at = shot.screen.area;
        picture.paint(at.w as f32, at.h as f32, 1.0, |p| p.pixels(at.w as u32, at.h as u32, &shot.bgra, (0, 0)))?;
        picture.visual.SetOffset(v3((at.x - screen.area.x) as f32, (at.y - screen.area.y) as f32))?;
        if at != screen.area {
            let ground = c.CreateSpriteVisual()?;
            ground.SetSize(v2(w, h))?;
            // The dark lies over it, so it is a little lighter than it looks.
            ground.SetBrush(&c.CreateColorBrushWithColor(ui_color(rgb(if t.palette.dark { 0x34363f } else { 0xffffff })))?)?;
            root.Children()?.InsertAtTop(&ground)?;
        }
        let light = Light::new(gfx, (w, h), screen.scale, t)?;
        let clip = c.CreateContainerVisual()?;
        clip.SetClip(&c.CreateInsetClip()?)?;
        let (still, live, loupe) = (gfx.layer()?, gfx.layer()?, gfx.layer()?);
        clip.Children()?.InsertAtTop(&still.visual)?;
        clip.Children()?.InsertAtTop(&live.visual)?;
        let frame = Frame::new(gfx, (w, h), (1.5 * screen.scale).max(1.0), t.palette.accent)?;
        let bars = c.CreateContainerVisual()?;
        let kids = root.Children()?;
        for v in [&picture.visual.cast::<Visual>()?, &light.dark.cast()?, &clip.cast()?, &light.outline.cast()?, &frame.visual.cast()?, &light.handles.cast()?, &loupe.visual.cast()?, &bars.cast()?] {
            kids.InsertAtTop(v)?;
        }
        for v in [&still, &live, &loupe] {
            v.visual.SetIsVisible(false)?;
        }
        // The picture looks like the screen did, so the dark is the first thing that is seen of it all.
        fade(&light.dark, Some(0.0), 1.0, if t.motion.reduced { Duration::ZERO } else { Duration::from_millis(140) }, Duration::ZERO)?;
        Ok(Scene { gfx: gfx.clone(), screen, root, _picture: picture, light, clip, still, live, frame, caret: None, loupe, loupe_at: None, bars, painted: (0, None, None) })
    }

    /// A place on this screen, in its own pixels.
    fn here(&self, a: Area) -> Rect {
        a.offset(-self.screen.area.x, -self.screen.area.y).rect()
    }

    /// Show what the session says. Paints only what is different.
    pub fn show(&mut self, s: &Session, t: &Tokens, loupe: bool, copied: bool) -> Result<()> {
        let lit = s.lit();
        // Looking for a window it glides from one to the next; under a hand it follows at once.
        let spring = if s.chosen() || s.busy() { None } else { t.spring(Move::Glide) };
        self.light.go(&self.gfx, lit.map(|a| self.here(a)), s.handles() && !s.busy(), spring, t.time(Move::Glide))?;
        if let Some(a) = lit.filter(|_| s.chosen()) {
            let r = self.here(a);
            self.clip.SetOffset(v3(r.x, r.y))?;
            self.clip.SetSize(v2(r.w, r.h))?;
            self.marks(s, a)?;
        }
        match s.frame().map(|a| self.here(a.grow((3.0 * self.screen.scale) as i32))) {
            Some(r) => self.frame.go(r, 4.0 * self.screen.scale, None, t.time(Move::Glide))?,
            None => self.frame.hide(t.time(Move::Glide))?,
        }
        self.caret(s)?;
        self.magnify(s, t, loupe, copied)
    }

    fn marks(&mut self, s: &Session, lit: Area) -> Result<()> {
        let out = s.live.as_ref().and_then(|l| l.of);
        let all = s.marks();
        let place = all.iter().enumerate().filter(|(i, _)| Some(*i) != out).map(|(_, m)| m.bounds()).reduce(|a, b| a.around(b)).and_then(|a| a.common(self.screen.area));
        if (self.painted.0, self.painted.1) != (s.revision, out) {
            if let Some(a) = place {
                self.still.paint(a.w as f32, a.h as f32, 1.0, |p| {
                    for (i, m, n) in in_order(all) {
                        if Some(i) != out {
                            m.draw(p, (a.x, a.y), n);
                        }
                    }
                })?;
            }
            self.still.visual.SetIsVisible(place.is_some())?;
            self.painted = (s.revision, out, place);
        }
        if let Some(a) = self.painted.2 {
            self.still.visual.SetOffset(v3((a.x - lit.x) as f32, (a.y - lit.y) as f32))?;
        }
        // Larger than needed, so that a line that grows seldom needs a new surface.
        let room = |m: &Mark| {
            let b = m.bounds();
            let up = |v: i32| (v + 127) / 128 * 128;
            area(b.x, b.y, up(b.w), up(b.h)).common(self.screen.area)
        };
        match s.live.as_ref().and_then(|l| Some((&l.mark, room(&l.mark)?))) {
            Some((m, a)) => {
                let n = s.live_number();
                self.live.paint(a.w as f32, a.h as f32, 1.0, |p| m.draw(p, (a.x, a.y), n))?;
                self.live.visual.SetOffset(v3((a.x - lit.x) as f32, (a.y - lit.y) as f32))?;
                self.live.visual.SetIsVisible(true)
            }
            None => self.live.visual.SetIsVisible(false),
        }
    }
    fn caret(&mut self, s: &Session) -> Result<()> {
        let want = s.caret().zip(s.live.as_ref().map(|l| l.mark.color));
        if self.caret.as_ref().map(|c| c.1) != want.map(|w| w.1) {
            if let Some((c, _)) = self.caret.take() {
                self.root.Children()?.Remove(&c.visual)?;
            }
            if let Some((_, col)) = want {
                let c = Caret::new(&self.gfx, col)?;
                self.root.Children()?.InsertBelow(&c.visual, &self.bars)?;
                self.caret = Some((c, col));
            }
        }
        match (&self.caret, want) {
            (Some((c, _)), Some((a, _))) => c.place(self.here(a)),
            _ => Ok(()),
        }
    }
    fn magnify(&mut self, s: &Session, t: &Tokens, on: bool, copied: bool) -> Result<()> {
        let (x, y) = s.pointer;
        let want = (on && s.loupe() && self.screen.area.contains(x, y)).then_some((x, y, copied));
        if self.loupe_at == want {
            return Ok(());
        }
        self.loupe_at = want;
        if want.is_some() {
            let k = self.screen.scale;
            let (w, h) = loupe_size(k);
            self.loupe.paint(w as f32, h as f32, 1.0, |p| loupe(p, &s.shots, (x, y), k, t, copied))?;
            let a = near(x, y, (w, h), self.screen.area, (22.0 * k) as i32);
            let r = self.here(a);
            self.loupe.visual.SetOffset(v3(r.x, r.y))?;
        }
        self.loupe.visual.SetIsVisible(want.is_some())
    }
}

fn zoom_of(scale: f32) -> i32 {
    (7.0 * scale).round() as i32
}
fn loupe_size(scale: f32) -> (i32, i32) {
    let (side, pad) = (LOUPE * zoom_of(scale), (5.0 * scale).round() as i32);
    (side + 2 * pad, side + 2 * pad + (26.0 * scale) as i32)
}
/// The pixels around the pointer, the one under it in a frame, and its colour. The painter has a scale of 1.
fn loupe(p: &Painter, shots: &Shots, at: (i32, i32), scale: f32, t: &Tokens, copied: bool) {
    let z = zoom_of(scale);
    let side = LOUPE * z;
    let pad = (5.0 * scale).round();
    let all = p.area();
    let corner = t.round(14.0 * scale);
    p.fill(all, corner, t.palette.solid);
    p.stroke(all, corner, scale.round().max(1.0), t.palette.text.alpha(0.16));
    let cells: Vec<[u8; 4]> = (0..LOUPE * LOUPE)
        .map(|i| {
            let c = shots.color(at.0 + i % LOUPE - LOUPE / 2, at.1 + i / LOUPE - LOUPE / 2).unwrap_or([24; 3]);
            [c[2], c[1], c[0], 255]
        })
        .collect();
    let bgra = (0..side).flat_map(|y| (0..side).map(move |x| (y / z * LOUPE + x / z) as usize)).flat_map(|i| cells[i]).collect();
    let r = rect(pad, pad, side as f32, side as f32);
    p.image(&Bitmap::new(side as u32, side as u32, bgra), r, (corner - pad).max(0.0), 1.0);
    let m = rect(r.x + (LOUPE / 2 * z) as f32, r.y + (LOUPE / 2 * z) as f32, z as f32, z as f32);
    let line = scale.round().max(1.0);
    p.stroke(m.inset(-2.0 * line, -2.0 * line), 0.0, line, Color::BLACK.alpha(0.55));
    p.stroke(m.inset(-line, -line), 0.0, line, Color::WHITE);
    let foot = rect(r.x, r.bottom(), r.w, all.h - r.bottom());
    let [red, green, blue] = shots.color(at.0, at.1).unwrap_or_default();
    let text = if copied { "Copied".to_string() } else { format!("#{red:02x}{green:02x}{blue:02x}") };
    let (size, weight) = (12.0 * scale, 600);
    let w = p.measure(&text, size, weight).ceil();
    let d = 12.0 * scale;
    let x = foot.cx() - (d + 7.0 * scale + w) / 2.0;
    p.fill(rect(x, foot.cy() - d / 2.0, d, d), t.round(3.5 * scale), Color { r: red as f32 / 255.0, g: green as f32 / 255.0, b: blue as f32 / 255.0, a: 1.0 });
    p.stroke(rect(x, foot.cy() - d / 2.0, d, d), t.round(3.5 * scale), line, t.palette.text.alpha(0.25));
    p.text(&text, rect(x + d + 7.0 * scale, foot.y, w + 2.0, foot.h), TextStyle { size, weight, align: Align::Left, color: t.ink(Ink::Text), wrap: false });
}
