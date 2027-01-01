//! What is drawn during a drag and when a window arrives, as a tree of the compositor without the window it is shown in. The place of
//! the one in hand is the only strong thing in it. The others are there to be found when one looks for them.
use crate::engine::Id;
use crate::geom::Rect;
use crate::scene::{Arrival, On, Role};
use mantel_kit::compose::glass::{fade, go, span, ui_color, zoom};
use mantel_kit::compose::{Align, Bitmap, Gfx, Layer, Painter, TextStyle};
use mantel_kit::motion::Spring;
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect as frect, Rect as FRect};
use mantel_kit::{corners, Move, Tokens};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// From its first moment to its last, a window that arrives.
pub const ARRIVAL: Duration = Duration::from_millis(460);
/// The largest icon there is here, before scaling.
pub const ICON: f32 = 56.0;
/// Around the pill, for its shadow and for growing a little.
pub const MARGIN: f32 = 12.0;

/// Before scaling, as all numbers of a skin.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Paint {
    /// From top to bottom.
    fill: (Color, Color),
    line: Color,
    width: f32,
}
/// How it all looks. Whoever drags wants to see what lies below, so there are only tints and no blur.
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    hand: Paint,
    moves: Paint,
    stays: Paint,
    hint: Paint,
    /// What an icon lies on.
    plate: Paint,
    /// The pill, cold and hot, with its word.
    out: [(Paint, Color); 2],
    word: (f32, u16),
    shadow: bool,
    corner: f32,
    /// Of its side.
    plate_corner: f32,
    glide: Option<Spring>,
    /// Without a swing, which would reach into the windows beside it.
    arrive: Option<Spring>,
    pub time: Duration,
}
impl Skin {
    /// `glass`: "Transparency effects" is on.
    pub fn new(t: &Tokens, glass: bool) -> Skin {
        let (p, one) = (t.palette, |c: Color| (c, c));
        let (dark, a) = (p.dark, p.accent);
        let none = one(a.alpha(0.0));
        let skin = Skin {
            hand: Paint { fill: none, line: a, width: 3.0 },
            moves: Paint { fill: none, line: a, width: 2.0 },
            stays: Paint { fill: none, line: a, width: 1.0 },
            hint: Paint { fill: none, line: a, width: 1.0 },
            plate: Paint { fill: one(p.solid), line: p.line, width: 1.0 },
            out: [(Paint { fill: one(p.solid), line: p.line, width: 1.0 }, p.text), (Paint { fill: one(a), line: a, width: 1.0 }, p.on_accent)],
            word: t.font(mantel_kit::Type::Heading),
            shadow: true,
            // As round as the windows that will lie there.
            corner: corners::shape(t.corners).1,
            plate_corner: t.round(0.25),
            glide: t.spring(Move::Glide),
            arrive: t.spring(Move::Glide).map(|s| Spring::new(s.omega * 1.15, 1.0)),
            time: t.time(Move::Popup),
        };
        if let Some(c) = t.contrast {
            let line = |color, width| Paint { fill: one(c.window), line: color, width };
            return Skin {
                hand: Paint { fill: one(c.highlight.alpha(0.4)), line: c.highlight, width: 5.0 },
                moves: Paint { fill: one(c.window.alpha(0.6)), ..line(c.text, 2.0) },
                stays: Paint { fill: one(c.window.alpha(0.0)), ..line(c.text, 1.0) },
                hint: Paint { fill: one(c.highlight.alpha(0.15)), ..line(c.highlight, 1.0) },
                plate: line(c.text, 1.0),
                out: [(line(c.text, 2.0), c.text), (Paint { fill: one(c.highlight), ..line(c.text, 2.0) }, c.on_highlight)],
                shadow: false,
                ..skin
            };
        }
        let more: f32 = if glass { 0.0 } else { 0.2 };
        let light = a.mix(Color::WHITE, if dark { 0.12 } else { 0.25 });
        // Of the same family, but quiet: it hides enough of what lies there now for the outline to be read.
        let veil = p.solid.mix(a, if dark { 0.3 } else { 0.2 });
        Skin {
            hand: Paint {
                fill: if dark { (light.alpha((0.68 + more).min(1.0)), a.alpha(0.58 + more)) } else { (light.alpha((0.8 + more).min(0.95)), light.alpha((0.7 + more).min(0.9))) },
                line: a.mix(Color::WHITE, if dark { 0.15 } else { 0.0 }),
                width: 3.0,
            },
            moves: Paint { fill: one(veil.alpha(0.5 + more)), line: a.alpha(0.75), width: 1.5 },
            stays: Paint { fill: none, line: a.alpha(0.35), width: 1.0 },
            hint: Paint { fill: one(a.alpha(0.16 + more / 2.0)), line: a.alpha(0.4), width: 1.0 },
            plate: Paint { fill: one(p.solid.alpha(if glass { 0.9 } else { 1.0 })), ..skin.plate },
            ..skin
        }
    }
    fn of(&self, w: What) -> &Paint {
        match w {
            What::Spot(Role::Hand) => &self.hand,
            What::Spot(Role::Moves) => &self.moves,
            What::Spot(Role::Stays) => &self.stays,
            What::Hint => &self.hint,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Spot(Role),
    Hint,
}
impl What {
    /// The plate and the icon on it, before scaling. What stays is a line and nothing else.
    fn badge(self) -> Option<(f32, f32)> {
        match self {
            What::Spot(Role::Hand) => Some((96.0, ICON)),
            What::Spot(Role::Moves) => Some((56.0, 32.0)),
            _ => None,
        }
    }
    fn hand(self) -> bool {
        self == What::Spot(Role::Hand)
    }
}

/// How large an icon is drawn. A small one is not blown up.
fn drawn(icon: &Bitmap, room: f32) -> f32 {
    room.min(icon.w.max(icon.h) as f32 * 1.5)
}
fn cover(p: &Painter, r: FRect, corner: f32, paint: &Paint, k: f32) {
    p.fill_gradient(r, corner, &[(0.0, paint.fill.0), (1.0, paint.fill.1)], false);
    p.stroke(r, corner, (paint.width * k).round().max(1.0), paint.line);
}

/// One shape: a line, a fill, and maybe an icon in its middle.
struct Piece {
    what: What,
    /// The window it stands for, 0 if nobody knows.
    id: Id,
    at: FRect,
    visual: ContainerVisual,
    geo: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    badge: Layer,
    icon: Option<Rc<Bitmap>>,
    /// The one in hand will float over its middle. Two icons in one place would only confuse.
    covered: bool,
    /// How large its plate is just now, in pixels.
    plate: f32,
    /// It fades, and is over then.
    gone: Option<Instant>,
}
const EDGES: [&HSTRING; 4] = [h!("Offset.X"), h!("Offset.Y"), h!("Size.X"), h!("Size.Y")];
impl Piece {
    fn new(gfx: &Rc<Gfx>, size: (f32, f32), what: What, id: Id, at: FRect) -> Result<Piece> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        let lines = c.CreateShapeVisual()?;
        lines.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        lines.Shapes()?.Append(&shape)?;
        let badge = gfx.layer()?;
        badge.visual.SetOpacity(0.0)?;
        visual.Children()?.InsertAtTop(&lines)?;
        visual.Children()?.InsertAtTop(&badge.visual)?;
        Ok(Piece { what, id, at, visual, geo, shape, badge, icon: None, covered: false, plate: 0.0, gone: None })
    }
    fn paint(&self, gfx: &Gfx, s: &Skin, k: f32) -> Result<()> {
        let (c, p) = (&gfx.compositor, s.of(self.what));
        let fill = c.CreateLinearGradientBrush()?;
        fill.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        fill.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        for (at, col) in [(0.0, p.fill.0), (1.0, p.fill.1)] {
            fill.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
        }
        self.shape.SetFillBrush(&fill)?;
        self.shape.SetStrokeBrush(&c.CreateColorBrushWithColor(ui_color(p.line))?)?;
        self.shape.SetStrokeThickness(self.line(s, k))
    }
    /// Whole pixels, or it would be blurred.
    fn line(&self, s: &Skin, k: f32) -> f32 {
        (s.of(self.what).width * k).round().max(1.0)
    }
    /// The line lies inside, so that two neighbours never touch.
    fn edges(&self, r: FRect, s: &Skin, k: f32) -> [f32; 4] {
        let i = self.line(s, k) / 2.0;
        let r = r.inset(i, i);
        [r.x, r.y, r.w, r.h]
    }
    /// From where it is, or from `from`.
    fn go(&mut self, from: Option<FRect>, to: FRect, on: Option<Spring>, s: &Skin, k: f32) -> Result<()> {
        let q = (s.corner * k - self.line(s, k) / 2.0).max(0.0).min(to.w / 2.0).min(to.h / 2.0);
        self.geo.SetCornerRadius(Vector2 { X: q, Y: q })?;
        let (start, end) = (from.map(|f| self.edges(f, s, k)), self.edges(to, s, k));
        for (i, n) in EDGES.iter().enumerate() {
            go(&self.geo, n, start.map(|f| f[i]), end[i], on, Duration::ZERO)?;
        }
        self.at = to;
        self.dress(s, k)
    }
    /// The icon on its plate, if there is one and room for it. Without one there is no empty plate either.
    fn dress(&mut self, s: &Skin, k: f32) -> Result<()> {
        let was = self.plate;
        let (Some((plate, icon)), Some(b)) = (self.what.badge().filter(|_| !self.covered), &self.icon) else {
            self.plate = 0.0;
            return if was > 0.0 { fade(&self.badge.visual, None, 0.0, s.time, Duration::ZERO) } else { Ok(()) };
        };
        let side = (plate * k).min(self.at.w.min(self.at.h) * 0.5).round().max(1.0);
        if side == was {
            return Ok(());
        }
        self.plate = side;
        self.badge.paint(side, side, 1.0, |p| {
            cover(p, p.area(), side * s.plate_corner, &s.plate, k);
            let r = drawn(b, side * icon / plate).round();
            p.image_fit(b, frect(((side - r) / 2.0).round(), ((side - r) / 2.0).round(), r, r), 1.0);
        })?;
        // In the middle of the shape wherever that is just now, as the icon is mostly found while it is on its way.
        let e = format!("Vector3(Round(g.Offset.X + g.Size.X / 2 - {0}), Round(g.Offset.Y + g.Size.Y / 2 - {0}), 0)", side / 2.0);
        let e = self.geo.Compositor()?.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        e.SetReferenceParameter(h!("g"), &self.geo)?;
        self.badge.visual.StartAnimation(h!("Offset"), &e)?;
        if was == 0.0 {
            fade(&self.badge.visual, Some(0.0), 1.0, s.time, Duration::ZERO)?;
        }
        Ok(())
    }
    /// It is found after the shape has been shown.
    fn give(&mut self, b: Rc<Bitmap>, s: &Skin, k: f32) -> Result<()> {
        self.icon = Some(b);
        self.dress(s, k)
    }
}

/// Everything on one screen. Its origin is that of the work area.
pub struct Stage {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    /// Hints, the others, and on top the one in hand, which may lie over them when it floats.
    floors: [ContainerVisual; 3],
    skin: Skin,
    work: Rect,
    scale: f32,
    pieces: Vec<Piece>,
}
impl Stage {
    pub fn new(gfx: &Rc<Gfx>, skin: Skin, work: Rect, scale: f32) -> Result<Stage> {
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: work.w as f32, Y: work.h as f32 })?;
        let floors = [c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?];
        for f in &floors {
            root.Children()?.InsertAtTop(f)?;
        }
        Ok(Stage { gfx: gfx.clone(), root, floors, skin, work, scale, pieces: vec![] })
    }
    fn here(&self, r: Rect) -> FRect {
        frect((r.x - self.work.x) as f32, (r.y - self.work.y) as f32, r.w as f32, r.h as f32)
    }
    fn floor(&self, w: What) -> &ContainerVisual {
        &self.floors[if w == What::Hint { 0 } else { 1 + usize::from(w.hand()) }]
    }
    /// None: all of it fades. `now`: where a window is at this moment, so that one sees which of them goes where.
    pub fn set(&mut self, on: Option<&On>, now: &dyn Fn(Id) -> Option<Rect>) -> Result<()> {
        let (s, k, time) = (self.skin, self.scale, Instant::now());
        self.pieces.retain(|p| {
            let over = p.gone.is_some_and(|t| t <= time);
            if over {
                let _ = p.visual.Parent().and_then(|f| f.Children()).and_then(|c| c.Remove(&p.visual));
            }
            !over
        });
        let spots = on.iter().flat_map(|o| &o.spots).map(|s| (What::Spot(s.role), s.id, s.place));
        // Between two hints there is a small gap, so that one can count them.
        let hints = on.iter().flat_map(|o| &o.hints).map(|r| (What::Hint, 0, r.inset((3.0 * k).round() as i32)));
        let mut kept = vec![false; self.pieces.len()];
        for (what, id, place) in spots.chain(hints) {
            let r = self.here(place);
            let same = |p: &Piece| (p.what == What::Hint, p.what.hand(), p.id) == (what == What::Hint, what.hand(), id) && (what != What::Hint || p.at == r);
            if let Some(i) = (0..self.pieces.len()).find(|i| !kept[*i] && same(&self.pieces[*i])) {
                kept[i] = true;
                let p = &mut self.pieces[i];
                if p.gone.take().is_some() {
                    fade(&p.visual, None, 1.0, s.time, Duration::ZERO)?;
                }
                if p.what != what {
                    p.what = what;
                    p.paint(&self.gfx, &s, k)?;
                    p.go(None, r, s.glide, &s, k)?;
                } else if p.at != r {
                    p.go(None, r, s.glide, &s, k)?;
                }
                continue;
            }
            let from = match what {
                // It opens up a little.
                What::Spot(Role::Hand) => r.inset(r.w * 0.03, r.h * 0.03),
                What::Spot(Role::Moves) => now(id).filter(|p| self.work.has(p.centre())).map_or(r, |p| self.here(p)),
                _ => r,
            };
            let mut p = Piece::new(&self.gfx, (self.work.w as f32, self.work.h as f32), what, id, r)?;
            p.paint(&self.gfx, &s, k)?;
            p.go(Some(from), r, s.glide, &s, k)?;
            self.floor(what).Children()?.InsertAtTop(&p.visual)?;
            fade(&p.visual, Some(0.0), 1.0, s.time, Duration::ZERO)?;
            self.pieces.push(p);
            kept.push(true);
        }
        let hand = self.pieces.iter().zip(&kept).find(|(p, kept)| **kept && p.what.hand()).map(|(p, _)| p.at);
        for (p, _) in self.pieces.iter_mut().zip(&kept).filter(|(p, kept)| **kept && !p.what.hand()) {
            let far = p.what.badge().map_or(0.0, |b| b.0 * k / 2.0);
            let covered = hand.is_some_and(|h| h.inset(-far, -far).contains(p.at.cx(), p.at.cy()));
            if std::mem::replace(&mut p.covered, covered) != covered {
                p.dress(&s, k)?;
            }
        }
        for (p, _) in self.pieces.iter_mut().zip(kept).filter(|(p, kept)| !kept && p.gone.is_none()) {
            p.gone = Some(time + s.time);
            fade(&p.visual, None, 0.0, s.time, Duration::ZERO)?;
        }
        Ok(())
    }
    /// Glides from where a window was opened to its place, and fades there. Nothing at all without animations.
    pub fn arrive(&mut self, a: &Arrival) -> Result<()> {
        let (s, k, what) = (self.skin, self.scale, What::Spot(Role::Hand));
        if s.arrive.is_none() {
            return Ok(());
        }
        let (from, to) = (self.here(a.from), self.here(a.to));
        let mut p = Piece::new(&self.gfx, (self.work.w as f32, self.work.h as f32), what, a.id, to)?;
        p.paint(&self.gfx, &s, k)?;
        p.go(Some(from), to, s.arrive, &s, k)?;
        let c = &self.gfx.compositor;
        let o = c.CreateScalarKeyFrameAnimation()?;
        for (at, v) in [(0.0, 0.0), (0.1, 1.0), (0.55, 1.0), (1.0, 0.0)] {
            o.InsertKeyFrameWithEasingFunction(at, v, &c.CreateLinearEasingFunction()?)?;
        }
        o.SetDuration(span(ARRIVAL))?;
        p.visual.StartAnimation(h!("Opacity"), &o)?;
        self.floor(what).Children()?.InsertAtTop(&p.visual)?;
        self.pieces.push(p);
        Ok(())
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// The windows without an icon, that of the one in hand first. What stays now may move with the next step of the pointer.
    pub fn wants(&self) -> Vec<Id> {
        let mut all: Vec<_> = self.pieces.iter().filter(|p| p.id != 0 && p.gone.is_none() && p.icon.is_none()).collect();
        all.sort_by_key(|p| (!p.what.hand(), p.what.badge().is_none()));
        all.into_iter().map(|p| p.id).collect()
    }
    pub fn icon(&mut self, id: Id, b: &Rc<Bitmap>) -> Result<()> {
        let (s, k) = (self.skin, self.scale);
        self.pieces.iter_mut().filter(|p| p.id == id && p.icon.is_none()).try_for_each(|p| p.give(b.clone(), &s, k))
    }
}

/// Where an arranged window is dropped so that it floats. Its origin is `MARGIN` outside of it.
pub struct Pill {
    pub root: ContainerVisual,
    hot: Layer,
    _cold: Layer,
    is_hot: bool,
    time: Duration,
}
impl Pill {
    /// `size` in pixels.
    pub fn new(gfx: &Rc<Gfx>, s: &Skin, size: (f32, f32), k: f32) -> Result<Pill> {
        let root = gfx.compositor.CreateContainerVisual()?;
        let m = (MARGIN * k).round();
        let (w, h) = (size.0 + 2.0 * m, size.1 + 2.0 * m);
        root.SetSize(Vector2 { X: w, Y: h })?;
        root.SetCenterPoint(Vector3 { X: w / 2.0, Y: h / 2.0, Z: 0.0 })?;
        let (cold, hot) = (gfx.layer()?, gfx.layer()?);
        for (l, (paint, ink)) in [&cold, &hot].into_iter().zip(&s.out) {
            l.paint(w, h, 1.0, |p| {
                let r = frect(m, m, size.0, size.1);
                if s.shadow {
                    let step = m / 8.0;
                    for i in 1..8 {
                        let i = i as f32 * step;
                        p.fill(r.inset(-i, -i).offset(0.0, step), size.1, Color::BLACK.alpha(0.03));
                    }
                }
                cover(p, r, size.1 / 2.0, paint, k);
                let (size, weight) = (s.word.0 * k, s.word.1);
                p.text("Float", r, TextStyle { size, weight, align: Align::Center, color: *ink, wrap: false });
            })?;
            root.Children()?.InsertAtTop(&l.visual)?;
        }
        hot.visual.SetOpacity(0.0)?;
        fade(&root, Some(0.0), 1.0, s.time, Duration::ZERO)?;
        Ok(Pill { root, hot, _cold: cold, is_hot: false, time: s.time })
    }
    pub fn hot(&mut self, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.is_hot, on) == on {
            return Ok(());
        }
        fade(&self.hot.visual, None, if on { 1.0 } else { 0.0 }, self.time, Duration::ZERO)?;
        zoom(&self.root, None, if on { 1.06 } else { 1.0 }, self.time)
    }
    pub fn time(&self) -> Duration {
        self.time
    }
    pub fn show(&self, on: bool) -> Result<()> {
        fade(&self.root, None, if on { 1.0 } else { 0.0 }, self.time, Duration::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::rect;
    use crate::scene::Spot;
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::system::prepare_thread;

    #[test]
    fn the_preview_is_as_round_as_the_windows_will_be() {
        let skin = |corners| Skin::new(&Tokens { corners, ..Tokens::new(true, rgb(0x4c8dff)) }, true);
        assert_eq!([100, 40, 0].map(|c| skin(c).corner), [8.0, 4.0, 0.0]);
    }
    #[test]
    fn stage_keeps_the_shape_of_a_window_through_a_drag() {
        let _drawing = prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let work = rect(100, 40, 1600, 900);
        let mut s = Stage::new(&gfx, Skin::new(&Tokens::new(true, rgb(0x4c8dff)), true), work, 1.0).unwrap();
        let on =
            |spots: &[(Id, i32, Role)], hints: Vec<Rect>| On { work, scale: 1.0, spots: spots.iter().map(|s| Spot { id: s.0, place: rect(s.1, 48, 400, 800), role: s.2 }).collect(), hints, out: None };
        let there = |s: &Stage| s.pieces.iter().filter(|p| p.gone.is_none()).map(|p| (p.what, p.id, p.at.x)).collect::<Vec<_>>();
        use Role::*;
        s.set(Some(&on(&[(1, 108, Stays), (2, 516, Moves), (3, 924, Hand)], vec![])), &|_| None).unwrap();
        assert_eq!(s.wants(), [3, 2, 1], "what matters most is looked for first");
        s.icon(3, &Bitmap::new(32, 32, vec![255; 32 * 32 * 4])).unwrap();
        assert_eq!((s.wants(), s.pieces.len()), (vec![2, 1], 3));
        // They change their parts, and are the same shapes all the same.
        s.set(Some(&on(&[(3, 108, Hand), (1, 516, Moves), (2, 924, Stays)], vec![])), &|_| None).unwrap();
        assert_eq!(there(&s), [(What::Spot(Moves), 1, 416.0), (What::Spot(Stays), 2, 824.0), (What::Spot(Hand), 3, 8.0)]);
        // Over a part where nothing happens there are hints instead, and back again nothing is made anew.
        s.set(Some(&on(&[], vec![rect(108, 48, 200, 800)])), &|_| None).unwrap();
        assert_eq!(there(&s), [(What::Hint, 0, 11.0)]);
        s.set(Some(&on(&[(1, 108, Stays), (3, 516, Hand)], vec![])), &|_| None).unwrap();
        assert_eq!((there(&s).len(), s.pieces.len()), (2, 4));
        s.set(None, &|_| None).unwrap();
        assert!(there(&s).is_empty() && s.wants().is_empty());
        std::thread::sleep(s.skin.time * 2);
        s.set(None, &|_| None).unwrap();
        assert!(s.pieces.is_empty(), "faded ones are given back");
    }
}
