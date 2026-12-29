//! Notification cards. `toast` keeps their stack: who is where, the way there, how long, the mouse. The bar
//! decides what comes out and what a click means, and draws the cards as glass of its own.
//!
//! `State::cards` says what is out. `App::stack` brings the stack in line with it after every change, and what
//! the stack has to say comes back as messages, so all drawing stays on the thread of the interface.
use crate::app::{App, Tick};
use crate::jobs::{Link, Msg};
use crate::layout;
use crate::state::*;
use crate::surface::Place;
use crate::views::cards::{self as view, Face};
use crate::views::topic;
use smooth_compose::painter::Shared;
use smooth_core::Rect;
use smooth_motion::Motion;
use smooth_platform::util::lock;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use toast::layout::{px, Part, Pose, Rect as Pixels};

/// The number of the button that takes all of them down. Cards count from 1.
pub const CLEAR: u64 = 0;
/// Seconds for the card about a new module.
const MEET: u32 = 30;
/// The least for what somebody who has just left the desk should still find.
const LONG: u32 = 20;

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
        let (w, h) = *lock(&self.clear);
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
    /// Where others had something out since the first card came, in pixels of the desktop. The place stays free until
    /// the last one has gone, so that the cards do not jump to and fro.
    guests: Vec<Rect>,
    /// It is time to look for more of those.
    pub look: bool,
    /// The look has changed, or what was drawn is lost.
    pub stale: bool,
    faces: HashMap<u64, Mien>,
}
impl Cards {
    pub fn new(link: &Link) -> Cards {
        let clear = Arc::new(Mutex::new((0.0, 0.0)));
        let teller = Teller { link: link.clone(), clear: clear.clone(), keys: HashMap::new() };
        toast::set_painter(move || Some(Box::new(teller)));
        Cards { clear, posted: vec![], area: None, screen: 0, guests: vec![], look: true, stale: true, faces: HashMap::new() }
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

/// The screen a card goes on, of those with whether the stack is there and has the card already. One that leaves does
/// so where it is, and one that is dragged runs over the edge.
fn screen_for(to: &Pose, screens: &[(bool, Pixels)]) -> Option<usize> {
    let (x, y) = ((to.x + to.w / 2.0) as i32, (to.y + to.h / 2.0) as i32);
    let there = || screens.iter().position(|s| s.0);
    (to.o > 0.0).then(|| there().or_else(|| screens.iter().position(|s| s.1.has(x, y)))).flatten()
}

/// The corner of the stack, in its own terms.
pub fn corner(st: &State) -> &'static str {
    match layout::card_side(st) {
        (true, true) => toast::CORNER_TOP_LEFT,
        (false, true) => toast::CORNER_TOP_RIGHT,
        (true, false) => toast::CORNER_BOTTOM_LEFT,
        (false, false) => toast::CORNER_BOTTOM_RIGHT,
    }
}
/// How long a card stays, if that many seconds are usual.
fn seconds(to: &To, usual: u32) -> u32 {
    match to {
        // Comes once and never again, so there is time to read it.
        To::Meet(_) => usual.max(MEET),
        To::Timer(_) | To::Event(_) => usual.max(LONG),
        _ => usual,
    }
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
        // Dismissing also takes the message off the list, in Windows and on the phone: too much for a slip of the finger.
        right_click_dismisses: false,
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
    let drawn = Arc::new(c.clone());
    let press = |p: Tap| {
        let (link, drawn) = (link.clone(), drawn.clone());
        move || link.send(Msg::Pressed(drawn.clone(), p))
    };
    let title = [&c.note.title, &c.note.app].into_iter().find(|t| !t.trim().is_empty()).map_or(smooth_core::APP, |t| t.as_str());
    toast::Note {
        id: c.no.to_string(),
        title: title.into(),
        body: c.note.body.clone(),
        silent: true,
        expire: Duration::from_secs(seconds as u64),
        actions: c.labels().iter().enumerate().map(|(i, l)| toast::Action::new(l, press(Tap::Button(i)))).collect(),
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
            self.cards.guests.clear();
            self.cards.look = true;
            return;
        }
        // Not under the pointer: nothing moves away from it.
        if self.cards.look && self.cards.faces.values().all(|f| f.hot.is_none()) {
            for g in smooth_platform::wins::corner_guests(std::process::id()) {
                if !self.cards.guests.contains(&g) {
                    self.cards.guests.push(g);
                }
            }
        }
        self.cards.look = false;
        self.after(Tick::Guests, 200);
        // Those that ran out, or had to make room.
        let live = toast::live();
        let over: Vec<u64> = self.cards.posted.iter().map(|c| c.no).filter(|no| !live.contains(&no.to_string())).collect();
        // Taken down together with the others, it has nothing to ring for any more.
        if self.cards.posted.iter().any(|c| matches!(c.to, To::Timer(_)) && over.contains(&c.no)) {
            smooth_platform::audio::ring(false);
        }
        self.cards.posted.retain(|c| !over.contains(&c.no));
        self.st.cards_left(|no| !over.contains(&no));

        let again = std::mem::take(&mut self.cards.stale);
        if again {
            *lock(&self.cards.clear) = view::clear_size(&self.gfx.shared);
            toast::configure(setup(self.motion));
            toast::set_options(toast::Options { sound: false, corner: corner(&self.st).into(), ..Default::default() });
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
        self.st.card(no).map_or_else(Default::default, |c| note(&self.link, &self.gfx.shared, c, seconds(&c.to, self.st.cfg.alerts.seconds)))
    }
    /// They stay on the screen where the first one came out, and leave it to what is full screen, unless they are wanted
    /// there too.
    fn card_area(&mut self) -> toast::Area {
        let free = |id: isize| self.screen(id).is_some() && (self.st.cfg.alerts.over_full || !self.full(id));
        let up = !self.cards.posted.is_empty() && free(self.cards.screen);
        let id =
            if up { Some(self.cards.screen) } else { Some(self.st.told_on.unwrap_or_else(|| self.here())).filter(|id| free(*id)).or_else(|| self.screens.iter().map(|s| s.m.id).find(|id| free(*id))) };
        let Some(s) = id.and_then(|id| self.screen(id)) else { return toast::Area::Hidden };
        let here = |g: &Rect| g.offset(-s.m.x as f32, -s.m.y as f32).scale(1.0 / s.scale);
        let mut taken = layout::at_the_corner(&self.st, s.ctx, self.cards.guests.iter().map(here));
        taken.extend(s.open());
        let r = crate::surface::px(layout::cards(&self.st, s.ctx, &taken), s.scale);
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
                let home = |s: &crate::overlay::Overlay| s.m.id == self.cards.screen && s.card_spot(no).is_some();
                let whole = |s: &crate::overlay::Overlay| Pixels { l: s.m.x, t: s.m.y, r: s.m.x + s.m.w, b: s.m.y + s.m.h };
                let target = screen_for(&to, &self.screens.iter().map(|s| (home(s), whole(s))).collect::<Vec<_>>());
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
    /// Where a click on a card counts as coming from. The card may be on its way out by now, or gone.
    pub fn card_place(&self, no: u64) -> crate::acts::At {
        let slot = crate::overlay::Slot::Card(no);
        let there = self.screens.iter().find_map(|s| Some((s.m.id, s.card_spot(no)?)));
        let corner = || self.screen(self.cards.screen).or(self.screens.first()).map(|s| (s.m.id, layout::card_corner(&self.st, s.ctx)));
        let (monitor, r) = there.or_else(corner).unwrap_or_default();
        crate::acts::At { monitor, slot, from: r, x: r.cx(), y: r.y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(no: u64, title: &str) -> Card {
        let note = smooth_platform::notify::Note {
            id: no as u32,
            app: "Mail".into(),
            aumid: String::new(),
            title: title.into(),
            body: String::new(),
            at: 0,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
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
    fn a_card_that_is_dragged_stays_on_its_screen() {
        let two = |a, b| [(a, Pixels { l: 0, t: 0, r: 1920, b: 1080 }), (b, Pixels { l: 1920, t: 0, r: 3840, b: 1080 })];
        let to = |x: f64, o: f64| Pose { x, y: 900.0, w: 372.0, h: 94.0, o };
        // A new one goes where it ends up, also if the stack has moved to another screen.
        assert_eq!(screen_for(&to(1540.0, 1.0), &two(false, false)), Some(0));
        assert_eq!(screen_for(&to(3460.0, 1.0), &two(false, false)), Some(1));
        // Most of it is over the edge already.
        assert_eq!(screen_for(&to(1800.0, 0.4), &two(true, false)), Some(0));
        assert_eq!(screen_for(&to(1800.0, 0.0), &two(true, false)), None);
        assert_eq!(screen_for(&to(9000.0, 1.0), &two(false, false)), None);
    }
    #[test]
    fn a_click_is_what_the_card_said_when_it_was_drawn() {
        use smooth_core::ext::{at, read, News};
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.ext.hear(News::On([("mail".to_string(), "Mail".to_string())].into()));
        let hear = |st: &mut State, buttons: [&str; 2], open: &str| {
            let b = buttons.map(|b| serde_json::json!({ "label": b, "action": { "command": b } }));
            let item = serde_json::json!({ "item": "notice", "source": "Mail", "title": "Harbour", "time": 5000, "show": "card", "buttons": b, "action": { "command": open }, "dismiss": { "command": "hide" } });
            st.ext.hear(News::Items("mail".into(), read(&serde_json::json!({ "n": item }))));
            st.hear_notices(Some("mail"), 5000);
        };
        let n = at("mail", "n");
        hear(&mut st, ["accept", "decline"], "calendar");
        let no = st.show_card(as_note(st.notice(&n).unwrap()), To::Notice(n.clone()));
        let (link, rx) = Link::new(0);
        let out = note(&link, &smooth_compose::Gfx::fonts().unwrap(), st.card(no).unwrap(), 6);
        // Other buttons are on their way when the click comes.
        hear(&mut st, ["open", "delete"], "folder");
        assert_eq!(st.card(no).unwrap().buttons()[1].label, "delete");
        (out.actions[1].run.as_ref().unwrap())();
        (out.on_click.as_ref().unwrap())();
        let said: Vec<_> = rx.try_iter().filter_map(|m| if let Msg::Pressed(c, p) = m { st.pressed(&c, p) } else { None }).collect();
        assert!(matches!(&said[..], [Act::Notice(_, Some(a)), Act::Notice(_, Some(b))] if a.command == "decline" && b.command == "calendar"));
    }
    #[test]
    fn the_button_of_a_timer_can_be_pressed() {
        let c = Card { to: To::Timer(false), ..card(1, "Time is up") };
        let (link, rx) = Link::new(0);
        let out = note(&link, &smooth_compose::Gfx::fonts().unwrap(), &c, 20);
        assert_eq!(out.actions.len(), 1);
        (out.actions[0].run.as_ref().unwrap())();
        assert!(matches!(rx.try_recv(), Ok(Msg::Pressed(c, Tap::Button(0))) if c.no == 1));
    }
    #[test]
    fn what_begins_or_ends_stays_long_enough_to_be_found() {
        let of = |to| [seconds(&to, 6), seconds(&to, 45)];
        assert_eq!([of(To::Sender), of(To::Timer(true)), of(To::Event(None)), of(To::Meet("mail".into()))], [[6, 45], [20, 45], [20, 45], [30, 45]]);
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
        let mut screen = Overlay::new(&gfx, &st, &m, false, false).unwrap();
        let (link, rx) = Link::new(0);
        let clear = view::clear_size(&gfx.shared);
        let mut stack = Mouse(Teller { link: link.clone(), clear: Arc::new(Mutex::new(clear)), keys: HashMap::new() });
        let (engine, mut now) = (toast::Engine::new(), std::time::Instant::now());
        engine.configure(setup(motion));
        engine.set_options(toast::Options { corner: toast::CORNER_BOTTOM_RIGHT.into(), ..Default::default() });
        let area = crate::surface::px(layout::cards(&st, screen.ctx, &screen.open()), screen.scale);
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
                    Msg::Pressed(c, p) => said.push((c.no, p)),
                    _ => {}
                }
            }
        };
        let words = |id, title: &str| smooth_platform::notify::Note {
            id,
            app: "Mail".into(),
            aumid: String::new(),
            title: title.into(),
            body: String::new(),
            at: 0,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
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
        let stood = r(&screen, 5);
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
        // It is leaving, and what the click asks for still comes up at the place where it was.
        assert!(screen.surface(Slot::Card(5)).is_none());
        assert_eq!(screen.card_spot(5), Some(stood));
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
