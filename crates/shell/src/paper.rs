//! The page of a mail among the parts of a panel. The view says where it goes, [`crate::surface`] hangs it there, and [`Pages`] brings it:
//! the HTML and its pictures from the module, the picture of it from the browser of Windows.
//!
//! One page at a time. It belongs to what was asked for and to one asking, and answers to an earlier one are dropped. So there is never the
//! wrong mail, in whatever order things open, close and arrive.
use mantel_protocol::item::Action;
use mantel_protocol::page::PageAsk;
use mantel_protocol::{Outcome, Value};
use smooth_compose::glass::fade;
use smooth_core::color::Color;
use smooth_core::ext::Ask;
use smooth_core::page::{Look, PicturePieces, Pieces, Then};
use smooth_core::Rect;
use smooth_platform::webview::{Place, Told, Web};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use windows::UI::Composition::{Compositor, ContainerVisual};

/// Its corners, as those of the cards in a panel.
pub const RADIUS: f32 = 14.0;
/// What a page takes at least while it loads. Most are higher, so what is below and what was clicked stay about where they are.
pub const ROOM: f32 = 360.0;
/// So many pictures of a page are asked for at a time. All at once could be more than the pipe to the module holds, and that would cut it.
const LINES: usize = 6;
/// Under the pointer. A page can be white and black in the same place, whatever the bar looks like, so this is seen on both.
pub const GLOW: Color = Color { r: 0.5, g: 0.5, b: 0.5, a: 0.25 };
/// Where the keyboard is, with [`HALO`] around it for a dark ground.
pub const RING: Color = Color { r: 0.09, g: 0.09, b: 0.10, a: 1.0 };
pub const HALO: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };

/// What a page is known by.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub module: String,
    pub page: Action,
}
impl Key {
    pub fn is(&self, module: &str, page: &Action) -> bool {
        self.module == module && self.page == *page
    }
    fn ask(&self, what: &PageAsk) -> Option<Ask> {
        Some(Ask { module: self.module.clone(), label: String::new(), command: self.page.command.clone(), input: what.input(&self.page)? })
    }
    /// The person wants its pictures from the web.
    fn web(&self) -> bool {
        self.page.input.get("pictures") == Some(&Value::Bool(true))
    }
    /// The same but for the pictures.
    fn same_mail(&self, o: &Key) -> bool {
        let bare = |k: &Key| {
            let mut a = k.page.clone();
            if let Some(i) = a.input.as_object_mut() {
                i.remove("pictures");
            }
            a
        };
        self.module == o.module && bare(self) == bare(o)
    }
}

/// What a view declares: this page goes there.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub key: Key,
    pub r: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// So much room is kept, because the same mail was there before.
    Loading(f32),
    There(Look),
    /// Its text is shown.
    Failed,
}
/// The page that is shown or on its way.
pub struct Paper {
    pub key: Key,
    asking: u64,
    pub stage: Stage,
    /// The browser paints into this. A new one for each asking.
    pub visual: ContainerVisual,
}
/// A visual that goes takes everything in it with it, for good, and the browser needs what it paints into for the next page.
impl Drop for Paper {
    fn drop(&mut self) {
        let _ = self.visual.Children().and_then(|c| c.RemoveAll());
    }
}
impl Paper {
    #[cfg(test)]
    pub fn made(gfx: &smooth_compose::Gfx, key: Key, stage: Stage) -> Paper {
        Paper { key, asking: 0, stage, visual: gfx.compositor.CreateContainerVisual().unwrap() }
    }
    pub fn high(&self) -> f32 {
        match &self.stage {
            Stage::There(l) => l.high,
            Stage::Loading(h) => h.max(ROOM),
            Stage::Failed => 0.0,
        }
    }
}

/// A page that can be seen now.
pub struct Wanted {
    pub key: Key,
    pub window: isize,
    pub scale: f32,
    /// In dots.
    pub wide: i32,
}

/// Who fetches it. The answers come to [`Pages::hear`].
pub trait Fetch {
    /// Gives the number to stop it with. None: there is nobody to ask, which is told like every other end.
    fn page(&self, ask: Ask, asking: u64, picture: Option<u64>) -> Option<u64>;
    fn stop(&self, call: u64);
}
/// Who paints it: [`Web`], or a test.
pub trait Browser {
    fn show(&mut self, place: Place, html: &str, web: bool) -> Option<u64>;
    fn answer(&mut self, ask: u64, picture: Option<&[u8]>);
    fn tell(&mut self) -> Option<Told>;
    fn due(&self) -> Option<Instant>;
    fn seen(&mut self, yes: bool) -> bool;
    /// No page would be shown now.
    fn none(&self) -> bool;
    fn close(&mut self);
    fn end(self: Box<Self>);
}
impl Browser for Web {
    fn none(&self) -> bool {
        Web::none(self)
    }
    fn show(&mut self, place: Place, html: &str, web: bool) -> Option<u64> {
        Web::show(self, place, html, web)
    }
    fn answer(&mut self, ask: u64, picture: Option<&[u8]>) {
        Web::answer(self, ask, picture)
    }
    fn tell(&mut self) -> Option<Told> {
        Web::tell(self)
    }
    fn due(&self) -> Option<Instant> {
        Web::due(self)
    }
    fn seen(&mut self, yes: bool) -> bool {
        Web::seen(self, yes)
    }
    fn close(&mut self) {
        Web::close(self)
    }
    fn end(self: Box<Self>) {
        Web::end(*self)
    }
}

struct Picture {
    name: String,
    /// It has one of the [`LINES`]. The others wait for one.
    asked: bool,
    call: Option<u64>,
    pieces: PicturePieces,
}

pub struct Pages {
    /// None once the bar ends.
    web: Option<Box<dyn Browser>>,
    askings: u64,
    place: Option<(isize, f32, i32)>,
    seen: bool,
    /// The panel has closed, and until then it is still fading out with the page in it.
    fades: Option<Instant>,
    call: Option<u64>,
    pieces: Pieces,
    /// The number the browser has for it.
    number: Option<u64>,
    /// On their way or waiting, by the number the browser has for each.
    pictures: BTreeMap<u64, Picture>,
    /// The module closes a mail nobody sees, so a picture that failed then may be a good one, and the browser asks only once.
    holes: bool,
}
impl Pages {
    /// Pictures are on their way.
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        !self.pictures.is_empty()
    }
    pub fn new(web: impl Browser + 'static) -> Pages {
        Pages { web: Some(Box::new(web)), askings: 0, place: None, seen: false, fades: None, call: None, pieces: Pieces::default(), number: None, pictures: BTreeMap::new(), holes: false }
    }

    /// After every painting: this page can be seen, or none. True if there is something else to paint now. `out`: how long a panel takes to
    /// fade out.
    pub fn want(&mut self, paper: &mut Option<Paper>, core: &dyn Fetch, c: &Compositor, wanted: Option<Wanted>, out: Duration) -> bool {
        let Some(w) = wanted else {
            if std::mem::replace(&mut self.seen, false) {
                // One that is there stays for a while, in case the person comes back.
                if paper.as_ref().is_some_and(|p| matches!(p.stage, Stage::There(_))) {
                    self.fades = Some(Instant::now() + out);
                } else {
                    if let Some(b) = &mut self.web {
                        b.seen(false);
                    }
                    self.drop_calls(core);
                    *paper = None;
                }
            }
            return false;
        };
        let place = Some((w.window, w.scale, w.wide));
        let was = std::mem::replace(&mut self.seen, true);
        self.fades = None;
        if let Some(p) = paper.as_ref().filter(|p| p.key == w.key && self.place == place) {
            let whole = self.pictures.is_empty() && !self.holes;
            let mut back = || whole && matches!(p.stage, Stage::There(_)) && self.web.as_mut().is_some_and(|b| b.seen(true));
            if was || back() {
                return false;
            }
        }
        self.drop_calls(core);
        if let Some(b) = &mut self.web {
            b.seen(false);
        }
        let high = paper.as_ref().filter(|p| p.key.same_mail(&w.key)).map_or(0.0, |p| if p.stage == Stage::Failed { 0.0 } else { p.high() });
        self.askings += 1;
        self.holes = false;
        self.place = place;
        *paper = c.CreateContainerVisual().ok().map(|visual| Paper { key: w.key, asking: self.askings, stage: Stage::Loading(high), visual });
        if let Some(p) = paper {
            if self.web.as_ref().is_none_or(|b| b.none()) || !self.ask(p, core, 0) {
                p.stage = Stage::Failed;
            }
        }
        true
    }
    fn ask(&mut self, p: &Paper, core: &dyn Fetch, from: u64) -> bool {
        let Some(ask) = p.key.ask(&PageAsk { part: None, from }) else { return false };
        self.call = core.page(ask, p.asking, None);
        true
    }
    fn ask_picture(&mut self, p: &Paper, core: &dyn Fetch, n: u64, from: u64) {
        let Some(i) = self.pictures.get_mut(&n) else { return };
        match p.key.ask(&PageAsk { part: Some(i.name.clone()), from }) {
            Some(ask) => i.call = core.page(ask, p.asking, Some(n)),
            None => self.give(n, false),
        }
    }
    /// The pictures that wait, as far as there are lines for them.
    fn ask_pictures(&mut self, p: &Paper, core: &dyn Fetch) {
        while self.pictures.values().filter(|i| i.asked).count() < LINES {
            let Some((&n, i)) = self.pictures.iter_mut().find(|(_, i)| !i.asked) else { break };
            i.asked = true;
            self.ask_picture(p, core, n, 0);
        }
    }
    /// The browser gets the picture, or hears that there is none.
    fn give(&mut self, n: u64, good: bool) {
        self.holes |= !good && !self.seen;
        if let (Some(i), Some(b)) = (self.pictures.remove(&n), &mut self.web) {
            b.answer(n, good.then_some(&i.pieces.bytes));
        }
    }

    /// The module has answered. True if there is something else to paint now.
    pub fn hear(&mut self, paper: &mut Option<Paper>, core: &dyn Fetch, asking: u64, picture: Option<u64>, o: Outcome) -> bool {
        let Some(p) = paper.as_mut().filter(|p| p.asking == asking) else { return false };
        let value = if let Outcome::Ok { value } = o { Some(value) } else { None };
        if let Some(n) = picture {
            let Some(i) = self.pictures.get_mut(&n) else { return false };
            i.call = None;
            match value.and_then(|v| serde_json::from_value(v).ok()).map_or(Then::Bad, |v| i.pieces.add(v)) {
                Then::From(from) => self.ask_picture(p, core, n, from),
                then => self.give(n, then == Then::Whole),
            }
            self.ask_pictures(p, core);
            return false;
        }
        self.call = None;
        if !matches!(p.stage, Stage::Loading(_)) {
            return false;
        }
        let going = match value.and_then(|v| serde_json::from_value(v).ok()).map_or(Then::Bad, |v| self.pieces.add(v)) {
            Then::From(from) => self.ask(p, core, from),
            Then::Whole => {
                let html = std::mem::take(&mut self.pieces).html;
                self.number = match (&mut self.web, self.place) {
                    (Some(b), Some((window, scale, wide))) => b.show(Place { window, visual: p.visual.clone(), scale, wide }, &html, p.key.web()),
                    _ => None,
                };
                self.number.is_some()
            }
            Then::Bad => false,
        };
        if !going {
            p.stage = Stage::Failed;
        }
        !going
    }

    /// In every turn of the message loop. True if there is something else to paint now. `time`: how long a page takes to appear.
    pub fn turn(&mut self, paper: &mut Option<Paper>, core: &dyn Fetch, time: Duration) -> bool {
        let mut changed = false;
        if self.fades.take_if(|t| *t <= Instant::now()).is_some() {
            if let Some(b) = &mut self.web {
                b.seen(false);
            }
        }
        while let Some(t) = self.web.as_mut().and_then(|b| b.tell()) {
            let of = |n: u64| self.number == Some(n);
            match (t, paper.as_mut()) {
                (Told::Look { page, look }, Some(p)) if of(page) => {
                    if !matches!(p.stage, Stage::There(_)) {
                        let _ = fade(&p.visual, Some(0.0), 1.0, time, Duration::ZERO);
                    }
                    p.stage = Stage::There(look);
                    changed = true;
                }
                (Told::Failed { page, .. }, Some(p)) if of(page) => {
                    p.stage = Stage::Failed;
                    self.number = None;
                    self.drop_calls(core);
                    changed = true;
                }
                (Told::Picture { page, ask, name }, Some(p)) if of(page) => {
                    self.pictures.insert(ask, Picture { name, asked: false, call: None, pieces: PicturePieces::default() });
                    self.ask_pictures(p, core);
                }
                (Told::Picture { ask, .. }, _) => {
                    if let Some(b) = &mut self.web {
                        b.answer(ask, None);
                    }
                }
                _ => {}
            }
        }
        changed
    }
    /// When [`Pages::turn`] has something to do again although nothing wakes it.
    pub fn due(&self) -> Option<Instant> {
        self.web.as_ref().and_then(|b| b.due()).into_iter().chain(self.fades).min()
    }

    /// Nobody waits for any of it any more.
    fn drop_calls(&mut self, core: &dyn Fetch) {
        for call in self.call.take().into_iter().chain(self.pictures.values().filter_map(|i| i.call)) {
            core.stop(call);
        }
        self.pictures.clear();
        self.pieces = Pieces::default();
    }
    /// Before the windows go.
    pub fn close(&mut self, paper: &mut Option<Paper>, core: &dyn Fetch) {
        self.drop_calls(core);
        if let Some(b) = &mut self.web {
            b.close();
        }
        (*paper, self.number, self.place, self.seen, self.fades) = (None, None, None, false, None);
    }
    /// The bar ends.
    pub fn end(&mut self, paper: &mut Option<Paper>, core: &dyn Fetch) {
        self.close(paper, core);
        if let Some(b) = self.web.take() {
            b.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;
    use smooth_compose::Gfx;
    use smooth_core::rect;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use windows::Win32::System::WinRT::*;

    /// What was asked for and what was stopped.
    #[derive(Default)]
    struct Module {
        asked: RefCell<Vec<(Value, u64, Option<u64>)>>,
        stopped: RefCell<Vec<u64>>,
    }
    impl Fetch for Module {
        fn page(&self, ask: Ask, asking: u64, picture: Option<u64>) -> Option<u64> {
            let mut a = self.asked.borrow_mut();
            a.push((ask.input, asking, picture));
            Some(a.len() as u64)
        }
        fn stop(&self, call: u64) {
            self.stopped.borrow_mut().push(call);
        }
    }
    /// A browser that does as it is told.
    #[derive(Default)]
    struct Said {
        shown: Vec<(String, bool)>,
        tells: VecDeque<Told>,
        answers: Vec<(u64, Option<usize>)>,
        seen: Vec<bool>,
        /// There is a page that can be seen.
        has: bool,
        /// It gives no page.
        none: bool,
        closed: usize,
    }
    struct Fake(Rc<RefCell<Said>>);
    impl Browser for Fake {
        fn show(&mut self, _: Place, html: &str, web: bool) -> Option<u64> {
            let mut s = self.0.borrow_mut();
            s.has = false;
            s.shown.push((html.into(), web));
            (!s.none).then_some(s.shown.len() as u64)
        }
        fn answer(&mut self, ask: u64, picture: Option<&[u8]>) {
            self.0.borrow_mut().answers.push((ask, picture.map(<[u8]>::len)));
        }
        fn tell(&mut self) -> Option<Told> {
            let mut s = self.0.borrow_mut();
            let t = s.tells.pop_front();
            s.has |= matches!(t, Some(Told::Look { .. }));
            t
        }
        fn due(&self) -> Option<Instant> {
            None
        }
        fn seen(&mut self, yes: bool) -> bool {
            let mut s = self.0.borrow_mut();
            s.seen.push(yes);
            yes && s.has
        }
        fn none(&self) -> bool {
            self.0.borrow().none
        }
        fn close(&mut self) {
            let mut s = self.0.borrow_mut();
            (s.has, s.closed) = (false, s.closed + 1);
        }
        fn end(self: Box<Self>) {}
    }

    const OUT: Duration = Duration::from_millis(60);
    struct Bench {
        gfx: Rc<Gfx>,
        web: Rc<RefCell<Said>>,
        core: Module,
        pages: Pages,
        paper: Option<Paper>,
        _queue: windows::System::DispatcherQueueController,
    }
    impl Bench {
        fn new() -> Bench {
            // SAFETY: once, for the thread of the test. The queue lives as long as what needs it.
            let queue = unsafe {
                let _ = RoInitialize(RO_INIT_SINGLETHREADED);
                CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
            };
            let web = Rc::new(RefCell::new(Said::default()));
            Bench { gfx: Gfx::new().unwrap(), pages: Pages::new(Fake(web.clone())), web, core: Module::default(), paper: None, _queue: queue }
        }
        /// The panel shows this mail, or none.
        fn on(&mut self, id: Option<&str>, pictures: bool) -> bool {
            let key = |id: &str| {
                let mut input = json!({ "id": id });
                if pictures {
                    input["pictures"] = json!(true);
                }
                Key { module: "demo".into(), page: Action::with("read_page", input) }
            };
            self.pages.want(&mut self.paper, &self.core, &self.gfx.compositor, id.map(|i| Wanted { key: key(i), window: 1, scale: 1.0, wide: 528 }), OUT)
        }
        fn hear(&mut self, asking: u64, picture: Option<u64>, value: Value) -> bool {
            self.pages.hear(&mut self.paper, &self.core, asking, picture, Outcome::ok(value))
        }
        fn tell(&mut self, t: Told) -> bool {
            self.web.borrow_mut().tells.push_back(t);
            self.pages.turn(&mut self.paper, &self.core, Duration::ZERO)
        }
        fn stage(&self) -> Option<&Stage> {
            self.paper.as_ref().map(|p| &p.stage)
        }
        fn asked(&self) -> Vec<(Value, u64, Option<u64>)> {
            std::mem::take(&mut self.core.asked.borrow_mut())
        }
    }
    fn look(high: f32) -> Look {
        Look {
            high,
            cut: false,
            side: false,
            links: vec![smooth_core::page::Link { link: "https://harbour.example/".into(), site: "harbour.example".into(), label: "Plan".into(), spots: vec![rect(1.0, 2.0, 30.0, 20.0)] }],
        }
    }

    #[test]
    fn a_page_comes_in_pieces_with_its_pictures() {
        let mut b = Bench::new();
        assert!(b.on(Some("a"), false) && b.stage() == Some(&Stage::Loading(0.0)));
        assert_eq!(b.asked(), [(json!({ "id": "a", "from": 0 }), 1, None)]);
        assert!(!b.on(Some("a"), false) && b.asked().is_empty(), "once is enough");
        assert!(!b.hear(1, None, json!({ "html": "<p>Tide", "next": 7 })));
        assert_eq!(b.asked(), [(json!({ "id": "a", "from": 7 }), 1, None)]);
        assert!(!b.hear(1, None, json!({ "html": " tables" })) && b.stage() == Some(&Stage::Loading(0.0)));
        assert_eq!(b.web.borrow().shown, [("<p>Tide tables".to_string(), false)]);
        // Pictures, one of them in two pieces, one that is not there, and one of a page before.
        for (page, ask) in [(1, 5), (1, 6), (0, 7)] {
            assert!(!b.tell(Told::Picture { page, ask, name: format!("cid:{ask}") }));
        }
        assert_eq!(b.asked(), [(json!({ "id": "a", "part": "cid:5", "from": 0 }), 1, Some(5)), (json!({ "id": "a", "part": "cid:6", "from": 0 }), 1, Some(6))]);
        assert!(!b.hear(1, Some(5), json!({ "type": "image/png", "data": "AAAA", "next": 3 })));
        assert_eq!(b.asked(), [(json!({ "id": "a", "part": "cid:5", "from": 3 }), 1, Some(5))]);
        b.hear(1, Some(5), json!({ "type": "image/png", "data": "AAA=" }));
        b.hear(1, Some(6), json!("no picture"));
        assert_eq!(b.web.borrow().answers, [(7, None), (5, Some(5)), (6, None)]);
        assert!(b.tell(Told::Look { page: 1, look: look(900.0) }) && b.stage() == Some(&Stage::There(look(900.0))));

        // Now with those of the web. Its room is kept, so nothing jumps.
        assert!(b.on(Some("a"), true) && b.stage() == Some(&Stage::Loading(900.0)));
        assert_eq!(b.asked(), [(json!({ "id": "a", "pictures": true, "from": 0 }), 2, None)]);
        b.hear(2, None, json!({ "html": "<p>Tide" }));
        assert_eq!(b.web.borrow().shown[1], ("<p>Tide".to_string(), true));
    }

    #[test]
    fn a_few_pictures_at_a_time() {
        let mut b = Bench::new();
        b.on(Some("a"), false);
        b.hear(1, None, json!({ "html": "a" }));
        b.asked();
        for ask in 0..20 {
            b.tell(Told::Picture { page: 1, ask, name: format!("cid:{ask}") });
        }
        let which = |b: &Bench| b.asked().iter().map(|a| a.2.unwrap()).collect::<Vec<_>>();
        assert_eq!(which(&b), [0, 1, 2, 3, 4, 5]);
        // One in pieces keeps its line, and one that ends, well or not, leaves it to the next.
        b.hear(1, Some(3), json!({ "type": "image/png", "data": "AAAA", "next": 3 }));
        assert_eq!(which(&b), [3]);
        b.hear(1, Some(3), json!({ "type": "image/png", "data": "AAAA" }));
        b.hear(1, Some(0), json!("no picture"));
        assert_eq!(which(&b), [6, 7]);
        for n in [1, 2].into_iter().chain(4..20) {
            b.hear(1, Some(n), json!({ "type": "image/png", "data": "AAAA" }));
        }
        assert!(!b.pages.waits() && b.web.borrow().answers.len() == 20);
        // Those that wait go with the page.
        for ask in 20..30 {
            b.tell(Told::Picture { page: 1, ask, name: format!("cid:{ask}") });
        }
        b.asked();
        b.on(Some("b"), false);
        assert!(!b.pages.waits() && b.core.stopped.borrow().len() == 6 && b.asked().len() == 1);
    }

    #[test]
    fn a_mail_closed_before_its_pictures_came_is_loaded_anew() {
        for late in [false, true] {
            let mut b = Bench::new();
            b.on(Some("a"), false);
            b.hear(1, None, json!({ "html": "a" }));
            b.tell(Told::Look { page: 1, look: look(300.0) });
            b.tell(Told::Picture { page: 1, ask: 1, name: "cid:1".into() });
            b.on(None, false);
            // The module has closed the mail, and says so before or after it is opened again.
            if !late {
                b.hear(1, Some(1), json!("not open"));
            }
            assert!(b.on(Some("a"), false) && b.stage() == Some(&Stage::Loading(300.0)), "late: {late}");
            b.hear(1, Some(1), json!("not open"));
            b.hear(2, None, json!({ "html": "a" }));
            b.tell(Told::Look { page: 2, look: look(300.0) });
            // One that is really missing is no reason to load it again and again.
            b.tell(Told::Picture { page: 2, ask: 2, name: "cid:2".into() });
            b.hear(2, Some(2), json!("no picture"));
            b.on(None, false);
            assert!(!b.on(Some("a"), false), "late: {late}");
        }
    }

    #[test]
    fn an_answer_to_another_mail_is_dropped() {
        let mut b = Bench::new();
        b.on(Some("a"), false);
        b.on(Some("b"), false);
        assert_eq!(*b.core.stopped.borrow(), [1]);
        assert!(!b.hear(1, None, json!({ "html": "a" })) && b.web.borrow().shown.is_empty(), "the first one comes late");
        b.hear(2, None, json!({ "html": "b" }));
        b.tell(Told::Picture { page: 1, ask: 4, name: "cid:x".into() });
        // The next one, while the browser still works on that.
        b.on(Some("c"), false);
        assert_eq!(b.stage(), Some(&Stage::Loading(0.0)));
        assert!(!b.hear(2, Some(4), json!({ "type": "image/png", "data": "AAAA" })) && b.web.borrow().answers.is_empty());
        b.hear(3, None, json!({ "html": "c" }));
        assert!(!b.tell(Told::Look { page: 1, look: look(100.0) }) && b.stage() == Some(&Stage::Loading(0.0)), "the look of the one before");
        assert!(b.tell(Told::Look { page: 2, look: look(200.0) }) && b.stage() == Some(&Stage::There(look(200.0))));
        // Back to the list and to the same mail: it is still there, and nobody is asked.
        b.asked();
        b.on(None, false);
        assert!(!b.on(Some("c"), false) && b.asked().is_empty() && b.stage() == Some(&Stage::There(look(200.0))));
        // To another one meanwhile, and back: it is asked for anew.
        b.on(None, false);
        assert!(b.on(Some("a"), false) && b.on(Some("c"), false));
        assert_eq!(b.asked().last().unwrap().1, 5);
    }

    #[test]
    fn a_page_that_cannot_come_is_not_waited_for() {
        let mut b = Bench::new();
        let failed = |b: &Bench| b.stage() == Some(&Stage::Failed);
        b.on(Some("a"), false);
        assert!(b.pages.hear(&mut b.paper, &b.core, 1, None, Outcome::failed("no_answer", "x")) && failed(&b));
        assert!(!b.on(Some("a"), false) && failed(&b), "not again while the mail is open");
        b.on(None, false);
        assert!(b.on(Some("a"), false) && !failed(&b), "but when it is opened again");
        assert!(b.hear(2, None, json!({ "html": "x", "next": 0 })) && failed(&b), "it does not go on");
        b.on(Some("b"), false);
        b.hear(3, None, json!({ "html": "b" }));
        assert!(b.tell(Told::Failed { page: 1, why: "x" }) && failed(&b));
        // A module whose own input is in the way.
        let odd = Key { module: "demo".into(), page: Action::with("read_page", json!({ "from": 1 })) };
        assert!(b.pages.want(&mut b.paper, &b.core, &b.gfx.compositor, Some(Wanted { key: odd, window: 1, scale: 1.0, wide: 528 }), OUT) && failed(&b));
        // The browser is found missing while the mail is on its way, and the next one is not even asked for.
        b.on(Some("c"), false);
        b.web.borrow_mut().none = true;
        let asking = b.pages.askings;
        assert!(b.hear(asking, None, json!({ "html": "c" })) && failed(&b));
        b.asked();
        b.on(Some("d"), false);
        assert!(failed(&b) && b.asked().is_empty());
        // It has come back.
        b.web.borrow_mut().none = false;
        b.on(Some("e"), false);
        assert!(!failed(&b) && b.asked().len() == 1);
    }

    #[test]
    fn closing_the_panel_cancels_the_page() {
        let mut b = Bench::new();
        b.on(Some("a"), false);
        b.on(None, false);
        assert!(b.paper.is_none() && *b.core.stopped.borrow() == [1] && b.web.borrow().seen.last() == Some(&false));
        assert!(!b.hear(1, None, json!({ "html": "a" })) && b.web.borrow().shown.is_empty(), "nothing opens for nobody");
        // Closed while the browser works on it.
        b.on(Some("a"), false);
        b.hear(2, None, json!({ "html": "a" }));
        b.on(None, false);
        assert!(!b.tell(Told::Look { page: 1, look: look(100.0) }) && b.paper.is_none());
        // Its windows go: the browser has to let go of them first.
        b.on(Some("a"), false);
        b.pages.close(&mut b.paper, &b.core);
        assert!(b.paper.is_none() && b.web.borrow().closed == 1);
        assert_eq!(*b.core.stopped.borrow(), [1, 3]);
    }

    #[test]
    fn a_page_out_of_sight_is_closed_after_a_while() {
        let mut b = Bench::new();
        b.on(Some("a"), false);
        b.hear(1, None, json!({ "html": "a" }));
        b.tell(Told::Look { page: 1, look: look(100.0) });
        b.web.borrow_mut().seen.clear();
        // The panel fades out with the page in it, and only then it is hidden.
        b.on(None, false);
        b.on(None, false);
        assert!(!b.pages.turn(&mut b.paper, &b.core, Duration::ZERO) && b.web.borrow().seen.is_empty() && b.pages.due().is_some());
        std::thread::sleep(OUT);
        for _ in 0..2 {
            b.pages.turn(&mut b.paper, &b.core, Duration::ZERO);
        }
        assert_eq!(b.web.borrow().seen, [false], "said once");
        assert!(b.pages.due().is_none());
        assert!(!b.on(Some("a"), false) && b.web.borrow().seen == [false, true], "back in time");
        b.on(None, false);
        assert!(!b.on(Some("a"), false) && b.pages.due().is_none() && b.web.borrow().seen == [false, true, true], "before it was gone");
        b.on(None, false);
        // The browser has ended it by itself.
        b.web.borrow_mut().has = false;
        b.asked();
        assert!(b.on(Some("a"), false) && b.stage() == Some(&Stage::Loading(100.0)));
        assert_eq!(b.asked().len(), 1);
    }

    #[test]
    fn no_page_no_browser() {
        let mut b = Bench::new();
        for _ in 0..3 {
            assert!(!b.on(None, false) && !b.pages.turn(&mut b.paper, &b.core, Duration::ZERO));
        }
        let s = b.web.borrow();
        assert!(s.shown.is_empty() && s.seen.is_empty() && b.asked().is_empty() && b.pages.due().is_none());
        // The real one does not even make its folder.
        let folder = std::env::temp_dir().join(format!("mantel-no-page-{}", std::process::id()));
        let mut real = Pages::new(Web::new(folder.clone(), || panic!("nobody is there to wake anybody")));
        assert!(!real.want(&mut None, &b.core, &b.gfx.compositor, None, OUT) && !real.turn(&mut None, &b.core, Duration::ZERO));
        real.end(&mut None, &b.core);
        assert!(!folder.exists());
    }
}
