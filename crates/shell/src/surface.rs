//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::footing::Stop;
use crate::paper::{self, Sheet, Stage};
use crate::state::{Field, State, What};
use crate::ui::Role;
use crate::ui::{draw_sprite, Ctx, Drawn, Out, Pane, Spot, Sprite, Ui};
use crate::views;
use smooth_compose::glass::{fade, go, scale, zoom};
use smooth_compose::parts::{glide, soft_edges, Caret, Frame, Lens, Marquee, SoftView, Wave};
use smooth_compose::play;
use smooth_compose::{Gfx, Glass, GlassStyle, Layer, Shape};
use smooth_core::color::Color;
use smooth_core::config::Edge;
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
/// How much an icon grows right under the pointer.
const GROWTH: f32 = 1.4;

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
    hover: Frame,
    ring: Option<Frame>,
    focus: Option<Frame>,
    /// Around that, on a page.
    halo: Option<Frame>,
    caret: Option<Caret>,
    thumb: SpriteVisual,
    area: Rect,
    total: f32,
    scroll: f32,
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

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, pane: Pane, no: usize) -> Result<Body> {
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
        let hover = Frame::new(cx.gfx, (a.w, total * k), 0.0, cx.st.pal.glow)?;
        scroller.Children()?.InsertAtTop(&hover.visual)?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&c.CreateColorBrushWithColor(smooth_compose::glass::ui_color(cx.st.pal.faint))?)?;
        thumb.SetOpacity(0.0)?;
        clip.Children()?.InsertAtTop(&thumb)?;
        host.Children()?.InsertAtTop(&clip)?;
        Ok(Body { clip, scroller, strips: BTreeMap::new(), page: None, hover, ring: None, focus: None, halo: None, caret: None, thumb, area, total, scroll: 0.0, out: Out::default(), id, no })
    }
    fn paint(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        let k = cx.scale;
        let tile = tile(k);
        let last = ((self.total / tile).ceil() as i32 - 1).max(0);
        let from = (((self.scroll - tile * 0.5) / tile).floor() as i32).clamp(0, last);
        let to = (((self.scroll + self.area.h + tile * 0.5) / tile).floor() as i32).clamp(0, last);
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
                    *out = ui.out;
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
    /// Put the mark on the right edge where the scrolling has got to.
    fn mark(&self, k: f32, spring: Option<Spring>) -> Result<()> {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).max(24.0);
        let y = (self.area.h - h) * self.scroll / self.limit().max(1.0);
        self.thumb.SetSize(Vector2 { X: (3.0 * k).round(), Y: h * k })?;
        glide(&self.thumb, ((self.area.w - 4.0) * k).round(), y * k, spring)
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        self.paint(cx, w, false)?;
        glide(&self.scroller, 0.0, -(to * cx.scale).round(), spring)?;
        // Show for a moment where we are.
        self.mark(cx.scale, spring)?;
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
    sprites: HashMap<String, Live>,
    /// On their way out: from where to take them, and when.
    gone: Vec<(ContainerVisual, Visual, Instant)>,
    turned: bool,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    pub out: Out,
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
        let mut out = Out::default();
        self.chrome.paint(at.w, at.h, k, |p| {
            let mut ui = Ui::new(p, cx.st, cx.ctx);
            views::draw(&mut ui, w);
            out = ui.out;
        })?;
        let other = self.out.list != out.list;
        self.out = out;
        self.parts(cx)?;
        self.sprites(cx)?;
        let mut was = std::mem::take(&mut self.bodies);
        let had = !was.is_empty();
        let mut fresh = false;
        for (no, pane) in self.out.scrolled().into_iter().enumerate() {
            let old = was.iter().position(|b| b.id == pane.id).map(|i| was.remove(i));
            let mut b = match old {
                Some(mut b) if !swap && !other && b.area == pane.area && b.total == pane.total => {
                    b.no = no;
                    b
                }
                old => {
                    let mut b = Body::new(cx, &self.root, pane, no)?;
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

    fn parts(&mut self, cx: &Cx) -> Result<()> {
        let (k, pal, kids) = (cx.scale, &cx.st.pal, self.root.Children()?);
        let area = (self.size.w, self.size.h);
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    let f = Frame::new(cx.gfx, area, (2.0 * k).round(), pal.accent)?;
                    kids.InsertAtTop(&f.visual)?;
                    self.ring = Some(f);
                }
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.follow(), Duration::ZERO)?;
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
                            self.drop_part(&w.2.visual);
                        }
                        let w = Wave::new(cx.gfx, r, c)?;
                        kids.InsertAtTop(&w.visual)?;
                        self.wave = Some((r, c, w));
                    }
                }
            }
            None => {
                if let Some(w) = self.wave.take() {
                    self.drop_part(&w.2.visual);
                }
            }
        }
        match self.out.marquee.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.marquee.as_ref().is_none_or(|m| m.0 != r || m.1 != t) {
                    if let Some(m) = self.marquee.take() {
                        self.drop_part(&m.2.visual);
                    }
                    let m = Marquee::new(cx.gfx, r, k, &t, s)?;
                    kids.InsertAtTop(&m.visual)?;
                    self.marquee = Some((r, t, m));
                }
            }
            None => {
                if let Some(m) = self.marquee.take() {
                    self.drop_part(&m.2.visual);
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
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None });
            let q = r.h / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, (self.size.w * 4.0, self.size.h * 2.0), 0.0, *col)?;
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
                    let changed = live.sprite.draw != s.draw || live.sprite.r.w != s.r.w;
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
                    if fresh {
                        // It stands on the edge of the screen; the mark turns around its middle.
                        let ground = if s.draw == Drawn::Mark { r.h / 2.0 } else { self.ground(cx, r.h) };
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: ground, Z: 0.0 })?;
                    }
                    if fresh && s.magnify {
                        holder.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: self.ground(cx, r.h), Z: 0.0 })?;
                        if cx.st.cfg.bar.magnify && !cx.motion.reduced {
                            cx.lens.attach(&holder.cast()?, 92.0 * k, GROWTH)?;
                        }
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        glide(holder, r.x, r.y, cx.motion.follow().filter(|_| !fresh))?;
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                }
            }
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (_, l) in old {
            let v: Visual = match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    zoom(&l.visual, None, 0.4, out)?;
                    holder.cast()?
                }
                (_, Some(d)) => d.visual.cast()?,
                _ => continue,
            };
            fade(&v, None, 0.0, out, Duration::ZERO)?;
            self.gone.push((self.above.clone(), v, Instant::now() + out));
        }
        self.out.sprites = list;
        Ok(())
    }
    /// Put a held sprite under the pointer.
    pub fn carry(&self, key: &str, x: f32, k: f32) -> Result<()> {
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            glide(&l.0, ((x - s.r.w / 2.0) * k).round(), (s.r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// The side of a picture that is towards the edge of the screen.
    fn ground(&self, cx: &Cx, h: f32) -> f32 {
        if cx.st.cfg.bar.edge == Edge::Bottom {
            h
        } else {
            0.0
        }
    }
    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = if cx.st.cfg.bar.edge == Edge::Bottom { cx.scale } else { -cx.scale };
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, high * up, cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, 7.0 * up, cx.motion.bounce()),
        }
    }
    /// The pictures come out one after another, starting at the pointer. `x` is where that is on the page.
    pub fn emerge(&self, cx: &Cx, x: f32, after: Duration) -> Result<()> {
        let down = if cx.st.cfg.bar.edge == Edge::Bottom { 30.0 } else { -30.0 } * cx.scale;
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (l.sprite.r.cx() - x).abs();
            let after = after + cx.motion.wave(far * 2.2);
            let on = cx.motion.emerge((1.0 - far / 400.0).max(0.0));
            go(&p.visual, h!("Offset.Y"), on.map(|_| down), 0.0, on, after)?;
            scale(&p.visual, on.map(|_| 0.3), 1.0, on, after)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw == Drawn::Mark).and_then(|l| l.pic.as_ref()) {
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
        self.place(p).zip(self.body(p)).is_none_or(|(r, b)| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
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
        let near = |f: &Frame, r: Rect| {
            spring.filter(|_| {
                f.at().is_some_and(|a| (a.w - r.w).abs() < 1.0 && (a.cx() - r.cx()).abs().min((a.cy() - r.cy()).abs()) < 1.0 && (a.cx() - r.cx()).hypot(a.cy() - r.cy()) < r.w.max(r.h) * 1.6)
            })
        };
        let (mut chrome, mut body) = (false, None);
        match glow {
            Some((Place::Chrome(_), r, q)) => {
                if self.hover.is_none() {
                    let f = Frame::new(cx.gfx, (self.size.w, self.size.h), 0.0, cx.st.pal.glow)?;
                    self.root.Children()?.InsertAbove(&f.visual, &self.chrome.visual)?;
                    self.hover = Some(f);
                }
                let f = self.hover.as_ref().unwrap();
                let r = px(r, k);
                f.go(r, q * k, near(f, r), time)?;
                chrome = true;
            }
            Some((p, r, q)) => {
                if let Some(b) = self.body(p) {
                    let r = px(r, k);
                    b.hover.color(cx.gfx, self.glow(cx, p))?;
                    b.hover.go(r, q * k, near(&b.hover, r), time)?;
                    body = Some(b.no);
                }
            }
            None => {}
        }
        if let Some(f) = self.hover.as_ref().filter(|_| !chrome) {
            f.hide(time)?;
        }
        self.bodies.iter().filter(|b| Some(b.no) != body).try_for_each(|b| b.hover.hide(time))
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
    /// The scrolled part that a wheel at this point turns. With only one, the pointer may be anywhere on the page. Without a point it
    /// is the one with the most room.
    fn turns(&self, at: Option<(f32, f32)>) -> Option<usize> {
        let areas: Vec<Rect> = self.bodies.iter().map(|b| b.area).collect();
        turned(&areas, at)
    }
    /// Returns whether there was anything to scroll. `by` gets the height of what is seen.
    pub fn scroll(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, by: impl FnOnce(f32) -> f32) -> Result<bool> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        match self.turns(at).map(|i| &mut self.bodies[i]).filter(|b| b.limit() > 0.0) {
            Some(b) => b.go(cx, w, b.scroll + by(b.area.h), spring).map(|_| true),
            None => Ok(false),
        }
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
        if matches!(what, What::Menu(_) | What::Card(_) | What::ClearCards) {
            glass.over()?;
        }
        glass.style(style, &cx.st.pal)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what), swapped: false, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.paint(cx, &s.glass, what, r, false)?;
        Ok(s)
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(&self.what, r.h) * cx.scale }
    }
    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u32, spring: Option<Spring>) -> Result<()> {
        self.fill(cx, what, r, dirty)?;
        self.glass.move_to(self.shape(cx, r), spring)
    }
    /// The same for what is on the glass, which itself stays where it is.
    pub fn fill(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u32) -> Result<()> {
        let key = views::key(cx.st, what);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        if change == views::Change::InPlace && other && !views::flows(&self.what, what) {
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
            next.paint(cx, &self.glass, what, r, false)?;
            let (out, into) = (cx.motion.content_out(), cx.motion.content_in());
            if !into.is_zero() {
                let (ax, ay) = self.glass.anchor();
                for v in [&next.root, &next.above] {
                    fade(v, Some(0.0), 1.0, into, out.mul_f32(0.5))?;
                    // It opens up together with the glass.
                    v.SetCenterPoint(Vector3 { X: next.size.w * ax, Y: next.size.h * ay, Z: 0.0 })?;
                    zoom(v, Some(0.95), 1.0, into * 3)?;
                }
            }
            let was = std::mem::replace(&mut self.page, next);
            was.leave(out)?;
            self.old.push((was, Instant::now() + out));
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
        next.paint(cx, &self.glass, &self.what, self.rect, false)?;
        for b in &mut next.bodies {
            if let Some(old) = self.page.bodies.iter().find(|o| o.id == b.id) {
                b.resume(cx, &self.what, old.scroll)?;
            }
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
        let style = GlassStyle::new(&gfx, smooth_compose::glass::Backdrop::Solid, 1.0, 0.5).unwrap();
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
        assert!(s.page.scroll(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(inbox.center_point()), |_| 300.0).unwrap());
        assert!(s.page.scroll(&cx(&gfx, &st, &lens, motion, ctx), &what, Some(tasks.center_point()), |_| 120.0).unwrap());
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
        let all = u32::MAX;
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
        let style = GlassStyle::new(&gfx, smooth_compose::glass::Backdrop::Solid, 1.5, 0.5).unwrap();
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
        let fill = |s: &mut Surface, st: &State| s.fill(&cx(&gfx, st, &lens, motion, ctx), &what, r, u32::MAX).unwrap();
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
        assert!(s.page.scroll(&cx(&gfx, &st, &lens, motion, ctx), &what, None, |_| 700.0).unwrap());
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
        assert!(s.page.scroll(&cx(&gfx, &st, &lens, motion, ctx), &what, None, |_| 2100.0).unwrap());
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
    fn a_place_says_which_part_it_is_in() {
        assert_eq!(Place::body(0, 7), Place::Body(7), "with one part the numbers are what they were");
        assert_eq!((Place::body(3, 900).within(), Place::Chrome(4).within()), (Some((3, 900)), None));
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
}
