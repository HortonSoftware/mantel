//! Notification cards. `toast` keeps their stack: who is where, the way there, how long, the mouse. The bar
//! decides what comes out and what a click means, and draws the cards as glass of its own.
//!
//! `State::cards` says what is out. `App::stack` brings the stack in line with it after every change, and what
//! the stack has to say comes back as messages, so all drawing stays on the thread of the interface.
use crate::app::App;
use crate::jobs::{Link, Msg};
use crate::layout;
use crate::state::*;
use crate::surface::Place;
use crate::views::cards::{self as view, Face};
use crate::views::topic;
use smooth_compose::painter::Shared;
use smooth_core::config::Edge;
use smooth_core::Rect;
use smooth_motion::Motion;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use toast::layout::{px, Part, Pose, Rect as Pixels};

/// The number of the button that takes all of them down. Cards count from 1.
pub const CLEAR: u64 = 0;

/// How a card looks right now: the place under the pointer, and whether it lies behind another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mien {
    pub hot: Option<Place>,
    pub folded: bool,
}

/// What the stack says, by the number of the card.
pub enum Told {
    Draw(u64, Mien),
    /// From where, to where, and whether at once.
    Go(u64, Pose, Pose, bool),
    /// From the back to the front.
    Order(Vec<u64>),
    Gone(u64),
}

/// Stands on the thread of the stack and passes everything on.
struct Teller {
    link: Link,
    clear: Arc<Mutex<(f32, f32)>>,
    /// The stack has numbers of its own.
    keys: HashMap<u64, u64>,
}
impl Teller {
    fn no(&self, key: u64) -> u64 {
        self.keys.get(&key).copied().unwrap_or(CLEAR)
    }
}
impl toast::Painter for Teller {
    fn measure(&mut self, look: &toast::Look) -> toast::Measured {
        let (w, h) = *self.clear.lock().unwrap();
        measured(look.data.as_ref().and_then(|d| d.get::<Face>()), (w, h), look.scale)
    }
    fn draw(&mut self, look: &toast::Look) {
        let no = look.data.as_ref().and_then(|d| d.get::<Face>()).map_or(CLEAR, |f| f.no);
        self.keys.insert(look.key, no);
        let hot = match look.hot {
            Part::None => None,
            Part::Body => Some(view::BODY),
            Part::Close => Some(view::CLOSE),
            Part::Button(i) => Some(view::button(i)),
        };
        self.link.send(Msg::Card(Told::Draw(no, Mien { hot, folded: look.folded })));
    }
    fn glide(&mut self, key: u64, g: &toast::Glide) {
        self.link.send(Msg::Card(Told::Go(self.no(key), g.from, g.to, g.dur.is_zero() && g.fade.is_zero())));
    }
    fn restack(&mut self, keys: &[u64]) {
        self.link.send(Msg::Card(Told::Order(keys.iter().map(|k| self.no(*k)).collect())));
    }
    fn remove(&mut self, key: u64) {
        let no = self.no(key);
        self.keys.remove(&key);
        self.link.send(Msg::Card(Told::Gone(no)));
    }
}

/// The places of a card in pixels; of the button for all of them if there is no card.
fn measured(f: Option<&Face>, clear: (f32, f32), scale: f64) -> toast::Measured {
    let n = |v: f32| px(v as f64, scale);
    let four = |r: &Rect| Pixels { l: n(r.x), t: n(r.y), r: n(r.right()), b: n(r.bottom()) };
    match f {
        Some(f) => toast::Measured { w: n(view::W), h: n(f.h), close: four(&f.close), buttons: f.buttons.iter().map(four).collect() },
        None => toast::Measured { w: n(clear.0), h: n(clear.1), ..Default::default() },
    }
}

pub struct Cards {
    clear: Arc<Mutex<(f32, f32)>>,
    /// What the stack was told.
    posted: Vec<Card>,
    area: Option<toast::Area>,
    /// The screen they are on.
    screen: isize,
    /// The look has changed, or what was drawn is lost.
    pub stale: bool,
    faces: HashMap<u64, Mien>,
}
impl Cards {
    pub fn new(link: &Link) -> Cards {
        let clear = Arc::new(Mutex::new((0.0, 0.0)));
        let teller = Teller { link: link.clone(), clear: clear.clone(), keys: HashMap::new() };
        toast::set_painter(move || Some(Box::new(teller)));
        Cards { clear, posted: vec![], area: None, screen: 0, stale: true, faces: HashMap::new() }
    }
}

/// What has to be done so that the stack holds what is out now.
#[derive(Debug, PartialEq)]
enum Step {
    Close(u64),
    Post(u64),
    /// Other words, in the same time.
    Update(u64),
}
fn steps(posted: &[Card], now: &[Card], again: bool) -> Vec<Step> {
    let gone = posted.iter().filter(|p| !now.iter().any(|c| c.no == p.no)).map(|p| Step::Close(p.no));
    let rest = now.iter().filter_map(|c| match posted.iter().find(|p| p.no == c.no) {
        None => Some(Step::Post(c.no)),
        Some(p) => (again || p != c).then_some(Step::Update(c.no)),
    });
    gone.chain(rest).collect()
}

/// How the stack moves. The springs are the bar's own; this says when a card that leaves is gone, and how far it goes.
fn setup(motion: Motion) -> toast::Config {
    let feel = toast::Motion::default();
    toast::Config {
        app_name: smooth_core::APP.into(),
        // One stack with other programs would show their cards in a look that is not ours, and tell them our words.
        share: false,
        // Like the bar itself.
        capture_exclude: false,
        stripe: false,
        max_actions: view::BUTTONS,
        width: view::W as f64,
        gap: layout::GAP as f64,
        margin: layout::MARGIN as f64,
        motion: toast::Motion { enter_scale: 1.0, duration: (motion.popover() * 3).max(Duration::from_millis(1)), ..feel },
        ..Default::default()
    }
}

/// A card in the terms of the stack. What is clicked comes back as a message.
fn note(link: &Link, sh: &Shared, c: &Card, seconds: u32) -> toast::Note {
    let no = c.no;
    let press = |p: Tap| {
        let link = link.clone();
        move || link.send(Msg::Pressed(no, p))
    };
    let title = [&c.note.title, &c.note.app].into_iter().find(|t| !t.trim().is_empty()).map_or(smooth_core::APP, |t| t.as_str());
    toast::Note {
        id: no.to_string(),
        title: title.into(),
        body: c.note.body.clone(),
        silent: true,
        expire: Duration::from_secs(seconds as u64),
        actions: c.buttons().iter().enumerate().map(|(i, b)| toast::Action::new(&b.label, press(Tap::Button(i)))).collect(),
        on_click: Some(Arc::new(press(Tap::Open))),
        on_dismiss: Some(Arc::new(press(Tap::Dismiss))),
        data: Some(toast::Data::new(view::face(sh, c))),
        ..Default::default()
    }
}

impl App {
    /// Bring the stack in line with what is out. Costs nothing while there is no card.
    pub fn stack(&mut self) {
        if self.st.cards.is_empty() && self.cards.posted.is_empty() {
            return;
        }
        // Those that ran out, or had to make room.
        let live = toast::live();
        let over: Vec<u64> = self.cards.posted.iter().map(|c| c.no).filter(|no| !live.contains(&no.to_string())).collect();
        self.cards.posted.retain(|c| !over.contains(&c.no));
        self.st.cards_left(|no| !over.contains(&no));

        let again = std::mem::take(&mut self.cards.stale);
        if again {
            *self.cards.clear.lock().unwrap() = view::clear_size(&self.gfx.shared);
            toast::configure(setup(self.motion));
            let corner = if self.st.cfg.bar.edge == Edge::Bottom { toast::CORNER_BOTTOM_RIGHT } else { toast::CORNER_TOP_RIGHT };
            toast::set_options(toast::Options { sound: false, corner: corner.into(), ..Default::default() });
        }
        let area = self.card_area();
        if self.cards.area != Some(area) {
            self.cards.area = Some(area);
            toast::set_area(area);
        }
        for s in steps(&self.cards.posted, &self.st.cards, again) {
            match s {
                Step::Close(no) => toast::close(&no.to_string()),
                Step::Post(no) => toast::post(self.card_note(no)),
                Step::Update(no) => toast::update(self.card_note(no)),
            }
        }
        self.cards.posted = self.st.cards.clone();
        if again {
            toast::refresh();
        }
    }
    fn card_note(&self, no: u64) -> toast::Note {
        self.st.card(no).map_or_else(Default::default, |c| note(&self.link, &self.gfx.shared, c, self.st.cfg.alerts.seconds))
    }
    /// They stay on the screen where the first one came out, and leave it to what is full screen.
    fn card_area(&mut self) -> toast::Area {
        let free = |id: isize| self.screen(id).is_some() && !self.full(id);
        let up = !self.cards.posted.is_empty() && free(self.cards.screen);
        let id = if up { Some(self.cards.screen) } else { Some(self.here()).filter(|id| free(*id)).or_else(|| self.screens.iter().map(|s| s.m.id).find(|id| free(*id))) };
        let Some(s) = id.and_then(|id| self.screen(id)) else { return toast::Area::Hidden };
        let r = crate::surface::px(layout::cards(self.st.cfg.bar.edge, s.ctx, &s.open()), s.scale);
        let (x, y) = (s.m.x + r.x as i32, s.m.y + r.y as i32);
        let area = toast::Area::At(Pixels { l: x, t: y, r: x + r.w as i32, b: y + r.h as i32 }, s.scale as f64);
        self.cards.screen = s.m.id;
        area
    }
    /// The stack has something to say.
    pub fn told(&mut self, t: Told) {
        match t {
            Told::Draw(no, face) => {
                self.cards.faces.insert(no, face);
                for s in &mut self.screens {
                    let _ = s.card_face(&self.st, self.motion, no, face);
                }
            }
            Told::Go(no, from, to, at_once) => {
                let (x, y) = ((to.x + to.w / 2.0) as i32, (to.y + to.h / 2.0) as i32);
                let on = |s: &crate::overlay::Overlay| x >= s.m.x && x < s.m.x + s.m.w && y >= s.m.y && y < s.m.y + s.m.h;
                // One that leaves does so where it is, even over the edge.
                let target = if to.o <= 0.0 { None } else { self.screens.iter().position(on) };
                let face = self.cards.faces.get(&no).copied().unwrap_or_default();
                for (n, s) in self.screens.iter_mut().enumerate() {
                    match target {
                        Some(t) if t != n => self.dirty |= if s.card_gone(no) { topic::CARDS } else { 0 },
                        _ => {
                            let went = s.card_go(&self.st, self.motion, no, face, (from, to), at_once, target.is_some());
                            self.dirty |= if went.unwrap_or(false) { topic::CARDS } else { 0 };
                        }
                    }
                }
            }
            Told::Order(list) => {
                for s in &mut self.screens {
                    s.card_order(&list);
                }
            }
            Told::Gone(no) => {
                self.cards.faces.remove(&no);
                for s in &mut self.screens {
                    s.card_gone(no);
                }
                self.dirty |= topic::CARDS;
            }
        }
    }
    /// Where a click on a card counts as coming from.
    pub fn card_place(&self, no: u64) -> crate::acts::At {
        let slot = crate::overlay::Slot::Card(no);
        let s = self.screens.iter().find(|s| s.surface(slot).is_some());
        let r = s.and_then(|s| s.surface(slot)).map_or_else(Rect::default, |s| s.rect);
        crate::acts::At { monitor: s.map_or(self.cards.screen, |s| s.m.id), slot, from: r, x: r.cx(), y: r.y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(no: u64, title: &str) -> Card {
        let note = smooth_platform::notify::Note { id: no as u32, app: "Mail".into(), aumid: String::new(), title: title.into(), body: String::new(), at: 0, face: None, link: None };
        Card { no, note, to: To::Sender, notice: None }
    }
    #[test]
    fn the_stack_is_told_only_what_changed() {
        let (a, b, c) = (card(1, "a"), card(2, "b"), card(3, "c"));
        let was = [a.clone(), b.clone()];
        assert_eq!(steps(&was, &was, false), []);
        assert_eq!(steps(&was, &[card(2, "other words"), c], false), [Step::Close(1), Step::Update(2), Step::Post(3)]);
        // Another font or language: all of them, but none starts its time again.
        assert_eq!(steps(&was, &was, true), [Step::Update(1), Step::Update(2)]);
        assert_eq!(steps(&was, &[], true), [Step::Close(1), Step::Close(2)]);
    }
    #[test]
    fn places_are_the_same_for_the_mouse_and_the_eye() {
        let r = |x, y, w, h| smooth_core::rect(x, y, w, h);
        let f = Face { no: 4, h: 94.0, close: r(332.0, 17.0, 28.0, 28.0), buttons: vec![r(62.0, 56.0, 80.0, 26.0)] };
        for k in [1.0, 1.25, 1.5, 1.71, 2.6] {
            let m = measured(Some(&f), (0.0, 0.0), k);
            assert_eq!((m.h, m.buttons.len()), (px(94.0, k), 1));
            for (a, b) in [(m.close, f.close), (m.buttons[0], f.buttons[0])] {
                let b = crate::surface::px(b, k as f32);
                assert!((a.l - b.x as i32).abs() <= 1 && (a.b - b.bottom() as i32).abs() <= 1, "{a:?} {b:?} at {k}");
            }
        }
        assert_eq!(measured(None, (120.0, 32.0), 1.5), toast::Measured { w: 180, h: 48, ..Default::default() });
    }
    #[test]
    fn the_stack_is_only_ours_and_makes_no_sound() {
        let c = setup(Motion::default());
        assert!(!c.share && !c.capture_exclude && !c.stripe && c.clear_all && c.max_actions == 3);
        assert_eq!(c.motion.duration.as_millis(), 420);
        assert!(setup(Motion { reduced: true, ..Default::default() }).motion.duration > Duration::ZERO);
        assert!(!toast::Options::default().confetti);
    }

    /// The windows of the stack, without any window.
    struct Mouse(Teller);
    impl toast::Surface for Mouse {
        fn work_area(&mut self, _: bool, old: Pixels) -> (Pixels, f64) {
            (old, 1.0)
        }
        fn body_lines(&mut self, _: &str, _: i32, _: f64) -> usize {
            unreachable!("the bar measures")
        }
        fn label_width(&mut self, _: &str, _: f64) -> Option<i32> {
            unreachable!("the bar measures")
        }
        fn create(&mut self, _: u64, _: &toast::Config, _: i32, _: i32) -> bool {
            true
        }
        fn draw(&mut self, look: &toast::Look) {
            toast::Painter::draw(&mut self.0, look)
        }
        fn place(&mut self, _: u64, _: i32, _: i32, _: i32, _: i32) {}
        fn restack(&mut self, keys: &[u64]) {
            toast::Painter::restack(&mut self.0, keys)
        }
        fn alpha(&mut self, _: u64, _: u8) {}
        fn show(&mut self, _: u64) {}
        fn destroy(&mut self, key: u64) {
            toast::Painter::remove(&mut self.0, key)
        }
        fn timer(&mut self, _: bool) {}
        fn frames(&mut self, _: bool) {}
        fn cursor(&mut self) -> Option<(i32, i32)> {
            None
        }
        fn reduce_motion(&mut self) -> bool {
            false
        }
        fn measure(&mut self, look: &toast::Look) -> Option<toast::Measured> {
            Some(toast::Painter::measure(&mut self.0, look))
        }
        fn glides(&self) -> bool {
            true
        }
        fn glide(&mut self, key: u64, g: &toast::Glide) {
            toast::Painter::glide(&mut self.0, key, g)
        }
    }

    /// The whole way of a card: from the state to the stack, from there to the glass, and a click back again. The
    /// screen is a made-up one far beside the real ones.
    #[test]
    fn a_card_comes_out_and_goes() {
        use crate::overlay::{Overlay, Slot};
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = smooth_compose::Gfx::new().unwrap();
        let _ = crate::win::register();
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let (mut st, motion) = (State::new(Default::default(), look), Motion::default());
        let m = smooth_platform::util::Monitor { id: 1, name: String::new(), x: -30000, y: -30000, w: 1920, h: 1080, scale: 1.25, primary: false };
        let mut screen = Overlay::new(&gfx, &st, &m).unwrap();
        let (link, rx) = Link::new(0);
        let clear = view::clear_size(&gfx.shared);
        let mut stack = Mouse(Teller { link: link.clone(), clear: Arc::new(Mutex::new(clear)), keys: HashMap::new() });
        let (engine, mut now) = (toast::Engine::new(), std::time::Instant::now());
        engine.configure(setup(motion));
        engine.set_options(toast::Options { corner: toast::CORNER_BOTTOM_RIGHT.into(), ..Default::default() });
        let area = crate::surface::px(layout::cards(Edge::Bottom, screen.ctx, &screen.open()), screen.scale);
        engine.set_area(toast::Area::At(Pixels { l: m.x, t: m.y, r: m.x + area.right() as i32, b: m.y + area.bottom() as i32 }, screen.scale as f64));

        let mut said = vec![];
        let hear = |st: &State, screen: &mut Overlay, said: &mut Vec<(u64, Tap)>| {
            let mut mien = HashMap::new();
            for m in rx.try_iter() {
                match m {
                    Msg::Card(Told::Draw(no, f)) => {
                        mien.insert(no, f);
                        screen.card_face(st, motion, no, f).unwrap();
                    }
                    Msg::Card(Told::Go(no, a, b, at_once)) => {
                        screen.card_go(st, motion, no, mien.get(&no).copied().unwrap_or_default(), (a, b), at_once, b.o > 0.0).unwrap();
                    }
                    Msg::Card(Told::Order(v)) => screen.card_order(&v),
                    Msg::Card(Told::Gone(no)) => assert!(screen.card_gone(no)),
                    Msg::Pressed(no, p) => said.push((no, p)),
                    _ => {}
                }
            }
        };
        let words = |id, title: &str| smooth_platform::notify::Note { id, app: "Mail".into(), aumid: String::new(), title: title.into(), body: String::new(), at: 0, face: None, link: None };
        for i in 0..5 {
            let no = st.show_card(words(0, &format!("Harbour {i}")), To::Sender);
            engine.post(note(&link, &gfx.shared, st.card(no).unwrap(), 6), now);
        }
        engine.sync(&mut stack, now);
        hear(&st, &mut screen, &mut said);
        // Three in full, in the corner beside the bar, the newest farthest out. The fourth lies in front of the last.
        assert_eq!(screen.cards().collect::<Vec<_>>(), [2, 3, 4, 5]);
        let r = |s: &Overlay, no| s.surface(Slot::Card(no)).unwrap().rect;
        let (w, h) = (1920.0 / 1.25, 1080.0 / 1.25);
        assert!((r(&screen, 5).right() - (w - layout::MARGIN)).abs() < 1.0 && r(&screen, 2).bottom() <= h - 54.0 - layout::MARGIN + 1.0);
        assert!((r(&screen, 4).y - r(&screen, 5).bottom() - layout::GAP).abs() < 1.0);
        // Pointing at one opens the stack, and there is the button for all of them.
        let k = engine.keys()[4];
        engine.mouse(&mut stack, k, toast::Mouse::Move, 100, 20, now);
        hear(&st, &mut screen, &mut said);
        assert_eq!(screen.cards().collect::<Vec<_>>(), [1, 2, 3, 4, 5, CLEAR]);
        assert!(r(&screen, CLEAR).bottom() < r(&screen, 5).y);
        // Other words need more room.
        st.cards[4].note.body = "One\nTwo".into();
        engine.update(note(&link, &gfx.shared, st.card(5).unwrap(), 6));
        engine.sync(&mut stack, now);
        hear(&st, &mut screen, &mut said);
        assert!(r(&screen, 5).h > r(&screen, 4).h);
        screen.restyle(&st, motion, true, None).unwrap();

        // The cross: the bar hears of it, and the glass goes when the stack is done with it.
        let close = view::face(&gfx.shared, st.card(5).unwrap()).close;
        let (x, y) = ((close.cx() * 1.25) as i32, (close.cy() * 1.25) as i32);
        engine.mouse(&mut stack, k, toast::Mouse::Move, x, y, now);
        engine.mouse(&mut stack, k, toast::Mouse::Down, x, y, now);
        engine.mouse(&mut stack, k, toast::Mouse::Up, x, y, now);
        engine.sync(&mut stack, now);
        for _ in 0..50 {
            if !said.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            hear(&st, &mut screen, &mut said);
        }
        assert_eq!(said, [(5, Tap::Dismiss)]);
        st.cards.pop();
        // Over a full screen the glass is gone at once. The cards are still there, for as long as they have time.
        engine.set_area(toast::Area::Hidden);
        for _ in 0..3 {
            now += Duration::from_secs(1);
            engine.sync(&mut stack, now);
            engine.frame(&mut stack, now);
        }
        hear(&st, &mut screen, &mut said);
        assert!(!screen.has_cards());
        assert_eq!(engine.notes().len(), 4);
    }
}
