//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::footing::Stop;
use crate::paper::{self, Sheet, Stage};
use crate::state::{Act, Field, State, What};
use crate::ui::Role;
use crate::ui::{draw_sprite, Ctx, Drawn, Out, Pane, Spot, Sprite, Ui};
use crate::views;
use smooth_compose::glass::{fade, go, put, scale, zoom};
use smooth_compose::parts::{glide, push, soft_edges, Caret, Frame, Lens, Marquee, SoftView, Verse, Wave};
use smooth_compose::play;
use smooth_compose::reading::reads_rtl;
use smooth_compose::{Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_core::color::Color;
use smooth_core::config::Edge;
use smooth_core::date::Date;
use smooth_core::start::{Target, Tile, Zone};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Spring};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// What painting needs to know.
pub struct Cx<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub st: &'a State,
    pub motion: Motion,
    pub ctx: Ctx,
    pub scale: f32,
    pub lens: &'a Lens,
}

const TILE: f32 = 480.0;
/// Where strip `i` begins and how high it is. It ends on a whole pixel, or two strips would share one,
/// and what is translucent would show a line there.
fn strip(i: i32, total: f32, k: f32) -> (f32, f32) {
    let tile = tile(k);
    let y = i as f32 * tile;
    // A hair less than whole pixels, as layers round up.
    (y, (tile - 0.01 / k).min(total - y).max(1.0))
}
fn tile(k: f32) -> f32 {
    (TILE * k).round() / k
}
/// How long a list goes on after a finger has pushed it, in seconds: by then it has lost two thirds of its speed.
const PUSHED: f32 = 0.3;
/// How wide the edge is that a list can be dragged by.
const GRIP: f32 = 8.0;

pub fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// One of the clickable places of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chrome(usize),
    /// In what scrolls: which part of it, and the place there; see [`Place::within`].
    Body(usize),
}

/// Leave four units around the icon for the folder's shadow.
const DRAG_SIZE: f32 = views::start::ICON_SIZE + 8.0;

/// One small layer follows the pointer without repainting the grid. Losing capture drops it too.
pub struct DragIcon {
    host: ContainerVisual,
    layer: Layer,
}

impl DragIcon {
    pub fn grouping(&self, on: bool, motion: Motion) {
        let _ = fade(&self.layer.visual, None, if on { 0.0 } else { 0.85 }, motion.content_in(), Duration::ZERO);
    }

    pub fn move_to(&self, x: f32, y: f32, scale: f32) {
        let half = DRAG_SIZE / 2.0;
        let _ = self.layer.visual.SetOffset(Vector3 { X: ((x - half) * scale).round(), Y: ((y - half - 10.0) * scale).round(), Z: 0.0 });
    }
}

impl Drop for DragIcon {
    fn drop(&mut self) {
        let _ = self.host.Children().and_then(|c| c.Remove(&self.layer.visual));
    }
}
impl Place {
    pub fn body(pane: usize, i: usize) -> Place {
        Place::Body(pane << 16 | i)
    }
    /// The scrolled part it is in, and its number there.
    pub fn within(self) -> Option<(usize, usize)> {
        match self {
            Place::Chrome(_) => None,
            Place::Body(n) => Some((n >> 16, n & 0xffff)),
        }
    }
}
/// How many scrolled parts are remembered after they have gone.
const REMEMBERED: usize = 40;

/// A scrolled part. It is painted in strips, and only the ones near the view exist.
struct Body {
    clip: ContainerVisual,
    scroller: ContainerVisual,
    strips: BTreeMap<i32, Layer>,
    page: Option<Hung>,
    /// Only during a drag. The tile and its label travel together in the scroller.
    pins: HashMap<Tile, (Layer, Rect, bool)>,
    hover: Frame,
    ring: Option<Frame>,
    focus: Option<Frame>,
    /// Around that, on a page.
    halo: Option<Frame>,
    caret: Option<Caret>,
    /// The mark that shows how far down the list is.
    thumb: SpriteVisual,
    /// The pointer is at it, so it stays in sight and can be dragged.
    held: bool,
    area: Rect,
    total: f32,
    scroll: f32,
    /// What was brought into the middle last.
    centre: Option<Rect>,
    /// A finger has pushed it: when, from where, how fast, and how it comes to rest.
    pushed: Option<(Instant, f32, f32, Spring)>,
    /// Whose list it is, if it is the list of a day.
    day: Option<Date>,
    /// Read from right to left, so its mark is on the left.
    rtl: bool,
    out: Out,
    id: String,
    /// Which of them it is.
    no: usize,
}

/// The page of a mail in a list.
struct Hung {
    page: ContainerVisual,
    /// In pixels.
    r: Rect,
    /// It hangs in this, out of the tree, and is seen through the other.
    inside: ContainerVisual,
    shown: SoftView,
}
impl Hung {
    fn has_it(&self) -> bool {
        self.page.Parent().is_ok_and(|p| self.inside.cast::<Visual>().is_ok_and(|i| p.cast::<Visual>().is_ok_and(|p| p == i)))
    }
}
/// A visual that goes takes everything in it with it, for good, and the page may be seen again.
impl Drop for Body {
    fn drop(&mut self) {
        self.unhang();
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        // Before what they hang in.
        self.bodies.clear();
    }
}

/// The name of the part that is the list of the day.
pub const DAY: &str = "day";
/// The day whose list a part shows, if it is that list. The sections of a module can have any name.
fn day_of(st: &State, w: &What, id: &str) -> Option<Date> {
    (id == DAY && !matches!(w, What::Module(_) | What::Grown)).then_some(st.day)
}

/// What shows where the pointer is: a light, or a frame in a contrast theme.
fn hover(cx: &Cx, area: (f32, f32)) -> Result<Frame> {
    let pal = &cx.st.pal;
    match pal.edge {
        Some(_) => Frame::new(cx.gfx, area, (2.0 * cx.scale).round(), pal.accent),
        None => Frame::new(cx.gfx, area, 0.0, pal.glow),
    }
}

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, w: &What, pane: Pane, no: usize) -> Result<Body> {
        let Pane { id, area, total } = pane;
        let c = &cx.gfx.compositor;
        let k = cx.scale;
        let a = px(area, k);
        let clip = c.CreateContainerVisual()?;
        clip.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
        clip.SetClip(&c.CreateInsetClip()?)?;
        let scroller = c.CreateContainerVisual()?;
        clip.Children()?.InsertAtTop(&scroller)?;
        let hover = hover(cx, (a.w, total * k))?;
        scroller.Children()?.InsertAtTop(&hover.visual)?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&c.CreateColorBrushWithColor(smooth_compose::glass::ui_color(cx.st.pal.faint))?)?;
        thumb.SetOpacity(0.0)?;
        clip.Children()?.InsertAtTop(&thumb)?;
        host.Children()?.InsertAtTop(&clip)?;
        Ok(Body {
            clip,
            scroller,
            strips: BTreeMap::new(),
            page: None,
            pins: HashMap::new(),
            hover,
            ring: None,
            focus: None,
            halo: None,
            caret: None,
            thumb,
            held: false,
            area,
            total,
            scroll: 0.0,
            centre: None,
            pushed: None,
            day: day_of(cx.st, w, &id),
            rtl: cx.st.rtl,
            out: Out::default(),
            id,
            no,
        })
    }
    fn paint(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        let k = cx.scale;
        let tile = tile(k);
        let last = ((self.total / tile).ceil() as i32 - 1).max(0);
        // All that comes past on the way.
        let (top, end) = self.pushed.filter(|p| p.0.elapsed().as_secs() < 2).map_or((self.scroll, self.scroll), |p| (p.1.min(self.scroll), p.1.max(self.scroll)));
        let from = (((top - tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let to = (((end + self.area.h + tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let kids = self.scroller.Children()?;
        self.strips.retain(|i, l| {
            let keep = (from - !again as i32..=to + !again as i32).contains(i);
            if !keep {
                let _ = kids.Remove(&l.visual);
            }
            keep
        });
        for i in from..=to {
            if self.strips.contains_key(&i) && !again {
                continue;
            }
            let (y, h) = strip(i, self.total, k);
            let fresh = !self.strips.contains_key(&i);
            if fresh {
                self.strips.insert(i, cx.gfx.layer()?);
            }
            let l = &self.strips[&i];
            let (out, no) = (&mut self.out, self.no);
            l.paint(self.area.w, h, k, |p| {
                p.inner(rect(0.0, -y, self.area.w, self.total), |p| {
                    let mut ui = Ui::new(p, cx.st, cx.ctx);
                    ui.pane = no;
                    views::body(&mut ui, w);
                    *out = ui.done();
                })
            })?;
            if fresh {
                let top = (y * k).round();
                l.visual.SetOffset(Vector3 { X: 0.0, Y: top, Z: 0.0 })?;
                if self.limit() > 0.0 {
                    soft_edges(cx.gfx, l, &self.scroller.cast()?, top, self.area.h * k, self.total * k, 26.0 * k)?;
                }
                kids.InsertAtBottom(&l.visual)?;
            }
        }
        self.hang(cx)?;
        if !self.pins.is_empty() || !self.out.pin_cells.is_empty() && cx.st.pin_drag.is_some() {
            self.moving_pins(cx, w)?;
        }
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, (self.area.w * k, self.total * k), (2.0 * k).round(), cx.st.pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.follow(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    kids.Remove(&f.visual)?;
                }
            }
        }
        match (self.out.caret, &self.caret) {
            (Some(r), Some(c)) => c.place(px(r, k))?,
            (Some(r), None) => {
                let c = Caret::new(cx.gfx, cx.st.pal.accent)?;
                kids.InsertAtTop(&c.visual)?;
                c.place(px(r, k))?;
                self.caret = Some(c);
            }
            (None, _) => {
                if let Some(c) = self.caret.take() {
                    kids.Remove(&c.visual)?;
                }
            }
        }
        Ok(())
    }
    /// The page goes below what moves. What is painted has nothing in its place.
    fn hang(&mut self, cx: &Cx) -> Result<()> {
        let k = cx.scale;
        let want = self.out.page.as_ref().and_then(|s| {
            let p = cx.st.paper.as_ref().filter(|p| p.key == s.key && p.stage != Stage::Failed)?;
            Some((p.visual.clone(), px(s.r, k)))
        });
        if want.as_ref().map(|w| &w.0) != self.page.as_ref().map(|p| &p.page) {
            self.unhang();
        }
        let Some((v, r)) = want else { return Ok(()) };
        if self.page.is_none() {
            // The list that was here before may still have it.
            if let Ok(p) = v.Parent() {
                p.Children()?.Remove(&v)?;
            }
            let inside = cx.gfx.compositor.CreateContainerVisual()?;
            inside.Children()?.InsertAtTop(&v)?;
            // White paper that fades into something dark is a dirty band, so it does that quickly there.
            let soft = if cx.st.pal.dark { 8.0 } else { 26.0 };
            let shown = SoftView::new(cx.gfx, &inside, &self.scroller.cast()?, (self.area.w * k, self.area.h * k), self.total * k, soft * k)?;
            self.clip.Children()?.InsertBelow(&shown.visual, &self.scroller)?;
            self.page = Some(Hung { page: v, r: Rect::default(), inside, shown });
        }
        let Some(h) = self.page.as_mut().filter(|h| h.r != r) else { return Ok(()) };
        h.shown.place(&h.page.cast()?, r, (paper::RADIUS * k).min(r.h / 2.0))?;
        h.r = r;
        Ok(())
    }
    fn unhang(&mut self) {
        let Some(h) = self.page.take() else { return };
        let _ = self.clip.Children().and_then(|c| c.Remove(&h.shown.visual));
        // Another list may have it by now.
        if h.has_it() {
            let _ = h.page.StopAnimation(h!("Offset"));
            let _ = h.inside.Children().and_then(|c| c.Remove(&h.page));
        }
    }
    /// What the eye holds on to when a page above or below gets another size: the first row in sight, or the last one before that.
    fn anchor(&self) -> Option<(u64, f32)> {
        let rows = || self.out.spots.iter().filter(|s| s.row != 0).map(|s| (s.row, s.r.y));
        let seen = self.scroll - 1.0..self.scroll + self.area.h;
        rows().find(|r| seen.contains(&r.1)).or_else(|| rows().filter(|r| r.1 < seen.start).last())
    }
    /// Keep in the middle what belongs there. A list that has only just come begins with it.
    fn middle(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let before = std::mem::replace(&mut self.centre, self.out.centre);
        let Some(r) = self.centre.filter(|_| before != self.centre) else { return Ok(()) };
        let to = (r.cy() - self.area.h / 2.0).clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        self.paint(cx, w, false)?;
        let spring = cx.motion.follow().filter(|_| before.is_some()).map(|s| Spring::new(s.omega * 0.6, 1.0));
        glide(&self.scroller, 0.0, -(to * cx.scale).round(), spring)?;
        self.mark(cx.scale, spring)
    }
    fn moving_pins(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let kids = self.scroller.Children()?;
        let mut old = std::mem::take(&mut self.pins);
        if let Some(d) = cx.st.pin_drag.as_ref().filter(|d| d.folder.is_some() == matches!(w, What::StartFolder(_))) {
            for (i, tile) in d.tiles.iter().enumerate() {
                if i == d.from {
                    continue;
                }
                let Some(&cell) = self.out.pin_cells.get(d.position(i)) else { continue };
                if cell.bottom() < self.scroll - cell.h || cell.y > self.scroll + self.area.h + cell.h {
                    continue;
                }
                let r = px(cell, cx.scale);
                let group = d.target == Target::Group(i);
                let previous = old.remove(tile);
                let fresh = previous.is_none();
                let (layer, prev, was_group) = match previous {
                    Some(l) => l,
                    None => {
                        let l = cx.gfx.layer()?;
                        kids.InsertAtTop(&l.visual)?;
                        let start = px(self.out.pin_cells.get(i).copied().unwrap_or(cell), cx.scale);
                        glide(&l.visual, start.x, start.y, None)?;
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
                        (l, start, false)
                    }
                };
                if fresh || was_group != group || layer.stale() || prev.w != r.w || prev.h != r.h {
                    layer.paint(cell.w, cell.h, cx.scale, |p| {
                        let ui = Ui::new(p, cx.st, cx.ctx);
                        views::start::paint_tile(&ui, ui.p.area(), tile, d.preview(i));
                    })?;
                }
                if prev != r {
                    glide(&layer.visual, r.x, r.y, cx.motion.follow())?;
                }
                if group && !was_group {
                    scale(&layer.visual, Some(0.62), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    fade(&layer.visual, Some(0.45), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                }
                self.pins.insert(tile.clone(), (layer, r, group));
            }
        }
        for (layer, ..) in old.into_values() {
            kids.Remove(&layer.visual)?;
        }
        Ok(())
    }

    /// Scroll no further than it takes to see all of `r`.
    fn show(&mut self, cx: &Cx, w: &What, r: Rect) -> Result<()> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        // Clear of the edges, where everything fades. At the top the heading above it comes along.
        const EDGE: f32 = 24.0;
        if r.y < 60.0 {
            self.go(cx, w, 0.0, spring)
        } else if r.y - EDGE < self.scroll {
            self.go(cx, w, r.y - EDGE, spring)
        } else if r.bottom() + EDGE > self.scroll + self.area.h {
            self.go(cx, w, r.bottom() + EDGE - self.area.h, spring)
        } else {
            Ok(())
        }
    }
    /// A place in it as a place on the page.
    fn on_page(&self, r: Rect) -> Rect {
        r.offset(self.area.x, self.area.y - self.scroll)
    }
    fn limit(&self) -> f32 {
        (self.total - self.area.h).max(0.0)
    }
    /// Put the mark on the edge where lines end, as far down as the scrolling has got to.
    fn mark(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        let (y, h) = self.marked();
        let w = if self.held { 6.0 } else { 3.0 };
        self.thumb.SetSize(Vector2 { X: (w * k).round(), Y: h * k })?;
        let x = if self.rtl { 1.0 } else { self.area.w - w - 1.0 };
        glide(&self.thumb, (x * k).round(), y * k, spring)
    }
    /// Where the mark is, and how long.
    fn marked(&self) -> (f32, f32) {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).max(24.0);
        ((self.area.h - h) * self.scroll / self.limit().max(1.0), h)
    }
    /// How far down the mark a point at the edge holds it.
    fn gripped(&self, x: f32, y: f32) -> Option<f32> {
        let ((top, h), down) = (self.marked(), y - self.area.y);
        let on = rect(if self.rtl { self.area.x } else { self.area.right() - GRIP }, self.area.y, GRIP, self.area.h).contains(x, y);
        on.then(|| if (top..=top + h).contains(&down) { down - top } else { h / 2.0 })
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        (self.scroll, self.pushed) = (to, None);
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(to * cx.scale).round(), spring)?;
        self.mark(cx.scale, spring)?;
        self.glimpse(cx)
    }
    /// Go on as fast as a finger has pushed it, slower and slower, and no further than there is.
    fn push(&mut self, cx: &Cx, w: &What, speed: f32) -> Result<()> {
        let (was, to) = (self.scroll, (self.scroll + speed * PUSHED).clamp(0.0, self.limit()));
        if (to - was).abs() < 1.0 || cx.motion.reduced {
            return Ok(());
        }
        // With this one it neither jerks when the finger lifts nor runs over the end.
        let spring = Spring::new(speed / (to - was), 1.0);
        (self.scroll, self.pushed) = (to, Some((Instant::now(), was, speed, spring)));
        self.paint(cx, w, false)?;
        push(&self.scroller, -(to * cx.scale).round(), -speed * cx.scale, spring)?;
        self.mark(cx.scale, Some(spring))?;
        self.glimpse(cx)
    }
    /// A finger has come down on it. If it is still on its way, it stays where it is.
    fn stop(&mut self, cx: &Cx, w: &What) -> Result<bool> {
        let Some((since, from, speed, spring)) = self.pushed else { return Ok(false) };
        let at = spring.sample(from, speed, self.scroll, since.elapsed().as_secs_f32()).0;
        let far = (at - self.scroll).abs() > 2.0;
        if far {
            self.go(cx, w, at, None)?;
        }
        self.pushed = None;
        Ok(far)
    }
    /// Show for a moment where we are.
    fn glimpse(&self, cx: &Cx) -> Result<()> {
        if self.held {
            return Ok(());
        }
        let a = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (t, v) in [(0.1, 1.0), (0.6, 1.0), (1.0, 0.0)] {
            a.InsertKeyFrame(t, v)?;
        }
        a.SetDuration(smooth_compose::glass::span(Duration::from_millis(900)))?;
        self.thumb.StartAnimation(h!("Opacity"), &a)
    }
    /// Begin where the page before this one had got to.
    fn resume(&mut self, cx: &Cx, w: &What, at: f32) -> Result<()> {
        self.scroll = at.clamp(0.0, self.limit());
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(self.scroll * cx.scale).round(), None)?;
        self.mark(cx.scale, None)
    }
}

/// A sprite on screen. A picture has two parts: the outer one glides to its place and grows under
/// the pointer, the picture inside gives way and hops.
struct Live {
    sprite: Sprite,
    pic: Option<(ContainerVisual, Layer)>,
    dot: Option<Frame>,
    /// On the picture, and a part of it, so it grows and hops along. Painted apart, for it reaches over the edge.
    badge: Option<Layer>,
}
impl Live {
    fn wear(&mut self, cx: &Cx, s: &Sprite) -> Result<()> {
        let Some((_, l)) = &self.pic else { return Ok(()) };
        let Some(b) = &s.badge else {
            return self.badge.take().map_or(Ok(()), |old| l.visual.Children()?.Remove(&old.visual));
        };
        let new = self.badge.is_none();
        if new {
            let v = cx.gfx.layer()?;
            l.visual.Children()?.InsertAtTop(&v.visual)?;
            self.badge = Some(v);
        }
        let Some(v) = &self.badge else { return Ok(()) };
        if new || self.sprite.badge != s.badge || self.sprite.r.w != s.r.w || v.stale() {
            let (k, at) = (cx.scale, b.place(s.r));
            v.paint(at.w, at.h, k * 2.0, |p| b.draw(p, p.area()))?;
            v.stretch()?;
            v.visual.SetSize(Vector2 { X: at.w * k, Y: at.h * k })?;
            v.visual.SetOffset(Vector3 { X: ((at.x - s.r.x) * k).round(), Y: ((at.y - s.r.y) * k).round(), Z: 0.0 })?;
        }
        Ok(())
    }
}

/// What a finger does to a list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// It has come down.
    Stop,
    By(f32),
    /// Lifted while it was moving this fast.
    Push(f32),
}

/// What can happen to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poke {
    Down,
    Up,
    /// So many units high.
    Hop(f32),
    Dip,
}
/// How far a hop goes when something opens, and when it only comes to the front.
pub const LEAP: f32 = 15.0;
pub const STEP: f32 = 6.0;

/// One content of the glass. Another panel is a new page fading in; another list under the
/// same chrome keeps this page and cross-fades only the list.
pub struct Page {
    root: ContainerVisual,
    above: ContainerVisual,
    chrome: Layer,
    size: Rect,
    bodies: Vec<Body>,
    /// How far those that are not here now had been scrolled.
    left: Vec<(String, f32)>,
    /// Another part scrolls here than before, so places have new numbers.
    renumbered: bool,
    hover: Option<Frame>,
    ring: Option<Frame>,
    focus: Option<Frame>,
    caret: Option<Caret>,
    wave: Option<(Rect, Color, Wave)>,
    marquee: Option<(Rect, String, Marquee)>,
    verse: Option<(Rect, String, Verse)>,
    sprites: HashMap<String, Live>,
    /// On their way out: from where to take them, and when.
    gone: Vec<(ContainerVisual, Visual, Instant)>,
    turned: bool,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    pub out: Out,
}

/// Live window pictures are drawn above our visuals, so a gliding ring would pass behind them.
fn ring_spring(follow: Option<Spring>, has_thumbs: bool) -> Option<Spring> {
    follow.filter(|_| !has_thumbs)
}

impl Page {
    fn new(cx: &Cx, glass: &Glass) -> Result<Page> {
        let c = &cx.gfx.compositor;
        let (root, above) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let chrome = cx.gfx.layer()?;
        root.Children()?.InsertAtTop(&chrome.visual)?;
        glass.content.Children()?.InsertAtTop(&root)?;
        glass.above.Children()?.InsertAtTop(&above)?;
        Ok(Page {
            root,
            above,
            chrome,
            size: Rect::default(),
            bodies: vec![],
            left: vec![],
            renumbered: false,
            hover: None,
            ring: None,
            focus: None,
            caret: None,
            wave: None,
            marquee: None,
            verse: None,
            sprites: HashMap::new(),
            gone: vec![],
            turned: false,
            held: None,
            out: Out::default(),
        })
    }

    fn drop_part(&self, v: &impl Interface) {
        if let Ok(v) = v.cast::<Visual>() {
            let _ = self.root.Children().and_then(|c| c.Remove(&v));
        }
    }

    /// The list that was there fades out under the new one, then goes.
    fn retire(&mut self, cx: &Cx, old: Body) -> Result<()> {
        let out = cx.motion.content_out();
        fade(&old.clip, None, 0.0, out, Duration::ZERO)?;
        self.gone.push((self.root.clone(), old.clip.cast()?, Instant::now() + out));
        Ok(())
    }

    /// `at`: the glass' target in units of the interface. `swap`: another list under the same
    /// chrome, so the list cross-fades and starts at its top, however alike the two lists are.
    fn paint(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, swap: bool) -> Result<()> {
        let k = cx.scale;
        let p = px(at, k);
        if (p.w, p.h) != (self.size.w, self.size.h) {
            self.size = p;
            glass.pin(&self.root, p.w, p.h)?;
            glass.pin(&self.above, p.w, p.h)?;
            // These are as large as the page.
            for f in [self.hover.take(), self.ring.take(), self.focus.take()].into_iter().flatten() {
                self.drop_part(&f.visual);
            }
        }
        // An island a little different: the new picture is there before the old one goes, so what is in both does not move.
        let soft = swap && matches!(w, What::Island(_)) && !cx.motion.content_in().is_zero();
        if soft {
            let new = cx.gfx.layer()?;
            self.root.Children()?.InsertAbove(&new.visual, &self.chrome.visual)?;
            let old = std::mem::replace(&mut self.chrome, new);
            fade(&self.chrome.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
            self.part_out(cx, old.visual.cast()?, true)?;
        }
        let mut out = Out::default();
        self.chrome.paint(at.w, at.h, k, |p| {
            let mut ui = Ui::new(p, cx.st, cx.ctx);
            views::draw(&mut ui, w);
            out = ui.done();
        })?;
        let other = self.out.list != out.list;
        self.out = out;
        self.parts(cx, soft)?;
        self.sprites(cx)?;
        let mut was = std::mem::take(&mut self.bodies);
        let had = !was.is_empty();
        let mut fresh = false;
        for (no, pane) in self.out.scrolled().into_iter().enumerate() {
            let old = was.iter().position(|b| b.id == pane.id).map(|i| was.remove(i));
            // The list of the day is the same one whatever the list beside it shows. Another day begins at its top.
            let day = day_of(cx.st, w, &pane.id);
            let swap = swap && day.is_none();
            let other = other && day.is_none() || old.as_ref().is_some_and(|b| b.day != day);
            let mut b = match old {
                Some(mut b) if !swap && !other && b.area == pane.area && b.total == pane.total => {
                    b.no = no;
                    b
                }
                old => {
                    let mut b = Body::new(cx, &self.root, w, pane, no)?;
                    let hold = old.as_ref().filter(|o| !swap && !other && (o.out.page.is_some() || cx.st.paper.is_some())).and_then(|o| Some((o.anchor()?, o.scroll, o.out.page.is_some())));
                    if swap || had && old.is_none() {
                        fresh = true;
                        fade(&b.clip, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    // What comes back is where it was. A list under other chrome begins at its top.
                    let at = match &old {
                        _ if swap || other => 0.0,
                        Some(old) => old.scroll,
                        None => self.left.iter().find(|l| l.0 == b.id).map_or(0.0, |l| l.1),
                    };
                    match old {
                        Some(old) if swap => self.retire(cx, old)?,
                        Some(old) => self.drop_part(&old.clip),
                        None => {}
                    }
                    b.scroll = at.clamp(0.0, b.limit());
                    if b.scroll > 0.0 {
                        glide(&b.scroller, 0.0, -(b.scroll * k).round(), None)?;
                    }
                    // It must be in its place before it is seen for the first time.
                    b.mark(k, None)?;
                    if let Some(((row, y), from, paged)) = hold {
                        b.paint(cx, w, true)?;
                        let now = b.out.spots.iter().find(|s| s.row == row).map(|s| s.r.y).filter(|_| paged || b.out.page.is_some());
                        if let Some(to) = now.map(|now| (from + now - y).clamp(0.0, b.limit())).filter(|to| *to != b.scroll) {
                            b.resume(cx, w, to)?;
                        }
                    }
                    b
                }
            };
            b.paint(cx, w, true)?;
            b.middle(cx, w)?;
            self.bodies.push(b);
        }
        self.renumbered |= had && (fresh || !was.is_empty());
        for b in was {
            if !b.id.is_empty() {
                self.left.retain(|l| l.0 != b.id);
                self.left.push((b.id.clone(), b.scroll));
                let over = self.left.len().saturating_sub(REMEMBERED);
                self.left.drain(..over);
            }
            // Something else takes its place.
            if swap || fresh {
                self.retire(cx, b)?;
            } else {
                self.drop_part(&b.clip);
            }
        }
        if swap || self.renumbered {
            // Places have new numbers: no frame may stay on the place it had.
            self.hover(cx, None)?;
            self.focus(cx, w, None)?;
        }
        Ok(())
    }

    /// Take a part away. `soft`: while another one comes in its place.
    fn part_out(&mut self, cx: &Cx, v: Visual, soft: bool) -> Result<()> {
        if !soft {
            self.drop_part(&v);
            return Ok(());
        }
        let time = cx.motion.content_in();
        fade(&v, None, 0.0, time, time.mul_f32(0.5))?;
        self.gone.push((self.root.clone(), v, Instant::now() + time.mul_f32(1.5)));
        Ok(())
    }

    fn parts(&mut self, cx: &Cx, soft: bool) -> Result<()> {
        let (k, pal, kids) = (cx.scale, &cx.st.pal, self.root.Children()?);
        let area = (self.size.w, self.size.h);
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, area, (2.0 * k).round(), pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                let spring = ring_spring(cx.motion.follow(), !self.out.thumbs.is_empty());
                self.ring.as_ref().unwrap().go(px(r, k), q * k, spring, Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    self.drop_part(&f.visual);
                }
            }
        }
        match self.out.wave {
            Some((r, c)) => {
                let r = px(r, k);
                match &mut self.wave {
                    Some((at, col, w)) if *at == r => {
                        if *col != c {
                            *col = c;
                            w.color(cx.gfx, c)?;
                        }
                    }
                    _ => {
                        if let Some(w) = self.wave.take() {
                            self.part_out(cx, w.2.visual.cast()?, soft)?;
                        }
                        let w = Wave::new(cx.gfx, r, c)?;
                        if soft {
                            fade(&w.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        }
                        kids.InsertAtTop(&w.visual)?;
                        self.wave = Some((r, c, w));
                    }
                }
            }
            None => {
                if let Some(w) = self.wave.take() {
                    self.part_out(cx, w.2.visual.cast()?, soft)?;
                }
            }
        }
        match self.out.marquee.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.marquee.as_ref().is_none_or(|m| m.0 != r || m.1 != t) {
                    if let Some(m) = self.marquee.take() {
                        self.part_out(cx, m.2.visual.cast()?, soft)?;
                    }
                    let m = Marquee::new(cx.gfx, r, k, &t, s, reads_rtl(&t))?;
                    if soft {
                        fade(&m.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    kids.InsertAtTop(&m.visual)?;
                    self.marquee = Some((r, t, m));
                }
            }
            None => {
                if let Some(m) = self.marquee.take() {
                    self.part_out(cx, m.2.visual.cast()?, soft)?;
                }
            }
        }
        match self.out.verse.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.verse.as_ref().is_none_or(|v| v.0 != r) {
                    if let Some(v) = self.verse.take() {
                        self.part_out(cx, v.2.visual.cast()?, soft)?;
                    }
                    let v = Verse::new(cx.gfx, r)?;
                    if soft {
                        fade(&v.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    kids.InsertAtTop(&v.visual)?;
                    self.verse = Some((r, String::new(), v));
                }
                // Another theme writes the same words anew.
                let now = format!("{t}\n{:?}", s.color);
                if let Some(v) = self.verse.as_mut().filter(|v| v.1 != now) {
                    let (on, time) = cx.motion.verse();
                    v.2.show(cx.gfx, k, &t, s, cx.st.rtl, on, time)?;
                    v.1 = now;
                }
            }
            None => {
                if let Some(v) = self.verse.take() {
                    self.part_out(cx, v.2.visual.cast()?, soft)?;
                }
            }
        }
        match self.out.caret {
            Some(r) => {
                if self.caret.is_none() {
                    let c = Caret::new(cx.gfx, pal.accent)?;
                    kids.InsertAtTop(&c.visual)?;
                    self.caret = Some(c);
                }
                self.caret.as_ref().unwrap().place(px(r, k))?;
            }
            None => {
                if let Some(c) = self.caret.take() {
                    self.drop_part(&c.visual);
                }
            }
        }
        Ok(())
    }

    /// Match the sprites on screen with the ones the view declared: move, change, add, remove.
    fn sprites(&mut self, cx: &Cx) -> Result<()> {
        let k = cx.scale;
        let kids = self.above.Children()?;
        let edge = cx.st.cfg.bar.edge;
        let (long, deep) = edge.turn((self.size.w, self.size.h));
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None, badge: None });
            let q = r.h / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, edge.turn((long * 4.0, deep * 2.0)), 0.0, *col)?;
                        kids.InsertAtBottom(&f.visual)?;
                        live.dot = Some(f);
                    }
                    let d = live.dot.as_ref().unwrap();
                    if live.sprite.draw != s.draw {
                        d.color(cx.gfx, *col)?;
                    }
                    d.go(r, q, cx.motion.follow(), cx.motion.content_in())?;
                }
                _ => {
                    let changed = live.sprite.draw != s.draw || live.sprite.r.w != s.r.w || live.sprite.r.h != s.r.h;
                    if live.pic.is_none() {
                        let (holder, l) = (cx.gfx.compositor.CreateContainerVisual()?, cx.gfx.layer()?);
                        holder.Children()?.InsertAtTop(&l.visual)?;
                        kids.InsertAtTop(&holder)?;
                        live.pic = Some((holder, l));
                    }
                    let (holder, l) = live.pic.as_ref().unwrap();
                    if fresh || changed || l.stale() {
                        // Twice the pixels where the picture may grow.
                        let more = if s.magnify { 2.0 } else { 1.0 };
                        l.paint(s.r.w, s.r.h, k * more, |p| {
                            let a = p.area();
                            draw_sprite(p, &cx.st.pal, &s.draw, a)
                        })?;
                        l.stretch()?;
                        l.visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
                        holder.SetSize(Vector2 { X: r.w, Y: r.h })?;
                    }
                    if fresh || changed {
                        // It stands on the edge of the screen; the mark turns around its middle. One can take the place of the other.
                        let ground = if s.draw.turns() { (0.5, 0.5) } else { edge.anchor() };
                        l.visual.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                        // A picture that came while Start is open does not lie on its side.
                        let angle = if s.draw.turns() && self.turned { 90.0 } else { 0.0 };
                        put(&l.visual, h!("RotationAngleInDegrees"), angle)?;
                    }
                    if fresh && s.magnify {
                        let ground = edge.anchor();
                        holder.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                        if cx.st.cfg.bar.magnify && !cx.motion.reduced {
                            cx.lens.attach(&holder.cast()?, 92.0 * k, cx.st.cfg.bar.grows(), edge.upright())?;
                        }
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        glide(holder, r.x, r.y, cx.motion.follow().filter(|_| !fresh))?;
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        if !matches!(s.draw, Drawn::Label(..)) {
                            scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                        }
                    }
                }
            }
            live.wear(cx, s)?;
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (_, l) in old {
            let is_label = matches!(l.sprite.draw, Drawn::Label(..));
            let v: Visual = match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    if !is_label {
                        zoom(&l.visual, None, 0.4, out)?;
                    }
                    holder.cast()?
                }
                (_, Some(d)) => d.visual.cast()?,
                _ => continue,
            };
            fade(&v, None, 0.0, out, Duration::ZERO)?;
            self.gone.push((self.above.clone(), v, Instant::now() + out));
        }
        self.out.sprites = list;
        // New ones came in on top.
        self.raise_held()
    }
    fn raise_held(&self) -> Result<()> {
        if let Some((holder, _)) = self.held.as_ref().and_then(|k| self.sprites.get(k)?.pic.as_ref()) {
            let kids = self.above.Children()?;
            kids.Remove(holder)?;
            kids.InsertAtTop(holder)?;
        }
        Ok(())
    }
    /// Hold a sprite under the pointer, in front of the others. `at`: where along the bar its middle is.
    pub fn carry(&mut self, edge: Edge, key: &str, at: f32, k: f32) -> Result<()> {
        if self.held.as_deref() != Some(key) {
            self.held = Some(key.into());
            self.raise_held()?;
        }
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            let r = edge.slide(s.r, at - edge.turn((s.r.w, s.r.h)).0 / 2.0);
            glide(&l.0, (r.x * k).round(), (r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = |by: f32| cx.st.cfg.bar.edge.inward(by * cx.scale);
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, up(high), cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, up(-7.0), cx.motion.bounce()),
        }
    }
    /// The pictures come out one after another, starting at the pointer. `at` is where along the page that is.
    pub fn emerge(&self, cx: &Cx, at: f32, after: Duration) -> Result<()> {
        let edge = cx.st.cfg.bar.edge;
        let (x, y) = edge.inward(-30.0 * cx.scale);
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (edge.turn(l.sprite.r.center_point()).0 - at).abs();
            let after = after + cx.motion.wave(far * 2.2);
            let on = cx.motion.emerge((1.0 - far / 400.0).max(0.0));
            let (offset, from) = if edge.upright() { (h!("Offset.X"), x) } else { (h!("Offset.Y"), y) };
            go(&p.visual, offset, on.map(|_| from), 0.0, on, after)?;
            scale(&p.visual, on.map(|_| 0.3), 1.0, on, after)?;
        }
        Ok(())
    }
    /// Put the pictures and dots where they belong, for the reason `Glass::settle` gives. `k`: the scale of the screen.
    pub fn settle(&self, k: f32) -> Result<()> {
        for (key, l) in &self.sprites {
            if let Some(d) = &l.dot {
                d.settle()?;
            }
            let Some((holder, p)) = &l.pic else { continue };
            if self.held.as_ref() != Some(key) {
                let r = px(l.sprite.r, k);
                glide(holder, r.x, r.y, None)?;
            }
            glide(&p.visual, 0.0, 0.0, None)?;
            scale(&p.visual, None, 1.0, None, Duration::ZERO)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw.turns()).and_then(|l| l.pic.as_ref()) {
            Some((_, l)) => go(&l.visual, h!("RotationAngleInDegrees"), None, if on { 90.0 } else { 0.0 }, cx.motion.panel(), Duration::ZERO),
            None => Ok(()),
        }
    }

    /// A place gives way under the finger and lights up from there; `None` when it is let go.
    pub fn press(&mut self, cx: &Cx, p: Place, at: Option<(f32, f32)>) -> Result<()> {
        let k = cx.scale;
        let frame = match p {
            Place::Chrome(_) => self.hover.as_ref(),
            Place::Body(_) => self.body(p).map(|b| &b.hover),
        };
        if let Some(f) = frame {
            let (by, on) = if at.is_some() { (2.0 * k, cx.motion.feedback()) } else { (0.0, cx.motion.bounce()) };
            f.squeeze(by, on)?;
        }
        let time = cx.motion.bloom();
        let Some(((x, y), (r, q))) = at.zip(self.spot(p).and_then(|s| Some((s.r, s.glow?)))).filter(|_| !time.is_zero()) else { return Ok(()) };
        let c = self.glow(cx, p);
        let light = c.alpha((c.a * 3.2).min(0.5));
        // Above what is painted, below what moves.
        let (host, above, x, y): (_, Visual, _, _) = match self.body(p) {
            Some(b) => (b.scroller.clone(), b.hover.visual.cast()?, x - b.area.x, y - b.area.y + b.scroll),
            _ => (self.root.clone(), self.chrome.visual.cast()?, x, y),
        };
        let v = play::bloom(cx.gfx, px(r, k), q * k, (x * k, y * k), light, time)?;
        host.Children()?.InsertAbove(&v, &above)?;
        self.gone.push((host, v.cast()?, Instant::now() + time));
        Ok(())
    }

    /// What lights up under the pointer there.
    fn glow(&self, cx: &Cx, p: Place) -> Color {
        if self.spot(p).is_some_and(|s| s.paper) {
            paper::GLOW
        } else {
            cx.st.pal.glow
        }
    }
    pub fn drag_icon(&self, cx: &Cx, tile: &smooth_core::start::Tile) -> Result<DragIcon> {
        let layer = cx.gfx.layer()?;
        layer.paint(DRAG_SIZE, DRAG_SIZE, cx.scale, |p| views::start::drag_icon(&Ui::new(p, cx.st, cx.ctx), tile))?;
        layer.visual.SetOpacity(0.85)?;
        self.above.Children()?.InsertAtTop(&layer.visual)?;
        Ok(DragIcon { host: self.above.clone(), layer })
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(w) = &self.wave {
            let _ = w.2.set(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// What is at a point of the page. Later spots lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<Place> {
        if let Some(b) = self.bodies.iter().find(|b| b.area.contains(x, y)) {
            let (bx, by) = (x - b.area.x, y - b.area.y + b.scroll);
            return on(&b.out.spots, bx, by).map(|i| Place::body(b.no, i));
        }
        on(&self.out.spots, x, y).map(Place::Chrome)
    }
    /// The page of a mail on it.
    pub fn sheet(&self) -> Option<&Sheet> {
        self.bodies.iter().find_map(|b| b.out.page.as_ref())
    }
    /// The scrolled part with this place.
    fn body(&self, p: Place) -> Option<&Body> {
        self.bodies.get(p.within()?.0)
    }
    /// Grid position including the gutters, in the same coordinates as the painted cells.
    pub fn pin_cell(&self, x: f32, y: f32) -> Option<Zone> {
        let b = self.bodies.first().filter(|b| b.area.contains(x, y))?;
        let (x, y) = (x - b.area.x, y - b.area.y + b.scroll);
        let (i, r) = b.out.pin_cells.iter().enumerate().find(|(_, r)| r.contains(x, y))?;
        let along = (x - r.x) / r.w;
        Some(Zone::at(i, if b.rtl { 1.0 - along } else { along }, (y - r.y) / r.h))
    }
    pub fn spot(&self, p: Place) -> Option<&Spot> {
        match p {
            Place::Chrome(i) => self.out.spots.get(i),
            Place::Body(_) => self.body(p)?.out.spots.get(p.within()?.1),
        }
    }
    /// Whether this point belongs to the field that is open.
    pub fn around(&self, x: f32, y: f32) -> bool {
        self.out.around.is_some_and(|r| r.contains(x, y)) || self.bodies.iter().any(|b| b.area.contains(x, y) && b.out.around.is_some_and(|r| b.on_page(r).contains(x, y)))
    }
    /// Whether this place does.
    pub fn beside(&self, p: Place) -> bool {
        let out = self.body(p).map_or(&self.out, |b| &b.out);
        self.spot(p).zip(out.around).is_some_and(|(s, r)| r.contains(s.r.cx(), s.r.cy()))
    }
    /// Where a spot is on the page, scrolling included.
    pub fn place(&self, p: Place) -> Option<Rect> {
        let r = self.spot(p)?.r;
        Some(self.body(p).map_or(r, |b| b.on_page(r)))
    }
    /// Whether this place can be seen, as far as scrolling goes.
    pub fn in_view(&self, p: Place) -> bool {
        self.place(p).is_none_or(|r| self.shows(p, r))
    }
    /// The same for something at that place. `r` is where it is on the page.
    fn shows(&self, p: Place, r: Rect) -> bool {
        self.body(p).is_none_or(|b| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
    }
    /// All places in reading order: what is above a scrolled part, the part itself, and so on with the next one, then the rest.
    pub fn order(&self) -> Vec<Place> {
        let mut chrome: Vec<usize> = (0..self.out.spots.len()).collect();
        let mut all = vec![];
        for b in &self.bodies {
            // With several of them each has its own heading.
            let heads = |i: &usize| {
                let r = self.out.spots[*i].r;
                r.y < b.area.y && (self.bodies.len() == 1 || r.x < b.area.right() && r.right() > b.area.x)
            };
            let (top, rest): (Vec<_>, Vec<_>) = chrome.into_iter().partition(heads);
            all.extend(top.into_iter().map(Place::Chrome).chain((0..b.out.spots.len()).map(|i| Place::body(b.no, i))));
            chrome = rest;
        }
        all.into_iter().chain(chrome.into_iter().map(Place::Chrome)).collect()
    }
    /// Those of them that do something.
    pub fn stops(&self) -> Vec<Place> {
        self.order().into_iter().filter(|p| self.spot(*p).is_some_and(|s| s.role != Role::Text && !s.rest)).collect()
    }
    /// All places in reading order, for whoever wants to find one of them again.
    pub fn standing(&self) -> Vec<Stop> {
        let of = |p: Place| self.spot(p).map(|s| Stop { place: p, row: s.row, stops: s.role != Role::Text && !s.rest });
        self.order().into_iter().filter_map(of).collect()
    }
    /// The place of a field's text on the page and the size of its letters.
    pub fn edit(&self, f: Field) -> Option<(Rect, f32)> {
        let find = |o: &Out| o.edits.iter().find(|e| e.0 == f).map(|e| (e.1, e.2));
        find(&self.out).or_else(|| self.bodies.iter().find_map(|b| find(&b.out).map(|(r, s)| (b.on_page(r), s))))
    }
    /// The caret on the page, for input methods.
    pub fn caret(&self) -> Option<Rect> {
        self.out.caret.or_else(|| self.bodies.iter().find_map(|b| b.out.caret.map(|r| b.on_page(r))))
    }

    pub fn hover(&mut self, cx: &Cx, p: Option<Place>) -> Result<()> {
        let k = cx.scale;
        let glow = p.and_then(|p| self.spot(p).and_then(|s| Some((p, s.r, s.glow?))));
        let (time, spring) = (cx.motion.content_in().mul_f32(0.6), cx.motion.feedback());
        // Within a list the highlight slides, across the page it does not.
        let near = |f: &Frame, r: Rect| spring.filter(|_| f.seen().is_some_and(|a| hover_neighbors(a, r)));
        match glow {
            Some((Place::Chrome(_), r, q)) => {
                if self.hover.is_none() {
                    let f = hover(cx, (self.size.w, self.size.h))?;
                    self.root.Children()?.InsertAbove(&f.visual, &self.chrome.visual)?;
                    self.hover = Some(f);
                }
                let f = self.hover.as_ref().unwrap();
                let r = px(r, k);
                f.go(r, q * k, near(f, r), time)?;
            }
            Some((p, r, q)) => {
                if let Some(b) = self.body(p) {
                    let r = px(r, k);
                    b.hover.color(cx.gfx, self.glow(cx, p))?;
                    b.hover.go(r, q * k, near(&b.hover, r), time)?;
                }
            }
            None => {}
        }
        let on = glow.map(|g| g.0);
        // Over nothing it may only be on its way to the next one.
        let wait = if on.is_some() { Duration::ZERO } else { time.mul_f32(0.5) };
        if let Some(f) = self.hover.as_ref().filter(|_| !matches!(on, Some(Place::Chrome(_)))) {
            f.hide_after(time, wait)?;
        }
        let part = on.and_then(Place::within).map(|p| p.0);
        self.bodies.iter().filter(|b| Some(b.no) != part).try_for_each(|b| b.hover.hide_after(time, wait))
    }

    /// The frame that shows where the keyboard is.
    pub fn focus(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        if let Some(f) = &self.focus {
            f.hide(Duration::ZERO)?;
        }
        self.bodies.iter().flat_map(|b| [&b.focus, &b.halo]).flatten().try_for_each(|f| f.hide(Duration::ZERO))?;
        let Some((p, r, q)) = p.and_then(|p| self.spot(p).map(|s| (p, s.r, s.glow.unwrap_or(10.0)))) else { return Ok(()) };
        let k = cx.scale;
        let on_paper = self.spot(p).is_some_and(|s| s.paper);
        let col = if on_paper { paper::RING } else { cx.st.pal.text };
        let make = |w: f32, h: f32| Frame::new(cx.gfx, (w, h), (2.0 * k).round(), cx.st.pal.text);
        match p {
            Place::Chrome(_) => {
                if self.focus.is_none() {
                    let f = make(self.size.w, self.size.h)?;
                    self.root.Children()?.InsertAtTop(&f.visual)?;
                    self.focus = Some(f);
                }
                self.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)
            }
            Place::Body(_) => {
                let Some(b) = p.within().and_then(|(no, _)| self.bodies.get_mut(no)) else { return Ok(()) };
                if b.focus.is_none() {
                    let f = make(b.area.w * k, b.total * k)?;
                    b.scroller.Children()?.InsertAtTop(&f.visual)?;
                    b.focus = Some(f);
                }
                let f = b.focus.as_ref().unwrap();
                f.color(cx.gfx, col)?;
                let line = (2.0 * k).round();
                // Around the words of a page, not on them: they have no room of their own.
                let out = if on_paper { line } else { 0.0 };
                f.go(px(r, k).inset(-out, -out), q * k + out, None, Duration::ZERO)?;
                if on_paper {
                    if b.halo.is_none() {
                        let f = make(b.area.w * k, b.total * k)?;
                        f.color(cx.gfx, paper::HALO)?;
                        b.scroller.Children()?.InsertBelow(&f.visual, &b.focus.as_ref().unwrap().visual)?;
                        b.halo = Some(f);
                    }
                    b.halo.as_ref().unwrap().go(px(r, k).inset(-2.0 * line, -2.0 * line), q * k + 2.0 * line, None, Duration::ZERO)?;
                }
                b.show(cx, w, r)
            }
        }
    }

    /// What is chosen, or the field that somebody types in, with what is said right below it, or what somebody was led to.
    pub fn reveal(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let of = |b: &Body| {
            // The field with everything that belongs to it, or what was opened there.
            let whole = b.out.goal.filter(|_| b.out.around.is_some() || cx.st.picking.is_some());
            whole.or(b.out.ring.map(|r| r.0)).or(b.out.caret.map(|r| r.inset(0.0, -18.0))).or(b.out.goal)
        };
        match self.bodies.iter_mut().find_map(|b| Some((of(b)?, b))) {
            Some((r, b)) => b.show(cx, w, r),
            None => Ok(()),
        }
    }
    /// Scroll to a height in the list. Returns the first app from there on.
    pub fn jump(&mut self, cx: &Cx, w: &What, y: f32) -> Result<Option<Place>> {
        let Some(b) = self.bodies.iter_mut().find(|b| b.day.is_none()) else { return Ok(None) };
        b.go(cx, w, y, cx.motion.follow().map(|s| Spring::new(s.omega, 1.0)))?;
        Ok(b.out.spots.iter().position(|s| s.r.y >= y && matches!(s.act, Act::Launch(_) | Act::AppFolder(_))).map(|i| Place::body(b.no, i)))
    }
    /// Bring row `i` of the list of the day into view.
    pub fn reveal_event(&mut self, cx: &Cx, w: &What, i: usize) -> Result<()> {
        match self.bodies.iter_mut().find(|b| b.day.is_some()) {
            Some(b) => b.show(cx, w, views::day_row(b.area.w, i)),
            None => Ok(()),
        }
    }
    /// The scrolled part that a wheel at this point turns, if there is anything to scroll. The list of the day scrolls when the pointer
    /// is on it. With only one other, the pointer may be anywhere on the page. Without a point it is the one with the most room.
    fn turns(&self, at: Option<(f32, f32)>) -> Option<usize> {
        let on_day = |b: &Body| b.day.is_some() && b.limit() > 0.0 && at.is_some_and(|(x, y)| b.area.contains(x, y));
        if let Some(i) = self.bodies.iter().position(on_day) {
            return Some(i);
        }
        let (others, areas): (Vec<usize>, Vec<Rect>) = self.bodies.iter().enumerate().filter(|(_, b)| b.day.is_none()).map(|(i, b)| (i, b.area)).unzip();
        turned(&areas, at).map(|i| others[i]).filter(|i| self.bodies[*i].limit() > 0.0)
    }
    /// Returns whether there was anything to scroll.
    pub fn scroll(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, turn: crate::win::Wheel) -> Result<bool> {
        // A touchpad brings its own momentum. With a spring on top the list would trail behind the fingers.
        let spring = cx.motion.follow().filter(|_| !turn.fine).map(|s| Spring::new(s.omega, 1.0));
        self.roll(cx, w, at, spring, |h| turn.distance(crate::win::wheel_lines(), h))
    }
    /// The same for the keyboard. `by` gets the height of what is seen.
    pub fn leaf(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, by: impl FnOnce(f32) -> f32) -> Result<bool> {
        self.roll(cx, w, at, cx.motion.follow().map(|s| Spring::new(s.omega, 1.0)), by)
    }
    fn roll(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, spring: Option<Spring>, by: impl FnOnce(f32) -> f32) -> Result<bool> {
        match self.turns(at).map(|i| &mut self.bodies[i]) {
            Some(b) => b.go(cx, w, b.scroll + by(b.area.h), spring).map(|_| true),
            None => Ok(false),
        }
    }
    /// The same with a finger that came down at `at`.
    pub fn finger(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, does: Pull) -> Result<bool> {
        match (self.turns(at).map(|i| &mut self.bodies[i]), does) {
            (None, _) => Ok(false),
            (Some(b), Pull::Stop) => b.stop(cx, w),
            (Some(b), Pull::By(d)) => b.go(cx, w, b.scroll + d, None).map(|_| true),
            (Some(b), Pull::Push(speed)) => b.push(cx, w, speed).map(|_| true),
        }
    }
    /// The edge a list is dragged by, if that is where the point is: which part it is, and how far down the mark it is held.
    pub fn edge(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        self.bodies.iter().filter(|b| b.day.is_none() && b.limit() > 0.0).find_map(|b| Some((b.no, b.gripped(x, y)?)))
    }
    /// The pointer has come to that edge of a part, or left it.
    pub fn hold(&mut self, cx: &Cx, no: usize, on: bool) -> Result<()> {
        let Some(b) = self.bodies.get_mut(no) else { return Ok(()) };
        b.held = on;
        b.mark(cx.scale, None)?;
        fade(&b.thumb, None, on as u8 as f32, cx.motion.content_in(), Duration::ZERO)
    }
    /// Scroll a part until its mark is at `top`.
    pub fn drag(&mut self, cx: &Cx, w: &What, no: usize, top: f32) -> Result<()> {
        let Some(b) = self.bodies.get_mut(no) else { return Ok(()) };
        let room = (b.area.h - b.marked().1).max(1.0);
        b.go(cx, w, (top - b.area.y) / room * b.limit(), None)
    }

    /// Let the glass start opening before revealing its contents.
    fn enter(&self, motion: Motion, (ax, ay): (f32, f32)) -> Result<()> {
        let into = motion.content_in();
        if !into.is_zero() {
            for v in [&self.root, &self.above] {
                fade(v, Some(0.0), 1.0, into, motion.content_out() / 2)?;
                v.SetCenterPoint(Vector3 { X: self.size.w * ax, Y: self.size.h * ay, Z: 0.0 })?;
                zoom(v, Some(0.95), 1.0, into * 3)?;
            }
        }
        Ok(())
    }
    fn leave(&self, time: Duration) -> Result<()> {
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        fade(&self.above, None, 0.0, time, Duration::ZERO)
    }
    fn remove(&self, glass: &Glass) {
        let _ = glass.content.Children().and_then(|c| c.Remove(&self.root));
        let _ = glass.above.Children().and_then(|c| c.Remove(&self.above));
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        // Touching the compositor without need would wake this thread again, forever.
        self.gone.retain(|(host, v, t)| {
            if now >= *t {
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        self.gone.iter().map(|g| g.2).min()
    }
}

/// Which of these is at a point. Nobody means what they cannot see.
pub fn on(spots: &[Spot], x: f32, y: f32) -> Option<usize> {
    spots.iter().rposition(|s| s.role != Role::Text && !s.unseen && s.r.contains(x, y))
}
/// Which of these parts a wheel at `at` turns.
fn turned(areas: &[Rect], at: Option<(f32, f32)>) -> Option<usize> {
    let most = || (0..areas.len()).max_by(|a, b| areas[*a].w.total_cmp(&areas[*b].w).then(b.cmp(a)));
    let Some((x, y)) = at.filter(|_| areas.len() > 1) else { return most() };
    // Its heading belongs to it as well.
    let far = |r: &Rect| (x.clamp(r.x, r.right()) - x).abs() * 4.0 + (y.clamp(r.y, r.bottom()) - y).abs();
    (0..areas.len()).min_by(|a, b| far(&areas[*a]).total_cmp(&far(&areas[*b])))
}

pub struct Surface {
    pub what: What,
    key: views::Key,
    /// The list under the chrome changed since anyone asked: places have new numbers.
    pub swapped: bool,
    // Before the glass they are in: see `Drop for Body`.
    pub page: Page,
    old: Vec<(Page, Instant)>,
    pub glass: Glass,
    /// Where it is or is heading, in units of the interface.
    pub rect: Rect,
}

impl Surface {
    /// `anchor`: the point that stays while the glass grows.
    pub fn new(cx: &Cx, style: &GlassStyle, overlay: (f32, f32), what: &What, r: Rect, anchor: (f32, f32)) -> Result<Surface> {
        let glass = Glass::new(cx.gfx, overlay)?;
        if matches!(what, What::Menu(_) | What::StartFolder(_) | What::Card(_) | What::ClearCards) {
            glass.over()?;
        }
        glass.style(style, &cx.st.pal)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what, cx.ctx.monitor), swapped: false, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.paint(cx, &s.glass, what, r, false)?;
        Ok(s)
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(cx.st, &self.what, (r.w, r.h)) * cx.scale }
    }
    /// Find the icon on the current page, including its scroll offset and monitor scale.
    pub fn folder_icon(&self, id: u32, scale: f32) -> Option<Shape> {
        let body = self.page.bodies.first()?;
        let index = body.out.spots.iter().position(|s| matches!(s.act, Act::StartTile(Tile::Folder(f)) if f == id))?;
        let at = Place::Body(index);
        let icon = views::start::tile_icon(self.page.place(at)?);
        self.page.shows(at, icon).then(|| Shape { rect: px(icon.offset(self.rect.x, self.rect.y), scale), radius: views::start::FOLDER_RADIUS * scale })
    }
    pub fn unfold(&self, cx: &Cx, icon: Option<Shape>) -> Result<()> {
        if self.glass.leaving() {
            // Reverse both fades and the shape spring without jumping back to the icon.
            for v in [&self.page.root, &self.page.above] {
                fade(v, None, 1.0, cx.motion.content_in(), Duration::ZERO)?;
            }
        } else {
            if let Some(from) = icon.filter(|_| !cx.motion.reduced) {
                self.glass.move_to(from, None)?;
            }
            self.page.enter(cx.motion, self.glass.anchor())?;
        }
        self.glass.move_to(self.shape(cx, self.rect), cx.motion.panel())?;
        self.glass.fade_in(cx.motion.content_in())
    }
    pub fn fold(&self, motion: Motion, icon: Option<Shape>) -> Result<()> {
        let out = motion.content_out();
        // When Start itself is going away, the icon is no longer there.
        let Some(to) = icon else { return self.glass.fade_out(out) };
        self.page.leave(out)?;
        self.glass.move_to(to, motion.retreat())?;
        self.glass.fade_out(self.glass.left(Instant::now()))
    }
    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u64, spring: Option<Spring>) -> Result<()> {
        self.fill(cx, what, r, dirty)?;
        self.glass.move_to(self.shape(cx, r), spring)
    }
    /// The same for what is on the glass, which itself stays where it is.
    pub fn fill(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u64) -> Result<()> {
        let key = views::key(cx.st, what, cx.ctx.monitor);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        // The words of a bubble that stays where it is simply change.
        let stays = matches!(what, What::Tip(_)) && (self.rect.cx() - r.cx()).abs() < 1.0 && self.rect.y == r.y;
        if change == views::Change::InPlace && other && !stays && !views::flows(&self.what, what) {
            change = views::Change::Page;
        }
        self.what = what.clone();
        let sized = (px(r, cx.scale).w, px(r, cx.scale).h) != (self.page.size.w, self.page.size.h);
        if change == views::Change::Content {
            // The chrome is painted again where it stands; only the list cross-fades.
            self.key = key;
            self.swapped = true;
            self.page.paint(cx, &self.glass, what, r, true)?;
        } else if change == views::Change::Page {
            self.key = key;
            let ring = self.page.ring.as_ref().and_then(|f| f.at());
            let mut next = Page::new(cx, &self.glass)?;
            let mut fill = || -> Result<()> {
                // The selection frame crosses over from the old page.
                if let Some(at) = ring {
                    let f = Frame::new(cx.gfx, (px(r, cx.scale).w, px(r, cx.scale).h), (2.0 * cx.scale).round(), cx.st.pal.accent)?;
                    f.go(at, 12.0 * cx.scale, None, Duration::ZERO)?;
                    next.root.Children()?.InsertAtTop(&f.visual)?;
                    next.size = px(r, cx.scale);
                    self.glass.pin(&next.root, next.size.w, next.size.h)?;
                    self.glass.pin(&next.above, next.size.w, next.size.h)?;
                    next.ring = Some(f);
                }
                next.paint(cx, &self.glass, what, r, false)
            };
            // Half a page must not stay behind.
            fill().inspect_err(|_| next.remove(&self.glass))?;
            let out = cx.motion.content_out();
            // The pages change places even if they do not move: one of them would stay for good.
            let entered = next.enter(cx.motion, self.glass.anchor());
            let was = std::mem::replace(&mut self.page, next);
            let left = was.leave(out);
            self.old.push((was, Instant::now() + out));
            entered.and(left)?;
        } else if sized || other || dirty & views::topics(what) != 0 {
            self.page.paint(cx, &self.glass, what, r, false)?;
            self.swapped |= std::mem::take(&mut self.page.renumbered);
        }
        self.rect = r;
        Ok(())
    }
    /// Take what is on the glass out of sight, or bring it back.
    pub fn veil(&self, on: bool, time: Duration) -> Result<()> {
        [&self.page.root, &self.page.above].into_iter().try_for_each(|v| fade(v, None, if on { 0.0 } else { 1.0 }, time, Duration::ZERO))
    }
    /// Colours or sizes changed: start over, without a transition.
    pub fn redo(&mut self, cx: &Cx, style: &GlassStyle) -> Result<()> {
        self.glass.style(style, &cx.st.pal)?;
        for (p, _) in self.old.drain(..) {
            p.remove(&self.glass);
        }
        let mut next = Page::new(cx, &self.glass)?;
        let was = &self.page.bodies;
        let painted = next.paint(cx, &self.glass, &self.what, self.rect, false).and_then(|_| {
            next.bodies.iter_mut().try_for_each(|b| match was.iter().find(|o| o.id == b.id) {
                Some(old) => b.resume(cx, &self.what, old.scroll),
                None => Ok(()),
            })
        });
        // Half a page must not stay behind.
        if let Err(e) = painted {
            next.remove(&self.glass);
            return Err(e);
        }
        next.left = std::mem::take(&mut self.page.left);
        std::mem::replace(&mut self.page, next).remove(&self.glass);
        Ok(())
    }
    /// A point of the overlay as a point of the page, if it is on this glass.
    pub fn local(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.rect.contains(x, y).then_some((x - self.rect.x, y - self.rect.y))
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let glass = &self.glass;
        self.old.retain(|(p, t)| {
            if now >= *t {
                p.remove(glass);
            }
            now < *t
        });
        let a = self.glass.tick(now).ok().flatten();
        let b = self.page.tick(now);
        self.old.iter().map(|o| o.1).chain(a).chain(b).min()
    }
}

fn hover_neighbors(a: Rect, r: Rect) -> bool {
    // Rounding both edges in px can give equal logical slots widths one pixel apart.
    let dx = (a.cx() - r.cx()).abs();
    let dy = (a.cy() - r.cy()).abs();
    (a.w - r.w).abs() <= 1.0 && dx.min(dy) < 1.0 && dx.hypot(dy) < r.w.max(r.h) * 1.6
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_wheel_turns_what_is_under_the_pointer() {
        let (note, inbox, tasks) = (rect(18.0, 52.0, 880.0, 40.0), rect(26.0, 150.0, 544.0, 420.0), rect(600.0, 150.0, 290.0, 420.0));
        let all = [inbox, tasks];
        assert_eq!([turned(&all, Some((100.0, 300.0))), turned(&all, Some((700.0, 300.0)))], [Some(0), Some(1)]);
        assert_eq!(turned(&all, Some((700.0, 120.0))), Some(1), "over its heading");
        assert_eq!(turned(&all, None), Some(0), "the keyboard, without a focus: the widest");
        assert_eq!(turned(&[note], Some((0.0, 900.0))), Some(0), "the only one, from anywhere");
        assert_eq!(turned(&[note, inbox, tasks], Some((700.0, 70.0))), Some(0));
        assert_eq!(turned(&[], Some((1.0, 1.0))), None);
    }
    #[test]
    fn how_far_a_section_was_scrolled_belongs_to_it() {
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        use smooth_motion::{Speed, Style};
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Rc::new(Gfx::new().unwrap());
        let lens = Lens::new(&gfx).unwrap();
        let style = GlassStyle::new(&gfx, smooth_compose::glass::Backdrop::Solid, 1.0, (0.5, 1.0), (0.0, 1.0)).unwrap();
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let section = |id: &str, n: usize| {
            let rows: Vec<_> = (0..n).map(|i| json!({ "part": "row", "id": format!("{i}"), "title": format!("{id} {i}"), "aside": "4:00 PM", "action": { "command": "x" } })).collect();
            json!({ "part": "section", "id": id, "title": id, "main": id != "tasks", "parts": rows })
        };
        let show = |st: &mut State, main: serde_json::Value| {
            st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
            st.ext.hear(News::Items("demo".into(), read(&json!({ "p": { "item": "panel", "title": "Mail", "parts": [main, section("tasks", 40)] } }))));
        };
        let what = What::Module(at("demo", "p"));
        let ctx = Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 };
        let motion = Motion { style: Style::Calm, speed: Speed::Normal, reduced: true };
        show(&mut st, section("inbox", 40));
        let (w, h) = views::size(&st, &gfx.shared, ctx, &what);
        let r = rect(0.0, 0.0, w, h);
        fn cx<'a>(gfx: &'a Rc<Gfx>, st: &'a State, lens: &'a Lens, motion: Motion, ctx: Ctx) -> Cx<'a> {
            Cx { gfx, st, motion, ctx, scale: 1.0, lens }
        }
        let mut s = Surface::new(&cx(&gfx, &st, &lens, motion, ctx), &style, (1920.0, 1080.0), &what, r, (0.5, 1.0)).unwrap();
        let far = |s: &Surface| s.page.bodies.iter().map(|b| (b.id.clone(), b.scroll)).collect::<Vec<_>>();
        let (inbox, tasks) = (s.page.bodies[0].area, s.page.bodies[1].area);
        assert!(s.page.leaf(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(inbox.center_point()), |_| 300.0).unwrap());
        assert!(s.page.leaf(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(tasks.center_point()), |_| 120.0).unwrap());
        assert_eq!(far(&s), [("inbox".to_string(), 300.0), ("tasks".to_string(), 120.0)]);
        // What is under the pointer is the row that is there now, and a place says in which part it is.
        let (x, y) = (inbox.cx(), inbox.cy() + 7.0);
        let place = s.page.hit(x, y).unwrap();
        assert!(s.page.spot(place).unwrap().label.starts_with("inbox") && s.page.place(place).unwrap().contains(x, y) && s.page.in_view(place));
        let (x, y) = (tasks.cx(), tasks.cy() + 7.0);
        assert!(s.page.hit(x, y).and_then(|p| s.page.spot(p)).unwrap().label.starts_with("tasks"));
        // Reading order: the heading, its list, then the other one.
        let order: Vec<_> = s.page.order().iter().filter_map(|p| s.page.spot(*p)).map(|s| s.label.clone()).collect();
        assert_eq!([&order[0], &order[1], &order[41], &order[42]], ["inbox", "inbox 0", "tasks", "tasks 0"]);
        // Fewer or more items change nothing about that.
        let all = u64::MAX;
        show(&mut st, section("inbox", 39));
        s.fill(&cx(&gfx, &st, &lens, motion, ctx), &what, r, all).unwrap();
        assert_eq!(far(&s), [("inbox".to_string(), 300.0), ("tasks".to_string(), 120.0)]);
        assert!(!s.swapped);
        // A mail in its place begins at the top, and the way back leads to where the list was.
        show(&mut st, section("mail:1", 30));
        s.fill(&cx(&gfx, &st, &lens, motion, ctx), &what, r, all).unwrap();
        assert_eq!(far(&s), [("mail:1".to_string(), 0.0), ("tasks".to_string(), 120.0)]);
        assert!(std::mem::take(&mut s.swapped), "places have new numbers");
        show(&mut st, section("inbox", 40));
        s.fill(&cx(&gfx, &st, &lens, motion, ctx), &what, r, all).unwrap();
        assert_eq!(far(&s), [("inbox".to_string(), 300.0), ("tasks".to_string(), 120.0)]);
        // Other colours do not move anything.
        s.redo(&cx(&gfx, &st, &lens, motion, ctx), &style).unwrap();
        assert_eq!(far(&s), [("inbox".to_string(), 300.0), ("tasks".to_string(), 120.0)]);
    }
    #[test]
    fn a_page_stays_in_its_place() {
        use crate::paper::{Key, Paper};
        use mantel_protocol::item::Action;
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        use smooth_core::page::{Link, Look};
        use smooth_motion::{Speed, Style};
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Rc::new(Gfx::new().unwrap());
        let lens = Lens::new(&gfx).unwrap();
        let style = GlassStyle::new(&gfx, smooth_compose::glass::Backdrop::Solid, 1.5, (0.5, 1.0), (0.0, 1.0)).unwrap();
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        // Three mails, two of them open. The page belongs to the one with this id, the other shows its text.
        let show = |st: &mut State, paged: &str| {
            let page = |id: &str| (id == paged).then(|| json!({ "command": "read_page", "input": { "id": id } }));
            let head = |id: &str| json!({ "part": "row", "id": id, "title": id, "aside": "4:00 PM", "action": { "command": "unfold", "input": { "id": id } } });
            let text = |id: &str| json!({ "part": "prose", "text": "Words about the tide.\n".repeat(60), "page": page(id) });
            let main =
                json!({ "part": "section", "id": "mail:1", "title": "Harbour plan", "main": true, "back": { "command": "back" }, "parts": [head("a"), text("a"), head("b"), text("b"), head("c")] });
            st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
            st.ext.hear(News::Items("demo".into(), read(&json!({ "p": { "item": "panel", "title": "Mail", "parts": [main, { "part": "section", "id": "day", "title": "Today", "parts": [] }] } }))));
        };
        let key = |id: &str| Key { module: "demo".into(), page: Action::with("read_page", json!({ "id": id })) };
        let look = |high: f32| {
            Stage::There(Look {
                high,
                cut: false,
                side: false,
                links: vec![Link { link: "https://harbour.example/".into(), site: "harbour.example".into(), label: "Plan".into(), spots: vec![rect(10.0, 20.0, 60.0, 18.0)] }],
            })
        };
        let what = What::Module(at("demo", "p"));
        let ctx = Ctx { apps: 4, monitor: 0, w: 1280.0, h: 720.0 };
        let motion = Motion { style: Style::Calm, speed: Speed::Normal, reduced: true };
        fn cx<'a>(gfx: &'a Rc<Gfx>, st: &'a State, lens: &'a Lens, motion: Motion, ctx: Ctx) -> Cx<'a> {
            Cx { gfx, st, motion, ctx, scale: 1.5, lens }
        }
        show(&mut st, "a");
        let (w, h) = views::size(&st, &gfx.shared, ctx, &what);
        let r = rect(0.0, 0.0, w, h);
        let mut s = Surface::new(&cx(&gfx, &st, &lens, motion, ctx), &style, (1920.0, 1080.0), &what, r, (0.5, 1.0)).unwrap();
        let fill = |s: &mut Surface, st: &State| s.fill(&cx(&gfx, st, &lens, motion, ctx), &what, r, u64::MAX).unwrap();
        let row = |s: &Surface, id: &str| {
            let b = &s.page.bodies[0];
            b.on_page(b.out.spots.iter().find(|s| s.label == id).unwrap().r).y
        };
        let hangs = |s: &Surface, v: &ContainerVisual| s.page.bodies[0].page.as_ref().is_some_and(|h| h.page == *v && h.has_it());
        // Asked for before it is painted there. The room for it comes with it.
        assert!(s.page.sheet().is_some_and(|p| p.key == key("a") && p.r.w == 528.0) && s.page.bodies[0].page.is_none());
        let paper = Paper::made(&gfx, key("a"), Stage::Loading(0.0));
        let first = paper.visual.clone();
        st.paper = Some(paper);
        fill(&mut s, &st);
        assert!(hangs(&s, &first));
        let head = row(&s, "a");
        st.paper.as_mut().unwrap().stage = look(2000.0);
        fill(&mut s, &st);
        let b = &s.page.bodies[0];
        let sheet = b.out.page.as_ref().unwrap().r;
        assert!(hangs(&s, &first) && b.total > 2400.0 && row(&s, "a") == head && b.scroll == 0.0);
        let z = first.Size().unwrap();
        assert_eq!((b.page.as_ref().unwrap().r, z.X, z.Y), (px(sheet, 1.5), 792.0, 3000.0));
        // It scrolls with the rest, and its links with it. Pictures make it higher: what is read stays where it is.
        assert!(s.page.leaf(&cx(&gfx, &st, &lens, motion, ctx), &what, None, |_| 700.0).unwrap());
        st.paper.as_mut().unwrap().stage = look(2300.0);
        fill(&mut s, &st);
        assert!(s.page.bodies[0].scroll == 700.0 && first.Size().unwrap().Y == 3450.0);
        s.redo(&cx(&gfx, &st, &lens, motion, ctx), &style).unwrap();
        assert!(s.page.bodies[0].scroll == 700.0 && hangs(&s, &first), "other colours");
        let link = s.page.bodies[0].out.spots.iter().position(|s| s.label == "Plan").unwrap();
        s.page.focus(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(Place::Body(link))).unwrap();
        assert!(s.page.in_view(Place::Body(link)) && s.page.bodies[0].scroll < 200.0);
        // On a page the keyboard has two rings, one around the other: whatever the ground is, one of them is seen.
        let rings = |s: &Surface| [&s.page.bodies[0].focus, &s.page.bodies[0].halo].map(|f| f.as_ref().and_then(|f| f.at()));
        let [ring, halo] = rings(&s).map(|r| r.unwrap());
        assert_eq!(halo, ring.inset(-3.0, -3.0));
        let head = s.page.bodies[0].out.spots.iter().position(|s| s.label == "b").unwrap();
        s.page.focus(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(Place::Body(head))).unwrap();
        assert!(matches!(rings(&s), [Some(_), None]), "nowhere else");
        s.page.focus(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(Place::Body(link))).unwrap();
        s.page.hover(&cx(&gfx, &st, &lens, motion, ctx), Some(Place::Body(link))).unwrap();

        // The other mail is unfolded: the first one is a short text again, and the head that was pressed is still under the pointer.
        assert!(s.page.leaf(&cx(&gfx, &st, &lens, motion, ctx), &what, None, |_| 2100.0).unwrap());
        let pressed = row(&s, "b");
        assert!(pressed > 0.0 && pressed < s.page.bodies[0].area.h, "{pressed}");
        show(&mut st, "b");
        fill(&mut s, &st);
        assert!(!hangs(&s, &first), "a page of another mail is not on the screen, not even until the new one is asked for");
        assert!((row(&s, "b") - pressed).abs() < 1.0);
        let paper = Paper::made(&gfx, key("b"), look(1500.0));
        let second = paper.visual.clone();
        st.paper = Some(paper);
        fill(&mut s, &st);
        assert!(hangs(&s, &second) && !hangs(&s, &first) && (row(&s, "b") - pressed).abs() < 1.0);
        // The panel goes and comes back with the same page in it.
        drop(s);
        let mut s = Surface::new(&cx(&gfx, &st, &lens, motion, ctx), &style, (1920.0, 1080.0), &what, r, (0.5, 1.0)).unwrap();
        assert!(hangs(&s, &second) && second.Size().unwrap().Y == 2250.0);
        // It fails: nothing white is left.
        st.paper.as_mut().unwrap().stage = Stage::Failed;
        fill(&mut s, &st);
        assert!(!hangs(&s, &second) && s.page.bodies[0].page.is_none());
    }
    #[test]
    fn the_list_of_the_day_is_ours_and_not_the_section_of_a_module() {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.day = Date::new(2026, 5, 21);
        assert_eq!(day_of(&st, &What::Home, DAY), Some(st.day));
        assert_eq!([day_of(&st, &What::Home, ""), day_of(&st, &What::Module(smooth_core::ext::at("demo", "p")), DAY)], [None; 2]);
    }
    #[test]
    fn a_place_says_which_part_it_is_in() {
        assert_eq!(Place::body(0, 7), Place::Body(7), "with one part the numbers are what they were");
        assert_eq!((Place::body(3, 900).within(), Place::Chrome(4).within()), (Some((3, 900)), None));
    }
    #[test]
    fn what_got_stuck_on_its_way_is_put_in_place() {
        use crate::ui::tests::{screen, state, Easel};
        use windows::Win32::UI::WindowsAndMessaging::*;
        let easel = Easel::new();
        let (st, lens, k) = (state(), Lens::new(&easel.gfx).unwrap(), 1.5);
        let cx = Cx { gfx: &easel.gfx, st: &st, motion: Motion::default(), ctx: screen(1080.0), scale: k, lens: &lens };
        let style = GlassStyle::new(&easel.gfx, smooth_compose::Backdrop::Solid, k, (1.0, 1.0), (0.0, 1.0)).unwrap();
        let s = Surface::new(&cx, &style, (2880.0, 1620.0), &What::Island(smooth_core::config::Island::Apps), rect(100.0, 1000.0, 60.0, 48.0), (0.5, 0.5)).unwrap();
        let island = play::Carrier::new(&easel.gfx, &s.glass).unwrap();
        let mark = &s.page.sprites[views::bar::START];
        let (holder, picture) = mark.pic.as_ref().unwrap();
        let (all, at): ([Visual; 3], _) = ([island.visual.cast().unwrap(), picture.visual.cast().unwrap(), holder.cast().unwrap()], px(mark.sprite.r, k));
        // The numbers of what runs in the compositor only come back while messages are handled.
        let become_so = |want: [(f32, f32, f32, f32); 3]| {
            let now = || all.each_ref().map(|v| (v.Scale().unwrap(), v.Offset().unwrap())).map(|(s, o)| (s.X, s.Y, o.X, o.Y));
            let until = Instant::now() + Duration::from_secs(10);
            while now() != want && Instant::now() < until {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(now(), want);
        };
        // The lens sees to the size of the holder.
        for (v, small) in all.iter().zip([0.5, 0.25, 1.0]) {
            for (name, to) in [(h!("Offset.X"), 7.0), (h!("Offset.Y"), 9.0), (h!("Scale.X"), small), (h!("Scale.Y"), small)].into_iter().take(if small < 1.0 { 4 } else { 2 }) {
                go(v, name, None, to, None, Duration::ZERO).unwrap();
            }
        }
        become_so([(0.5, 0.5, 7.0, 9.0), (0.25, 0.25, 7.0, 9.0), (1.0, 1.0, 7.0, 9.0)]);
        s.page.settle(k).unwrap();
        island.settle().unwrap();
        become_so([(1.0, 1.0, 0.0, 0.0), (1.0, 1.0, 0.0, 0.0), (1.0, 1.0, at.x, at.y)]);
    }
    #[test]
    fn tray_hover_slides_in_both_directions_at_110_dpi() {
        let [a, b, c] = [5.0, 37.0, 69.0].map(|x| px(rect(x, 0.0, 32.0, 32.0), 110.0 / 96.0));
        for (from, to) in [(a, b), (b, a), (b, c), (c, b)] {
            assert!(hover_neighbors(from, to));
        }
        assert!(!hover_neighbors(a, c));
        assert!(!hover_neighbors(a, b.offset(0.0, 2.0)));
        assert!(!hover_neighbors(a, rect(b.x, b.y, a.w + 2.0, b.h)));
    }
    #[test]
    fn the_mark_of_start_turns_around_its_middle_after_a_picture_too() {
        let easel = crate::ui::tests::Easel::new();
        let (st, lens) = (crate::ui::tests::state(), Lens::new(&easel.gfx).unwrap());
        let motion = Motion { style: Default::default(), speed: Default::default(), reduced: true };
        let cx = Cx { gfx: &easel.gfx, st: &st, motion, ctx: crate::ui::tests::screen(1080.0), scale: 1.0, lens: &lens };
        let glass = Glass::new(&easel.gfx, (1920.0, 1080.0)).unwrap();
        let mut page = Page::new(&cx, &glass).unwrap();
        let mut middle = |draw| {
            page.out.sprites = vec![Sprite { key: "start:".into(), r: rect(10.0, 10.0, 24.0, 24.0), draw, badge: None, magnify: true }];
            page.sprites(&cx).unwrap();
            let c = page.sprites["start:"].pic.as_ref().unwrap().1.visual.CenterPoint().unwrap();
            (c.X, c.Y)
        };
        // A picture stands on the edge of the screen.
        let picture = || Drawn::Letter("a".into());
        assert_eq!(middle(picture()), (12.0, 24.0));
        assert_eq!(middle(Drawn::Mark), (12.0, 12.0));
        assert_eq!(middle(picture()), (12.0, 24.0));
    }
    #[test]
    fn strips_meet_without_sharing_a_pixel() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for size in [0.88, 1.0, 1.14, 1.3] {
                let k: f32 = screen * size;
                for i in 0..20 {
                    let (y, h) = strip(i, 1e5, k);
                    let next = strip(i + 1, 1e5, k).0;
                    assert_eq!((y * k).round() + (h * k).ceil(), (next * k).round(), "strip {i} at {k}");
                    assert!(((y * k) - (y * k).round()).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn ring_skips_glide_when_live_thumbnails_are_present() {
        let s = Some(Spring::new(18.0, 0.9));
        assert_eq!(ring_spring(s, false), s);
        assert_eq!(ring_spring(s, true), None);
        assert_eq!(ring_spring(None, false), None);
        assert_eq!(ring_spring(None, true), None);
    }
}
