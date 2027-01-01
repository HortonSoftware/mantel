//! The window with the footage of background recording: a large picture of one moment, and below it all that is kept, with the marks on
//! it. A part of it can be chosen and saved. It goes on while more is recorded: what is new comes at the end, and what is too old goes at
//! the front, without anything else moving.
use crate::footage::{Change, Footage, Kind, Listing, Mark, Trace, Watch, RATE};
use crate::live::{lock, Answer, Clipped, Shelf};
use crate::peek::{Card, Peek};
use crate::play::{Player, Speakers};
use crate::span::{film, labels, length, moment, signs, Sign, Span, View};
use mantel_kit::compose::{Align, Bitmap};
use mantel_kit::record::Range;
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{App, Handle};
use mantel_kit::{Act, Button, Corner, Fill, Height, Id, Ink, Key, Mods, Space, State, Tone, Type, Ui, Value, Way};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// How large the window is at first, and at least.
pub const SIZE: (f32, f32) = (1040.0, 700.0);
pub const LEAST: (f32, f32) = (480.0, 420.0);
const STRIP: f32 = 64.0;
const GRIP: f32 = 14.0;
/// How large the sign of a mark is.
const SIGN: f32 = 22.0;
/// Where it goes on on the left or right, it fades out over so much.
const SOFT: f32 = 32.0;
/// How wide the small pictures are decoded, and how large the large one is at most, in pixels.
const SMALL: u32 = 200;
const LARGE: u32 = 1920;
/// The shortest part that can be chosen, in places.
const SHORT: u64 = RATE / 5;
/// The wheel makes it so much larger with each of its clicks, which is that many units.
const ZOOM: (f64, f64) = (1.25, 72.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Play,
    /// To the mark after this one, or before.
    Step(bool),
    Newest,
    At,
    From,
    To,
    Bar,
    Sign,
    /// Choose a part, or none.
    Part(bool),
    Save,
    Show,
    /// Ask whether all of it is to be deleted, and do so.
    Ask,
    Dismiss,
    Delete,
}

/// How saving went.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Saving {
    #[default]
    No,
    Now,
    /// These are in the store now.
    Done(Vec<u64>),
    Failed(String),
}

/// What the window needs from the program. In tests it is made up.
pub struct World {
    /// The footage in use, which can become another one.
    pub shelf: Shelf,
    pub cards: Box<dyn Fn() -> Card>,
    pub speakers: Speakers,
    /// Saves a part.
    pub clip: Box<dyn Fn(u64, u64, Clipped)>,
    /// Deletes all of it.
    pub forget: Box<dyn Fn(Answer)>,
    /// Shows one of the store in its folder.
    pub show: Box<dyn Fn(u64)>,
    pub closed: Box<dyn Fn()>,
}

/// What other threads bring. They ring the window when they do.
#[derive(Default)]
pub struct News {
    window: Mutex<Option<Handle>>,
    now: Mutex<Fresh>,
}
#[derive(Default)]
struct Fresh {
    changed: bool,
    closed: bool,
    saving: Option<Saving>,
}
impl News {
    /// The window is there now.
    pub fn is(&self, h: Handle) {
        *lock(&self.window) = Some(h);
    }
    pub fn ring(&self) {
        if let Some(h) = &*lock(&self.window) {
            h.repaint();
        }
    }
    fn tell(&self, f: impl FnOnce(&mut Fresh)) {
        f(&mut lock(&self.now));
        self.ring();
    }
}

/// All that is only there while the window can be seen.
struct Eyes {
    peek: Peek,
    card: Arc<Card>,
}

pub struct Page {
    world: World,
    pub news: Arc<News>,
    footage: Option<Footage>,
    _watch: Option<Watch>,
    /// Which footage it was last.
    was: Option<Trace>,
    pub span: Span,
    /// None: all of it is seen.
    pub zoom: Option<(f64, f64)>,
    view: View,
    pub at: u64,
    /// It stays at the newest picture.
    live: bool,
    pub part: Option<(u64, u64)>,
    /// The beginning of the part is not kept any more.
    eaten: bool,
    pub saving: Saving,
    /// The part is still the one that was saved last.
    same: bool,
    pub asking: bool,
    eyes: Option<Eyes>,
    picture: Option<Rc<Bitmap>>,
    /// The last picture could not be read.
    blind: bool,
    asked: Option<(u64, u32)>,
    player: Option<Player>,
    /// The line was seen when the view was drawn last.
    near: bool,
    /// How far from its middle something was taken hold of.
    grab: Option<(Do, f64)>,
    /// Where the wheel is for the timeline.
    low: Rect,
}

impl Page {
    pub fn new(world: World, footage: Footage) -> Page {
        let mut p = Page {
            world,
            news: Arc::default(),
            footage: None,
            _watch: None,
            was: None,
            span: Span::default(),
            zoom: None,
            view: View::all(&Span::default(), 1.0),
            at: 0,
            live: true,
            part: None,
            eaten: false,
            saving: Saving::No,
            same: false,
            asking: false,
            eyes: None,
            picture: None,
            blind: false,
            asked: None,
            player: None,
            near: true,
            grab: None,
            low: Rect::default(),
        };
        p.take(footage);
        p
    }
    fn take(&mut self, f: Footage) {
        let news = self.news.clone();
        self._watch = Some(f.watch(move |c| {
            news.tell(|n| {
                n.changed = true;
                n.closed |= c == Change::Closed;
            })
        }));
        // Other footage can have the same places.
        if self.was.as_ref().is_some_and(|w| !f.is(w)) {
            self.sync(Listing::default());
        }
        self.was = Some(f.trace());
        self.sync(f.list());
        self.footage = Some(f);
    }
    /// Takes over what there is now. Whatever is still there stays where it is on the screen.
    pub fn sync(&mut self, list: Listing) {
        let new = Span::new(list);
        let old = std::mem::replace(&mut self.span, new);
        let s = &self.span;
        if s.is_empty() {
            (self.zoom, self.part, self.picture, self.asked, self.player) = (None, None, None, None, None);
            (self.at, self.live, self.blind) = (0, true, false);
            // The next footage can have the same places.
            self.eyes.iter_mut().for_each(|e| e.peek.forget());
            return;
        }
        if let Some((per, left)) = self.zoom {
            let was = View { per, left, ..self.view };
            let stays = old.near(was.at(&old, 0.0)).max(s.first());
            let x = was.x(&old, stays);
            let now = View { per, left: 0.0, ..View::all(s, self.view.w) };
            let end = self.live && left >= was.most(&old) - 2.0;
            let left = if end { now.most(s) } else { now.x(s, stays) - x };
            self.zoom = Some((per, left));
        }
        self.at = if self.live && self.player.is_none() { s.last() } else { s.near(self.at) };
        if let Some((from, to)) = self.part {
            if to < s.first() + SHORT {
                (self.part, self.eaten) = (None, false);
            } else if from < s.first() {
                (self.part, self.eaten) = (Some((s.first(), to)), true);
            }
        }
    }
    fn fetch(&mut self, held: bool) {
        let fresh = {
            let mut n = lock(&self.news.now);
            // Nothing moves while the person has hold of it.
            let f = Fresh { changed: n.changed && !held, closed: n.closed, saving: n.saving.take() };
            n.changed &= held;
            n.closed = false;
            f
        };
        if let Some(s) = fresh.saving {
            // What it says and offers stands beside the part, and this may be another one by now.
            let other = matches!(s, Saving::Done(_)) && self.part.is_some() && !self.same;
            self.saving = if other { Saving::No } else { s };
        }
        if fresh.closed {
            (self.footage, self._watch) = (None, None);
            self.sync(Listing::default());
        }
        if self.footage.is_none() {
            // The program may have changed to another folder.
            let next = lock(&self.world.shelf).clone();
            match next {
                Some(f) => self.take(f),
                None if !self.span.is_empty() => self.sync(Listing::default()),
                None => {}
            }
        } else if let Some(f) = self.footage.as_ref().filter(|_| fresh.changed) {
            let list = f.list();
            self.sync(list);
        }
        if let Some(p) = &self.player {
            self.at = p.at();
            if let Some(q) = p.picture() {
                self.picture = Some(Bitmap::new(q.w, q.h, q.bgra));
                self.blind = false;
            }
            if p.ended() {
                self.player = None;
                self.live = self.at >= self.span.last();
            }
        }
        if let Some(e) = &mut self.eyes {
            e.peek.fetch();
            if let Some(p) = e.peek.got().filter(|_| self.player.is_none()) {
                self.blind = p.is_none();
                self.picture = p.map(|p| Bitmap::new(p.w, p.h, p.bgra));
            }
        }
    }

    fn pause(&mut self) {
        if self.player.take().is_some() {
            self.asked = None;
        }
    }
    /// To a place, which stays where it is from now on.
    pub fn go(&mut self, at: u64) {
        self.pause();
        self.at = self.span.near(at);
        self.live = self.at >= self.span.last();
    }
    /// The same, and what is seen follows.
    fn walk(&mut self, at: u64) {
        self.go(at);
        self.reveal(self.at);
    }
    fn reveal(&mut self, at: u64) {
        let x = self.view.x(&self.span, at);
        if let Some((_, left)) = &mut self.zoom {
            let room = self.view.w * 0.12;
            if x < 0.0 || x > self.view.w {
                *left += if x < 0.0 { x - room } else { x - self.view.w + room };
                *left = left.clamp(0.0, self.view.most(&self.span));
            }
        }
        self.look();
    }
    /// The view as it is after a change.
    fn look(&mut self) {
        self.view = View::of(&self.span, self.view.w, self.zoom);
    }
    fn play(&mut self) {
        if self.player.is_some() {
            return self.pause();
        }
        let Some(f) = self.footage.clone().filter(|_| !self.span.is_empty()) else { return };
        // At the very end there is nothing left to play.
        if self.span.flat(self.at) + RATE / 2 > self.span.long {
            self.at = self.span.step(self.span.last(), -10 * RATE as i64);
        }
        let news = self.news.clone();
        let wide = self.asked.map_or(1280, |a| a.1);
        let card = self.eyes().card.clone();
        self.live = false;
        self.player = Some(Player::new(&f, self.at, wide, card, self.world.speakers.clone(), Arc::new(move || news.ring())));
        self.reveal(self.at);
    }
    pub fn plays(&self) -> bool {
        self.player.is_some()
    }
    fn eyes(&mut self) -> &mut Eyes {
        let (news, cards) = (&self.news, &self.world.cards);
        self.eyes.get_or_insert_with(|| {
            let (news, card) = (news.clone(), Arc::new(cards()));
            Eyes { peek: Peek::new(card.clone(), Arc::new(move || news.ring())), card }
        })
    }
    /// Lets go of everything that takes room.
    fn rest(&mut self) {
        self.pause();
        (self.eyes, self.picture, self.asked) = (None, None, None);
    }
    /// Nothing is being read.
    pub fn idle(&self) -> bool {
        self.eyes.as_ref().is_none_or(|e| e.peek.idle())
    }

    /// Where a part ends is before a gap, and not after it.
    fn end(&self, at: u64) -> u64 {
        let s = &self.span.list.sessions;
        s.iter().skip(1).position(|n| n.from == at).map_or(at, |i| s[i].to)
    }
    /// A part of a length that can be taken hold of in this view, from the line on or up to it.
    fn choose(&mut self, from: bool) {
        let s = &self.span;
        let per = self.view.per.max(f64::MIN_POSITIVE);
        let long = ((self.view.w * 0.15 / per) as u64).clamp(2 * RATE, 60 * RATE).min(s.long) as i64;
        let from = if from { s.long - s.flat(self.at) >= SHORT } else { s.flat(self.at) < SHORT };
        let part = if from { (self.at, s.step(self.at, long)) } else { (s.step(self.at, -long), self.at) };
        self.set(part.0, part.1);
    }
    fn set(&mut self, from: u64, to: u64) {
        (self.part, self.eaten, self.same) = (Some((from, self.end(to))), false, false);
        self.quiet();
    }
    /// How the last clip was saved is not worth saying any more.
    fn quiet(&mut self) {
        if self.saving != Saving::Now {
            self.saving = Saving::No;
        }
    }
    fn drop_part(&mut self) {
        (self.part, self.eaten) = (None, false);
        self.quiet();
    }
    /// One end of the part, or the line, goes to a place.
    fn pull(&mut self, what: Do, at: u64) {
        let at = self.span.near(at);
        let Some((from, to)) = self.part.filter(|_| what != Do::At) else { return self.go(at) };
        let s = &self.span;
        let least = SHORT as i64;
        if what == Do::From {
            let from = at.min(s.step(to, -least));
            self.set(from, to);
            self.go(from);
        } else {
            let to = self.end(at.max(s.step(from, least)));
            self.set(from, to);
            // The last picture of the part, and not the first one after it.
            self.go(to - RATE / 50);
        }
    }
    /// The keys for the line or an end of the part. False if this one is not for it.
    fn keys(&mut self, what: Do, key: Key, m: Mods) -> bool {
        let s = &self.span;
        let at = match (what, self.part) {
            (Do::From, Some(p)) => p.0,
            (Do::To, Some(p)) => p.1,
            _ => self.at,
        };
        let page = (self.view.w * 0.1 / self.view.per.max(f64::MIN_POSITIVE)) as i64;
        let second = RATE as i64 * if m.shift { 10 } else { 1 };
        let fps = s.session(at).map_or(60, |i| s.list.sessions[i].fps.clamp(1, 1000)) as i64;
        let to = match key {
            Key::Left => s.step(at, -second),
            Key::Right => s.step(at, second),
            Key::PageUp => s.step(at, -page),
            Key::PageDown => s.step(at, page),
            Key::Char(',') => s.step(at, -(RATE as i64) / fps),
            Key::Char('.') => s.step(at, RATE as i64 / fps),
            Key::Home => s.first(),
            Key::End => s.last(),
            Key::Up | Key::Char('+' | '=') => return self.larger(1.0),
            Key::Down | Key::Char('-') => return self.larger(-1.0),
            Key::Char('0') => {
                self.zoom = None;
                self.look();
                return true;
            }
            _ => return false,
        };
        self.pull(what, to);
        self.reveal(to);
        true
    }
    /// Around the line, if it can be seen.
    fn larger(&mut self, clicks: f64) -> bool {
        let x = self.view.x(&self.span, self.at);
        let x = if x > -1.0 && x < self.view.w + 1.0 { x.clamp(0.0, self.view.w) } else { self.view.w / 2.0 };
        self.zoom = self.view.zoom(&self.span, x, ZOOM.0.powf(clicks));
        self.look();
        true
    }
    fn mark(&mut self, on: bool) {
        if let Some(at) = self.span.mark(self.at, on).map(|m| m.at) {
            self.walk(at);
        }
    }
    /// The first mark of a sign, or the one after that where the line is.
    fn sign(&mut self, i: usize) {
        let all = signs(&self.span, &self.view, SIGN as f64);
        let Some(g) = all.get(i) else { return };
        let here = g.marks.iter().position(|m| here(m, self.at));
        let next = here.map_or(0, |h| (h + 1) % g.marks.len());
        self.walk(g.marks[next].at);
    }
    fn save(&mut self) {
        let Some((from, to)) = self.part.filter(|_| !matches!(self.saving, Saving::Now | Saving::Done(_))) else { return };
        self.pause();
        (self.saving, self.same) = (Saving::Now, true);
        let news = self.news.clone();
        (self.world.clip)(
            from,
            to,
            Box::new(move |r| {
                news.tell(|n| {
                    n.saving = Some(match r {
                        Ok(ids) => Saving::Done(ids),
                        Err(e) => Saving::Failed(format!("The clip could not be saved: {e}")),
                    })
                })
            }),
        );
    }
    fn delete(&mut self) {
        self.pause();
        self.asking = false;
        self.quiet();
        (self.part, self.picture, self.asked) = (None, None, None);
        if let Some(e) = &mut self.eyes {
            e.peek.forget();
        }
        let news = self.news.clone();
        (self.world.forget)(Box::new(move |r| {
            news.tell(|n| {
                n.changed = true;
                if let Err(e) = r {
                    n.saving = Some(Saving::Failed(format!("The footage could not be deleted: {e}")));
                }
            })
        }));
    }

    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let held = [("at", Do::At), ("from", Do::From), ("to", Do::To), ("bar", Do::Bar)].into_iter().find(|(id, _)| ui.holds(*id)).map(|h| h.1);
        self.fetch(held.is_some());
        if held.is_none() {
            self.grab = None;
        } else {
            ui.wake(ui.now + 100);
        }
        if self.footage.is_none() {
            ui.wake(ui.now + 1000);
        }
        if self.player.is_some() {
            ui.wake(ui.now + 15);
        }
        let t = ui.t;
        let (edge, gap) = (t.space(Space::Edge), t.space(Space::Gap));
        let mut a = area.inset(edge, 0.0);
        a.cut_bottom(edge);
        if let Saving::Failed(why) = &self.saving {
            let mut n = a.cut_top(ui.lines(why, Type::Body, a.w - 60.0) + 2.0 * gap);
            ui.note(&mut n, Tone::Bad, why);
            a.cut_top(gap);
        }
        if self.span.is_empty() {
            self.nothing(ui, a);
            return self.ask(ui, area);
        }
        self.buttons(ui, &mut a);
        a.cut_bottom(gap);
        let words = t.line(Type::Caption);
        let low = a.cut_bottom(SIGN + 6.0 + STRIP + 5.0 + words + 9.0);
        a.cut_bottom(gap);
        self.low = low;

        self.view = View::of(&self.span, low.w.max(1.0) as f64, self.zoom);
        self.follow(ui, held);
        self.large(ui, a);
        self.strip(ui, low, words);
        self.ask(ui, area);
    }
    /// What is seen goes along with the line while it plays, and while it is pulled over an edge.
    fn follow(&mut self, ui: &mut Ui<Do>, held: Option<Do>) {
        let (x, w) = (self.view.x(&self.span, self.at), self.view.w);
        let most = self.view.most(&self.span);
        if let (Some((_, left)), Some(what @ (Do::At | Do::From | Do::To))) = (self.zoom, held) {
            let at = match (what, self.part) {
                (Do::From, Some(p)) => self.view.x(&self.span, p.0),
                (Do::To, Some(p)) => self.view.end(&self.span, p.1),
                _ => x,
            };
            let by = if at < 1.0 {
                -12.0
            } else if at > w - 1.0 {
                12.0
            } else {
                0.0
            };
            let to = (left + by).clamp(0.0_f64.min(left), most.max(left));
            if to != left {
                self.zoom = self.zoom.map(|z| (z.0, to));
                self.look();
                let edge = if by < 0.0 { 0.0 } else { w };
                let place = self.view.at(&self.span, edge);
                self.pull(what, place);
                ui.wake(ui.now + 16);
            }
        } else if self.player.is_some() && self.near && x > w {
            self.zoom = self.zoom.map(|z| (z.0, (z.1 + x - w * 0.1).clamp(0.0, most)));
            self.look();
        }
        let x = self.view.x(&self.span, self.at);
        self.near = x >= 0.0 && x <= w + 0.01;
    }
    fn nothing(&self, ui: &mut Ui<Do>, a: Rect) {
        let t = ui.t;
        let (size, line) = (32.0, t.line(Type::Body));
        let mut mid = a.center(a.w, size + t.space(Space::Gap) + line);
        let icon = mid.cut_top(size);
        ui.paint(|p| glyph(p, "history", icon, size, t.ink(Ink::Faint)));
        mid.cut_top(t.space(Space::Gap));
        ui.text_as(mid, "No footage yet", Type::Body, Ink::Dim, Align::Center);
    }

    fn large(&mut self, ui: &mut Ui<Do>, a: Rect) {
        if a.h < 8.0 {
            return;
        }
        let i = self.span.session(self.at).unwrap_or(0);
        let of = &self.span.list.sessions[i];
        let shape = of.w.max(1) as f32 / of.h.max(1) as f32;
        let k = (a.w / shape).min(a.h);
        let r = a.center(k * shape, k);
        // A window that is being resized does not begin anew at every step.
        let wide = ((r.w * ui.scale() / 64.0).ceil() as u32 * 64).min(LARGE).min(of.w.max(1));
        let at = self.at.min(of.to - 1);
        ui.surface(r, Corner::Inner, Fill::Well);
        let name = moment(self.span.wall(at), ui.now, false);
        if self.blind {
            let t = ui.t;
            ui.text_as(r.center(r.w, t.line(Type::Body)), "This moment cannot be shown", Type::Body, Ink::Dim, Align::Center);
        } else if let Some(b) = &self.picture {
            // One of another size can still be there for a moment.
            ui.paint(|p| p.image_fit(b, r, 1.0));
        }
        ui.picture("picture", r, &name);
        if self.player.is_none() && self.asked != Some((at, wide)) {
            self.asked = Some((at, wide));
            if let Some(f) = self.footage.clone() {
                self.eyes().peek.large(&f, at, wide);
            }
        }
    }

    fn strip(&mut self, ui: &mut Ui<Do>, low: Rect, words: f32) {
        let t = ui.t;
        let mut a = low;
        let top = a.cut_top(SIGN);
        a.cut_top(6.0);
        let strip = a.cut_top(STRIP);
        a.cut_top(5.0);
        let under = a.cut_top(words);
        let bar = a.cut_bottom(4.0);
        let (v, s) = (self.view, self.span.clone());
        let most = v.most(&s);
        // Only where there is more.
        let soft = |more: f64| (more.max(0.0) as f32).min(SOFT);
        let (left, right) = (soft(v.left), soft(most - v.left));

        // The small pictures. Those near the line are read first.
        let x = v.x(&s, self.at);
        let mut cells = vec![];
        for i in v.seen(&s) {
            let of = &s.list.sessions[i];
            let shape = of.w.max(1) as f64 / of.h.max(1) as f64;
            let (a, b) = v.session(&s, i);
            cells.push((a, b, of.from, film(&s, &v, i, (STRIP as f64 * shape).clamp(40.0, 220.0))));
        }
        let mut want: Vec<(u64, f64)> = vec![];
        for (_, b, _, all) in &cells {
            // What is too narrow to show anything is not worth reading.
            want.extend(
                all.iter().map(|c| (c.0, v.x(&s, c.0), (v.x(&s, c.0) + (c.1 - c.0) as f64 * v.per).min(*b))).filter(|c| c.2 - c.1 >= 10.0 && c.2 > 0.0 && c.1 < v.w).map(|c| (c.0, (c.1 - x).abs())),
            );
        }
        want.sort_by(|a, b| a.1.total_cmp(&b.1));
        let want: Vec<u64> = want.into_iter().map(|w| w.0).collect();
        // Twice as sharp where a unit is more than one pixel.
        let wide = if ui.scale() > 1.25 { SMALL * 3 / 2 } else { SMALL };
        if let Some(f) = self.footage.clone() {
            self.eyes().peek.film(&f, &want, wide);
        }
        let peek = self.eyes.as_ref().map(|e| &e.peek);

        let all = signs(&s, &v, SIGN as f64);
        let part = self.part.map(|(a, b)| (v.x(&s, a) as f32, v.end(&s, b) as f32));
        let (accent, line) = (t.fill(Fill::Accent), t.ink(Ink::OnAccent));
        let (well, border) = (t.fill(Fill::Well), t.edge(Fill::Well));
        let on = |x: f64| low.x + x as f32;
        let at = on(x);
        // The frame of a part goes a little over the edges, where the margin of the window is.
        let over = rect(strip.x - GRIP, strip.y, strip.w + 2.0 * GRIP, strip.h);
        ui.paint(|p| {
            p.faded(strip, left, right, |p| {
                for (a, b, from, all) in &cells {
                    let (l, r) = (on(a.max(-20.0)), on(b.min(v.w + 20.0)));
                    let block = rect(l, strip.y, (r - l).max(2.0), strip.h);
                    let inside = |p: &mut mantel_kit::compose::Painter| {
                        p.fill(block, 0.0, well);
                        for (c, d) in all {
                            let (x0, x1) = (on(v.x(&s, *c)), on(v.x(&s, *c) + (d - c) as f64 * v.per));
                            if let Some(b) = peek.and_then(|k| k.at(*c, *from)) {
                                p.image(&b, rect(x0, strip.y, x1 - x0 + 0.5, strip.h), 0.0, 1.0);
                            }
                        }
                        for g in all_marks(&s, *from) {
                            let x = on(v.x(&s, g));
                            p.fill(rect(x - 1.5, strip.y, 3.0, strip.h), 0.0, Color::BLACK.alpha(0.35));
                            p.fill(rect(x - 0.5, strip.y, 1.0, strip.h), 0.0, Color::WHITE.alpha(0.9));
                        }
                        if let Some((a, b)) = part {
                            let dim = Color::BLACK.alpha(0.55);
                            p.fill(rect(l, strip.y, strip.x + a - l, strip.h), 0.0, dim);
                            p.fill(rect(strip.x + b, strip.y, r - strip.x - b + 2.0, strip.h), 0.0, dim);
                        }
                    };
                    if block.w > 8.0 {
                        p.rounded(block, t.round(7.0), inside);
                    } else {
                        p.clip(block);
                        inside(p);
                        p.unclip();
                    }
                    if let Some(e) = border {
                        p.stroke(block, t.round(7.0), 1.0, e);
                    }
                }
                if let Some((a, b)) = part {
                    for y in [strip.y, strip.bottom() - 3.0] {
                        p.fill(rect(strip.x + a - 7.0, y, b - a + 14.0, 3.0), 0.0, accent);
                    }
                }
            });
            if let Some((a, b)) = part {
                p.clip(over);
                for g in [strip.x + a - GRIP, strip.x + b] {
                    p.fill(rect(g, strip.y, GRIP, strip.h), t.round(GRIP / 2.0), accent);
                    p.fill(rect(g + GRIP / 2.0 - 1.0, strip.cy() - 9.0, 2.0, 18.0), 1.0, line);
                }
                p.unclip();
            }
            if at >= strip.x - 1.0 && at <= strip.right() + 1.0 {
                let l = rect(at - 1.0, strip.y - 3.0, 2.0, strip.h + 6.0);
                p.fill(l.inset(-1.5, -0.5), 2.5, Color::BLACK.alpha(0.6));
                p.fill(l, 1.0, Color::WHITE);
            }
        });

        // The times, with a small line where they are. A day is a little stronger.
        let says = labels(&s, &v, ui.now, &|w| ui.width(w, Type::Caption));
        for l in says {
            let r = rect(on(l.text_x), under.y, l.w as f32 + 1.0, under.h);
            ui.text(r, &l.text, Type::Caption, if l.day { Ink::Text } else { Ink::Dim });
        }

        // Everything can be reached with the keyboard, and what is on top is recorded last.
        let share = |x: f64| Range { value: (x / v.w * 100.0).clamp(0.0, 100.0) as f32, min: 0.0, max: 100.0, step: 0.02 };
        ui.grip("at", strip, rect(strip.x, strip.y, strip.w, strip.h + 5.0 + words), "Position", share(x), Do::At);
        ui.say("at", &moment(s.wall(self.at), ui.now, false));
        if let (Some((a, b)), Some((from, to))) = (part, self.part) {
            // A little wider than they look, because they are pulled.
            let seen = |x: f32| x > -GRIP && x < strip.w + GRIP;
            let place = |x: f32, w: f32| if seen(x) { rect(strip.x + x - w, strip.y, GRIP + 6.0, strip.h) } else { rect(strip.x + x.clamp(0.0, strip.w), strip.y, 0.0, 0.0) };
            ui.grip("from", strip, place(a, GRIP + 4.0), "Start", share(a as f64), Do::From);
            ui.say("from", &moment(s.wall(from), ui.now, false));
            ui.grip("to", strip, place(b, 2.0), "End", share(b as f64), Do::To);
            ui.say("to", &moment(s.wall(to - 1), ui.now, false));
        }
        self.signs(ui, top, &all);
        if most > 0.5 && self.zoom.is_some() {
            let total = v.total(&s);
            let w = (v.w / total * v.w).max(28.0);
            let x = (v.left.clamp(0.0, most) / most) * (v.w - w);
            let thumb = rect(bar.x + x as f32, bar.y, w as f32, bar.h);
            ui.paint(|p| p.fill(thumb, 2.0, t.ink(Ink::Faint)));
            ui.grip("bar", bar, thumb.inset(0.0, -4.0), "Scroll", share(x + w / 2.0), Do::Bar);
        }
    }
    fn signs(&self, ui: &mut Ui<Do>, row: Rect, all: &[Sign]) {
        if all.is_empty() {
            return;
        }
        let t = ui.t;
        let said: Vec<(Rect, String, bool)> = all
            .iter()
            .map(|g| {
                let r = rect((row.x + g.x as f32 - SIGN / 2.0).clamp(row.x - 4.0, row.right() - SIGN + 4.0), row.y, SIGN, SIGN);
                let time = moment(self.span.wall(g.marks[0].at), ui.now, false);
                let what = if g.marks.len() > 1 { format!("{} marks", g.marks.len()) } else { word(g.kind()).into() };
                (r, format!("{what}, {time}"), g.marks.iter().any(|m| here(m, self.at)))
            })
            .collect();
        let size = t.font(Type::Caption).0.min(11.5);
        ui.paint(|p| {
            for (g, (r, _, on)) in all.iter().zip(&said) {
                let (fill, ink) = if *on { (Fill::Accent, Ink::OnAccent) } else { (Fill::Track, Ink::Text) };
                p.fill(*r, SIGN / 2.0, t.fill(fill));
                if let Some(e) = t.edge(fill) {
                    p.stroke(*r, SIGN / 2.0, 1.0, e);
                }
                if g.marks.len() > 1 {
                    let words = if g.marks.len() > 99 { "99+".into() } else { g.marks.len().to_string() };
                    let size = if words.len() > 2 { 9.0 } else { size };
                    p.text(&words, *r, mantel_kit::compose::TextStyle { size, weight: 600, align: Align::Center, color: t.ink(ink), wrap: false });
                } else {
                    glyph(p, picture_of(g.kind()), *r, 12.0, t.ink(ink));
                }
            }
        });
        ui.signs("marks", row, "Marks", &said, Do::Sign);
    }

    fn buttons(&self, ui: &mut Ui<Do>, a: &mut Rect) {
        let t = ui.t;
        let (gap, tight) = (t.space(Space::Gap), t.space(Space::Tight));
        let h = t.height(Height::Control);
        let when = moment(self.span.wall(self.at.min(self.span.last())), ui.now, false);
        let brief = moment(self.span.wall(self.at.min(self.span.last())), ui.now, true);
        let marks = !self.span.list.marks.is_empty();
        // What there is on the right, from the right end on.
        let busy = self.saving == Saving::Now;
        let main = if self.part.is_some() { Button::primary(if busy { "Saving" } else { "Save clip" }).disabled(busy) } else { Button::new("Select part") };
        let show = Button::new("Show in folder").glyph("folder");
        let (done, said) = match &self.saving {
            Saving::Done(ids) if ids.len() > 1 => (true, format!("Saved as {} clips", ids.len())),
            Saving::Done(_) => (true, "Clip saved".into()),
            _ => (false, self.part.map_or(String::new(), |(a, b)| length(self.span.flat(b) - self.span.flat(a)) + if self.eaten { " left" } else { "" })),
        };
        let (main_w, show_w) = (ui.button_width(&main), ui.button_width(&show));
        let part = self.part.is_some() || done;
        let said_w = if said.is_empty() { 0.0 } else { ui.width(&said, Type::Body) + gap };
        let main_there = !done;
        let right = h + tight + if main_there { main_w } else { show_w } + if part { h + 2.0 * tight + said_w } else { 0.0 };
        let icons = h * if marks { 4.0 } else { 2.0 };
        let left = |w: f32| icons + gap + w + gap;
        let (full, short) = (ui.width(&when, Type::Strong) + 1.0, ui.width(&brief, Type::Strong) + 1.0);
        let one = a.w >= left(short) + right;
        let mut low = a.cut_bottom(h);
        let mut row = if one {
            low
        } else {
            a.cut_bottom(tight);
            a.cut_bottom(h)
        };

        let (icon, name) = if self.player.is_some() { ("pause", "Pause") } else { ("play", "Play") };
        ui.icon_button("play", row.cut_left(h), icon, name, false, Do::Play);
        if marks {
            ui.icon_button("back", row.cut_left(h), "previous", "Previous mark", self.span.mark(self.at, false).is_none(), Do::Step(false));
            ui.icon_button("on", row.cut_left(h), "next", "Next mark", self.span.mark(self.at, true).is_none(), Do::Step(true));
        }
        let newest = self.live && self.player.is_none() && (self.zoom.is_none() || self.view.left >= self.view.most(&self.span) - 2.0);
        let end = row.cut_left(h);
        ui.icon_button("newest", end, "chevron-right", "Newest", newest, Do::Newest);
        let (ink, tall) = (t.ink(if newest { Ink::Disabled } else { Ink::Text }), t.glyph() * 0.75);
        ui.paint(|p| p.fill(rect(end.cx() + tall * 0.45, end.cy() - tall / 2.0, 1.2, tall), 0.6, ink));
        row.cut_left(gap);
        let there = if one { row.w - right } else { row.w };
        let words = if full <= there { &when } else { &brief };
        ui.text(rect(row.x, row.y, there.max(0.0), row.h), words, Type::Strong, Ink::Text);

        // Not beside what clears the part. In a row of its own it is at the other end, and the words get what is left.
        let bin = (!one).then(|| low.cut_left(h));
        let r = if one { &mut row } else { &mut low };
        if main_there {
            ui.button("main", r.cut_right(main_w), main, if self.part.is_some() { Do::Save } else { Do::Part(true) });
        } else {
            ui.button("show", r.cut_right(show_w), show, Do::Show);
        }
        r.cut_right(tight);
        if part {
            ui.icon_button("none", r.cut_right(h), "close", "Clear selection", false, Do::Part(false));
            r.cut_right(tight);
        }
        if !said.is_empty() {
            let ink = if done {
                Ink::Good
            } else if self.eaten {
                Ink::Warn
            } else {
                Ink::Dim
            };
            r.cut_right(gap - tight);
            // Large letters in a small window: what the buttons say is enough then.
            if said_w <= r.w {
                ui.text_as(r.cut_right(said_w), &said, Type::Body, ink, Align::Right);
            }
            r.cut_right(tight);
        }
        let bin = bin.unwrap_or_else(|| r.cut_right(h));
        ui.icon_button("delete", bin, "trash", "Delete footage", false, Do::Ask);
    }
    fn ask(&self, ui: &mut Ui<Do>, area: Rect) {
        if !self.asking {
            return;
        }
        let t = ui.t;
        let words = "Delete all footage for good?";
        let edge = t.space(Space::Edge) + 4.0;
        let (yes, no) = (Button::danger("Delete"), Button::new("Cancel"));
        let w = (ui.width(words, Type::Heading) + 2.0 * edge + 8.0).max(320.0).min(area.w - 32.0);
        let line = ui.lines(words, Type::Heading, w - 2.0 * edge).max(t.height(Height::Small));
        let r = area.center(w, line + t.space(Space::Wide) + t.height(Height::Control) + 2.0 * edge);
        ui.popup("ask", r, Do::Dismiss, |ui| {
            let mut a = r.inset(edge, edge);
            let mut top = a.cut_top(line);
            if line > t.line(Type::Heading) * 1.5 {
                ui.paragraph(&mut top, words, Type::Heading, Ink::Text);
            } else {
                ui.text(top, words, Type::Heading, Ink::Text);
            }
            let mut low = a.cut_bottom(t.height(Height::Control));
            let (y, n) = (ui.button_width(&yes), ui.button_width(&no));
            let yes_at = low.cut_right(y);
            low.cut_right(t.space(Space::Tight));
            // The one that does no harm comes first for the keyboard.
            ui.button("no", low.cut_right(n), no, Do::Dismiss);
            ui.button("yes", yes_at, yes, Do::Delete);
        });
    }
}
/// The line stands on a mark.
fn here(m: &Mark, at: u64) -> bool {
    m.at.abs_diff(at) < RATE / 50
}
fn all_marks(s: &Span, from: u64) -> impl Iterator<Item = u64> + '_ {
    let to = s.list.sessions.iter().find(|x| x.from == from).map_or(from, |x| x.to);
    s.list.marks.iter().map(|m| m.at).filter(move |at| (from..=to).contains(at))
}
fn word(k: Kind) -> &'static str {
    match k {
        Kind::Marker => "Marker",
        Kind::Picture => "Picture",
        Kind::Clip => "Clip",
    }
}
fn picture_of(k: Kind) -> &'static str {
    match k {
        Kind::Marker => "flag",
        Kind::Picture => "camera",
        Kind::Clip => "cut",
    }
}
fn glyph(p: &mantel_kit::compose::Painter, name: &str, r: Rect, size: f32, col: Color) {
    if let Some(c) = mantel_protocol::glyph::find(name) {
        p.icon(c, r, size, col);
    }
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area)
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, window: Handle) {
        match (act.action, act.value) {
            (Do::Play, _) => self.play(),
            (Do::Step(on), _) => self.mark(on),
            (Do::Newest, _) => {
                self.live = true;
                self.walk(self.span.last());
                if let Some(z) = &mut self.zoom {
                    z.1 = self.view.most(&self.span);
                }
            }
            (Do::Sign, Some(Value::Pick(i))) => self.sign(i),
            (Do::Part(true), _) => self.choose(true),
            (Do::Part(false), _) => self.drop_part(),
            (Do::Save, _) => self.save(),
            (Do::Show, _) => {
                if let Saving::Done(ids) = &self.saving {
                    ids.last().into_iter().for_each(|id| (self.world.show)(*id));
                }
            }
            (Do::Ask, _) => {
                self.pause();
                self.asking = true;
            }
            (Do::Dismiss, _) => self.asking = false,
            (Do::Delete, _) => self.delete(),
            (what, Some(Value::At(v))) => {
                if let Way::Key(k, m) = st.way() {
                    if what != Do::Bar {
                        self.keys(what, k, m);
                        return window.repaint();
                    }
                }
                let mut x = v as f64 / 100.0 * self.view.w;
                if let (Way::Pointer(_), true) = (st.way(), what != Do::At) {
                    // It is held where it was touched, and does not jump to the pointer.
                    let is = match (what, self.part) {
                        (Do::From, Some(p)) => self.view.x(&self.span, p.0),
                        (Do::To, Some(p)) => self.view.end(&self.span, p.1),
                        _ => self.thumb().1,
                    };
                    let off = self.grab.filter(|g| g.0 == what).map_or(x - is, |g| g.1);
                    self.grab = Some((what, off));
                    x -= off;
                }
                if what == Do::Bar {
                    let (w, _) = self.thumb();
                    let left = (x - w / 2.0) / (self.view.w - w).max(1.0) * self.view.most(&self.span);
                    self.zoom = self.zoom.map(|z| (z.0, left.clamp(0.0, self.view.most(&self.span))));
                    self.look();
                } else {
                    let to = self.view.at(&self.span, x.clamp(0.0, self.view.w));
                    self.pull(what, to);
                }
            }
            _ => return,
        }
        // After a click, the keys are for the timeline again, also when the question it opened is gone.
        if matches!(st.way(), Way::Pointer(_)) {
            st.set_focus(Id::from("at"), false);
        }
        window.repaint();
    }
    fn key(&mut self, key: Key, m: Mods, _: &mut State, window: Handle) -> bool {
        if self.asking || m.alt {
            return false;
        }
        match key {
            Key::Escape if self.part.is_some() => self.drop_part(),
            Key::Escape => window.close(),
            _ if self.span.is_empty() => return false,
            Key::Space if !m.repeat => self.play(),
            Key::Left | Key::Right if m.ctrl => self.mark(key == Key::Right),
            Key::Char('s' | 'S') if self.part.is_some() => {
                if !m.repeat {
                    self.save();
                }
            }
            _ if m.ctrl => return false,
            Key::Char('i' | 'I') => match self.part {
                Some((_, to)) if self.span.flat(self.at) + SHORT <= self.span.flat(to) => self.set(self.at, to),
                _ => self.choose(true),
            },
            Key::Char('o' | 'O') => match self.part {
                Some((from, _)) if self.span.flat(from) + SHORT <= self.span.flat(self.at) => self.set(from, self.at),
                _ => self.choose(false),
            },
            Key::Delete if !m.repeat => {
                self.pause();
                self.asking = true;
            }
            _ => return self.keys(Do::At, key, m),
        }
        true
    }
    fn wheel(&mut self, x: f32, y: f32, by: f32, m: Mods, _: &mut State) -> bool {
        if !self.low.inset(-GRIP, 0.0).contains(x, y) || self.span.is_empty() {
            return false;
        }
        if m.shift {
            let most = self.view.most(&self.span);
            self.zoom = self.zoom.map(|z| (z.0, (z.1 + by as f64).clamp(0.0, most)));
        } else {
            let x = (x - self.low.x) as f64;
            self.zoom = self.view.zoom(&self.span, x.clamp(0.0, self.view.w), ZOOM.0.powf(-by as f64 / ZOOM.1));
        }
        self.look();
        true
    }
    fn seen(&mut self, yes: bool) {
        if !yes {
            self.rest();
            // Nobody asks it to let go of its folder while it is not drawn. It takes what is there then.
            (self.footage, self._watch) = (None, None);
        }
    }
    fn closed(&mut self) {
        self.rest();
        (self.footage, self._watch) = (None, None);
        (self.world.closed)();
    }
}
impl Page {
    /// How wide the part of the bar is that is pulled, and where its middle is.
    fn thumb(&self) -> (f64, f64) {
        let v = &self.view;
        let most = v.most(&self.span).max(0.001);
        let w = (v.w / v.total(&self.span).max(1.0) * v.w).max(28.0);
        (w, v.left.clamp(0.0, most) / most * (v.w - w) + w / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::footage::tests::ROOM;
    use crate::footage::Session;
    use crate::play::tests::ear;
    use crate::read::tests::Folder;
    use mantel_kit::compose::Gfx;
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::{offscreen, system, Record, Step, Tokens};
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const SHIFT: Mods = Mods { shift: true, ..NONE };
    #[derive(Default)]
    struct Asked {
        clips: Vec<(u64, u64, Clipped)>,
        forget: Vec<Answer>,
        shown: Vec<u64>,
        closed: bool,
    }
    /// The window without a window: what is done to it goes the same way.
    struct Set {
        page: Page,
        st: State,
        rec: Record<Do>,
        asked: Rc<RefCell<Asked>>,
        gfx: Rc<Gfx>,
        t: Tokens,
        now: u64,
        /// The last, because all the others draw or read from it.
        _drawing: system::Drawing,
        _dir: Folder,
    }
    impl Set {
        fn new(name: &str, runs: &[(i64, u32)]) -> Set {
            let (f, dir) = made(name, runs, ROOM);
            let drawing = system::prepare_thread().unwrap();
            let asked: Rc<RefCell<Asked>> = Rc::default();
            let (a, b, c, d) = (asked.clone(), asked.clone(), asked.clone(), asked.clone());
            let world = World {
                shelf: Arc::new(Mutex::new(Some(f.clone()))),
                cards: Box::new(Card::none),
                speakers: ear(u64::MAX).0,
                clip: Box::new(move |from, to, done| a.borrow_mut().clips.push((from, to, done))),
                forget: Box::new(move |done| b.borrow_mut().forget.push(done)),
                show: Box::new(move |id| c.borrow_mut().shown.push(id)),
                closed: Box::new(move || d.borrow_mut().closed = true),
            };
            let page = Page::new(world, f);
            let mut s = Set { page, st: State::default(), rec: Record::default(), asked, gfx: Gfx::new().unwrap(), t: Tokens::new(true, rgb(0x8b7cff)), now: 2_000_000, _drawing: drawing, _dir: dir };
            s.draw();
            s
        }
        fn draw(&mut self) {
            let page = &mut self.page;
            self.rec = offscreen::record(&self.gfx, &self.t, &mut self.st, self.now, &mut |ui| page.draw(ui, rect(0.0, 0.0, 1040.0, 660.0))).unwrap();
        }
        fn after(&mut self, s: Step<Do>) {
            if let Some(a) = s.act {
                self.page.act(a, &mut self.st, Handle::default());
            }
            self.draw();
        }
        fn key(&mut self, k: Key, m: Mods) {
            let s = self.st.key(&self.rec, k, m);
            if !s.used {
                self.page.key(k, m, &mut self.st, Handle::default());
            }
            self.after(s);
        }
        fn click(&mut self, id: &str) {
            let r = self.rec.spot(Id::from(id)).unwrap_or_else(|| panic!("there is no {id}")).area;
            self.at(r.cx(), r.cy());
            self.up(r.cx(), r.cy());
        }
        fn at(&mut self, x: f32, y: f32) {
            let s = self.st.pointer_down(&self.rec, x, y, NONE);
            self.after(s);
        }
        fn to(&mut self, x: f32, y: f32) {
            let s = self.st.pointer_move(&self.rec, x, y);
            self.after(s);
        }
        fn up(&mut self, x: f32, y: f32) {
            let s = self.st.pointer_up(&self.rec, x, y);
            self.after(s);
        }
        fn has(&self, id: &str) -> bool {
            self.rec.spot(Id::from(id)).is_some()
        }
        /// The middle of a grip.
        fn grip(&self, id: &str) -> (f32, f32) {
            let r = self.rec.spot(Id::from(id)).unwrap().reach;
            (r.cx(), r.cy())
        }
        fn until(&mut self, what: &str, is: impl Fn(&Set) -> bool) {
            let t = Instant::now();
            while !is(self) {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(5));
                self.draw();
            }
        }
        fn second(&self) -> f64 {
            self.page.span.flat(self.page.at) as f64 / RATE as f64
        }
    }
    /// So much of it is gone at the front.
    fn older(l: &Listing, seconds: u64) -> Listing {
        let mut l = l.clone();
        l.sessions[0].from += seconds * RATE;
        l.sessions[0].start += seconds * 1000;
        l
    }

    #[test]
    fn all_of_the_timeline_works_with_the_keyboard() {
        let mut s = Set::new("line-keys", &[(12, 320), (9, 320)]);
        let long = s.page.span.long as f64 / RATE as f64;
        assert_eq!(s.second(), long, "it opens with the newest");
        let near = |s: &Set, v: f64| assert!((s.second() - v).abs() < 0.03, "{} is not {v}", s.second());
        s.key(Key::Left, NONE);
        near(&s, long - 1.0);
        s.key(Key::Left, SHIFT);
        near(&s, long - 11.0);
        s.key(Key::Home, NONE);
        s.key(Key::Char('.'), NONE);
        near(&s, 1.0 / 30.0);
        s.key(Key::Home, NONE);
        let marks = [(2, Kind::Marker), (5, Kind::Picture), (14, Kind::Clip)];
        let f = s.page.footage.clone().unwrap();
        for (at, k) in marks {
            f.mark(Mark::new(k, 0, None), s.page.span.place(at * RATE)).unwrap();
        }
        s.draw();
        for (k, at) in [(Key::Right, 2.0), (Key::Right, 5.0), (Key::Right, 14.0), (Key::Right, 14.0), (Key::Left, 5.0)] {
            s.key(k, CTRL);
            near(&s, at);
        }
        // One whose footage is not there yet is not shown at a wrong place.
        f.mark(Mark::new(Kind::Marker, 0, None), s.page.span.last() + 3 * RATE).unwrap();
        s.draw();
        assert_eq!(s.page.span.list.marks.len(), 3);
        // A part around the line, and then its ends.
        s.key(Key::Char('i'), NONE);
        let (from, _) = s.page.part.unwrap();
        assert_eq!(from, s.page.at);
        s.key(Key::Right, NONE);
        s.key(Key::Char('o'), NONE);
        assert_eq!(s.page.part.map(|p| (p.1 - p.0) / RATE), Some(1));
        s.key(Key::Char('s'), CTRL);
        assert_eq!((s.asked.borrow().clips.len(), &s.page.saving), (1, &Saving::Now));
        // The grips can be reached and moved, and larger is around the line.
        s.st.set_focus("to", true);
        s.key(Key::Right, NONE);
        assert_eq!(s.page.part.map(|p| (p.1 - p.0) / RATE), Some(2));
        s.key(Key::Up, NONE);
        assert!(s.page.zoom.is_some() && s.has("bar"));
        s.key(Key::Char('0'), NONE);
        assert!(s.page.zoom.is_none() && !s.has("bar"));
        s.key(Key::Escape, NONE);
        assert_eq!(s.page.part, None);
        // One stop for all signs, and the arrows go from one to the next.
        s.st.go_to("marks", 0, true);
        s.draw();
        s.key(Key::Home, NONE);
        s.key(Key::End, NONE);
        near(&s, 14.0);
        s.st.set_focus("at", true);
        s.key(Key::End, NONE);
        assert_eq!(s.second(), long);
    }

    #[test]
    fn a_part_is_pulled_saved_and_shown() {
        let mut s = Set::new("line-part", &[(12, 320), (9, 320)]);
        s.page.go(2 * RATE);
        s.draw();
        s.click("main");
        let (from, to) = s.page.part.unwrap();
        assert_eq!(from, 2 * RATE);
        // It is held where it was touched, so that alone changes nothing.
        let (x, y) = s.grip("to");
        s.at(x + 5.0, y);
        assert!(s.page.part.unwrap().1.abs_diff(to) < RATE / 20);
        s.to(x + 105.0, y);
        let more = s.page.part.unwrap().1;
        let by = (s.page.view.per * (more - to) as f64) as f32;
        assert!((by - 100.0).abs() < 1.5, "{by}");
        // What happens meanwhile waits until it is let go.
        let list = s.page.span.list.clone();
        s.page.footage.clone().unwrap().mark(Mark::new(Kind::Marker, 0, None), RATE).unwrap();
        s.draw();
        assert_eq!(s.page.span.list, list);
        // Never past the other end.
        s.to(0.0, y);
        assert!(s.page.part.unwrap().1 >= from + SHORT && s.page.part.unwrap().1 < from + 2 * SHORT);
        s.to(x + 5.0, y);
        s.up(x + 5.0, y);
        assert_eq!(s.page.span.list.marks.len(), 1);
        assert!(s.page.part.unwrap().1.abs_diff(to) < RATE / 20);

        s.click("main");
        let done = |s: &mut Set| {
            let c = s.asked.borrow_mut().clips.pop().unwrap();
            c.2
        };
        assert_eq!(s.asked.borrow().clips[0].0, from);
        s.click("main");
        assert_eq!(s.asked.borrow().clips.len(), 1, "one at a time");
        done(&mut s)(Err("The disk is full.".into()));
        s.draw();
        assert!(matches!(&s.page.saving, Saving::Failed(w) if w.contains("The disk is full")) && s.page.part.is_some());
        s.click("main");
        done(&mut s)(Ok(vec![7, 8]));
        s.draw();
        s.click("show");
        assert_eq!(s.asked.borrow().shown, [8]);
        s.click("none");
        assert_eq!((s.page.part, &s.page.saving), (None, &Saving::No));
        // Another part is chosen while one is saved. That it is done says nothing about this one.
        s.page.go(2 * RATE);
        s.draw();
        s.click("main");
        s.click("main");
        s.key(Key::Right, NONE);
        s.key(Key::Char('i'), NONE);
        let next = s.page.part;
        done(&mut s)(Ok(vec![9]));
        s.draw();
        assert!(s.has("main") && !s.has("show"));
        s.click("main");
        assert_eq!(s.asked.borrow().clips.last().map(|c| (c.0, c.1)), next);
        done(&mut s)(Ok(vec![10]));
        s.draw();
        s.key(Key::Char('s'), NONE);
        assert!(s.asked.borrow().clips.is_empty() && s.has("show"), "it is saved already");
        // An end that lies at a gap is the end of what comes before.
        let seam = s.page.span.list.sessions[1].from;
        s.page.set(RATE, seam);
        assert_eq!(s.page.part.unwrap().1, s.page.span.list.sessions[0].to);
    }

    #[test]
    fn nothing_jumps_when_footage_comes_and_goes() {
        let mut s = Set::new("line-moves", &[(2, 320)]);
        let one = Session { from: 0, to: 3600 * RATE, start: 1_000_000, end: 4_600_000, gap: None, w: 320, h: 180, fps: 30 };
        let list = Listing { sessions: vec![one], marks: vec![], bytes: 1 };
        s.page.sync(list.clone());
        assert_eq!(s.page.at, 3600 * RATE);
        s.page.zoom = Some((2.0 / RATE as f64, 100.0));
        s.page.go(100 * RATE);
        s.page.look();
        s.page.set(70 * RATE, 90 * RATE);
        let x = |s: &Page, at: u64| s.view.x(&s.span, at * RATE);
        let was = (x(&s.page, 100), x(&s.page, 300));
        for gone in [10, 40, 60] {
            s.page.sync(older(&list, gone));
            s.page.look();
            assert!((x(&s.page, 100) - was.0).abs() < 0.01 && (x(&s.page, 300) - was.1).abs() < 0.01, "{gone}");
            assert_eq!((s.page.at, s.page.part), (100 * RATE, Some((70 * RATE, 90 * RATE))));
        }
        // The beginning of the part goes, and then all of it.
        s.page.sync(older(&list, 75));
        assert_eq!((s.page.part, s.page.eaten), (Some((75 * RATE, 90 * RATE)), true));
        s.page.sync(older(&list, 95));
        assert_eq!((s.page.part, s.page.eaten, s.page.at), (None, false, 100 * RATE));
        s.page.sync(older(&list, 120));
        assert_eq!(s.page.at, 120 * RATE, "the line stands on what is still there");
        // What is new does not move anybody who looks at something else, and takes those along who look at the newest.
        let mut more = older(&list, 120);
        more.sessions[0].to += 10 * RATE;
        s.page.look();
        let was = x(&s.page, 300);
        s.page.sync(more.clone());
        s.page.look();
        assert!((x(&s.page, 300) - was).abs() < 0.01 && s.page.at == 120 * RATE);
        s.page.go(s.page.span.last());
        s.page.reveal(s.page.at);
        s.page.zoom = s.page.zoom.map(|z| (z.0, s.page.view.most(&s.page.span)));
        more.sessions[0].to += 10 * RATE;
        s.page.sync(more);
        s.page.look();
        assert_eq!(s.page.at, 3620 * RATE);
        assert!((s.page.view.x(&s.page.span, s.page.at) - s.page.view.w).abs() < 0.01);
        s.page.sync(Listing::default());
        s.page.footage = None;
        lock(&s.page.world.shelf).take();
        s.draw();
        assert!(!s.has("play") && !s.has("at"));
        s.key(Key::Space, NONE);
        assert!(!s.page.plays());
    }

    #[test]
    fn it_plays_only_when_told_and_never_unseen() {
        let mut s = Set::new("line-play", &[(12, 320)]);
        s.page.go(RATE);
        s.draw();
        s.until("the picture", |s| s.page.picture.is_some() && s.page.idle());
        assert!(!s.page.plays());
        s.key(Key::Space, NONE);
        assert!(s.page.plays());
        s.until("it goes on", |s| s.second() > 1.5);
        s.key(Key::Space, NONE);
        assert!(!s.page.plays() && s.second() < 6.0);
        let at = s.page.at;
        s.key(Key::Space, NONE);
        s.until("it goes on from there", |s| s.page.at > at + RATE / 5);
        s.page.seen(false);
        assert!(!s.page.plays() && s.page.eyes.is_none() && s.page.picture.is_none());
        s.page.seen(true);
        s.until("the picture is there again", |s| s.page.picture.is_some());
        assert!(!s.page.plays());
        // At the end it is over, and stays with what is new. From there it plays the last ten seconds.
        s.page.go(s.page.span.last() - RATE);
        s.key(Key::Space, NONE);
        s.until("the end", |s| !s.page.plays());
        assert!(s.page.live && s.page.at == s.page.span.last());
        s.key(Key::Space, NONE);
        assert!(s.page.plays() && s.second() < 3.0);
        s.page.closed();
        assert!(!s.page.plays() && s.page.eyes.is_none() && s.asked.borrow().closed);
    }

    #[test]
    fn a_window_that_is_not_seen_holds_no_folder() {
        let mut s = Set::new("line-folder", &[(3, 320)]);
        s.page.go(RATE);
        s.draw();
        let shelf = s.page.world.shelf.clone();
        // Minimised and brought back, all is as it was.
        s.page.seen(false);
        s.page.seen(true);
        s.draw();
        assert_eq!(s.page.at, RATE);
        s.page.seen(false);
        lock(&shelf).take().unwrap().retire();
        let t = Instant::now();
        let f = loop {
            match Footage::open(&s._dir.0, ROOM) {
                Ok(f) => break f,
                Err(e) => assert!(t.elapsed() < Duration::from_secs(5), "{e}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // It is other footage now, so nothing is kept of the old one.
        *lock(&shelf) = Some(f);
        s.page.seen(true);
        s.draw();
        assert!(s.page.at == s.page.span.last() && s.page.at > RATE);
        s.page.seen(false);
        lock(&shelf).take();
        s.page.seen(true);
        s.draw();
        assert!(!s.has("play"));
    }

    #[test]
    fn footage_is_deleted_only_after_a_question() {
        let mut s = Set::new("line-delete", &[(3, 320)]);
        s.click("delete");
        assert!(s.has("yes"));
        s.key(Key::Escape, NONE);
        assert!(!s.has("yes") && !s.page.span.is_empty());
        s.click("delete");
        // The first stop of the keyboard does no harm.
        s.key(Key::Tab, NONE);
        s.key(Key::Enter, NONE);
        assert!(!s.has("yes") && s.asked.borrow().forget.is_empty());
        // With the mouse, the keys are for the timeline again after it.
        s.click("delete");
        s.click("no");
        s.key(Key::Space, NONE);
        assert!(s.page.plays() && !s.page.asking);
        s.click("delete");
        s.click("yes");
        let done = s.asked.borrow_mut().forget.pop().unwrap();
        s.page.footage.clone().unwrap().clear().unwrap();
        done(Ok(()));
        s.draw();
        assert!(s.page.span.is_empty() && !s.has("at") && s.page.saving == Saving::No);
    }

    #[test]
    fn the_wheel_makes_it_larger_around_the_pointer() {
        let mut s = Set::new("line-wheel", &[(12, 320)]);
        let r = s.rec.spot(Id::from("at")).unwrap().reach;
        let x = r.x + 300.0;
        let under = |s: &Set| s.page.view.at(&s.page.span, (x - s.page.low.x) as f64);
        let at = under(&s);
        assert!(!s.page.wheel(x, 20.0, -72.0, NONE, &mut s.st), "not over the picture");
        // Twelve seconds are nearly as large as they can be.
        s.page.sync(Listing { sessions: vec![Session { to: 3600 * RATE, ..s.page.span.list.sessions[0].clone() }], ..Listing::default() });
        s.draw();
        let at = at.max(under(&s));
        for _ in 0..5 {
            s.page.wheel(x, r.cy(), -72.0, NONE, &mut s.st);
        }
        s.draw();
        assert!(under(&s).abs_diff(at) < RATE && s.page.view.total(&s.page.span) > 3.0 * s.page.view.w);
        let left = s.page.view.left;
        s.page.wheel(x, r.cy(), 50.0, SHIFT, &mut s.st);
        assert!((s.page.view.left - left - 50.0).abs() < 0.01);
        for _ in 0..9 {
            s.page.wheel(x, r.cy(), 72.0, NONE, &mut s.st);
        }
        assert_eq!(s.page.zoom, None);
    }
}
