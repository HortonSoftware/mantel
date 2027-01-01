//! The module of Core: the button with the screens, the commands, and the topic that says how the screens are arranged.
use crate::desk::{Desk, Door};
use crate::engine::{names as names_of, Engine, Id, Wants};
use crate::geom::Way;
use crate::kind::programs;
use crate::layout::{Layout, Sizes, HAND, LAYOUTS};
use crate::store::Store;
use crate::tree::Tree;
use crate::world::{dry, Dry, Real, World};
use mantel_protocol::item::*;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "tiling/items";
const STATE: &str = "tiling/state";
const PANEL: &str = "panel";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

/// A window as the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub id: Id,
    pub program: String,
    /// Only for one that floats beside another one of its program, and only while the person has the panel open.
    pub title: Option<String>,
    pub floats: bool,
    /// Its program is on the list.
    pub always: bool,
}

/// So much of a title is enough to tell two apart.
const TITLE: usize = 60;
/// Of more windows that float, the ones in front.
const MOST: usize = 12;

/// What the bar gets to see. `window`: the one that the keys mean. `floating`: the others that float.
pub fn items(e: &Engine, window: Option<&Shown>, floating: &[Shown]) -> Items {
    let choice = |label: &str, options: Vec<(&str, &str)>, chosen: &str, action: Action| Part::Choice {
        label: label.into(),
        options: options.iter().map(|o| ChoiceOption { id: o.0.into(), label: o.1.into() }).collect(),
        chosen: chosen.into(),
        action,
    };
    let mut parts = vec![];
    let called = names_of(e.screens());
    let mut by: Vec<usize> = (0..called.len()).collect();
    by.sort_by_key(|i| e.screens()[*i].area.centre());
    for i in by {
        let s = &e.screens()[i];
        let (on, what) = (e.on(&s.key), json!({ "screen": s.name }));
        let mut end = vec![];
        if on {
            let hand = e.made(&s.key).map(|_| HAND);
            end.push(choice("Layout", LAYOUTS.iter().chain(&hand).map(|l| (l.1, l.2)).collect(), e.layout(&s.key).id(), Action::with("layout", what.clone())));
        }
        end.push(Part::Switch { label: "Arrange windows".into(), on, action: Action::with("toggle", what) });
        let detail = match e.hidden(&s.key) {
            _ if on && e.full(&s.key) => Some("Waits for the full screen program".to_string()),
            0 => None,
            n => Some(format!("{n} floating behind the others")),
        };
        parts.push(Part::Row(Row { id: s.name.clone(), title: called[i].clone(), detail, icon: Some(Mark::Glyph("screen".into())), parts: end, action: None, ..Row::default() }));
    }
    if let Some(w) = window {
        let now = match (w.floats, w.always) {
            (false, _) => "no",
            (true, false) => "yes",
            (true, true) => "always",
        };
        let end = vec![choice("This window", vec![("no", "Arranged"), ("yes", "Floats"), ("always", "Always floats")], now, Action::with("float", json!({ "window": w.id })))];
        parts.push(Part::Row(Row { id: "window".into(), title: w.program.clone(), detail: None, icon: Some(Mark::Glyph("window".into())), parts: end, action: None, ..Row::default() }));
    }
    if !floating.is_empty() {
        parts.push(Part::Text { text: "Floating".into(), role: TextRole::Heading });
    }
    for w in floating.iter().take(MOST) {
        let detail: Vec<&str> = w.always.then_some("Always floats").into_iter().chain(w.title.as_deref()).collect();
        let press = Press::Action(Action::with("float", json!({ "window": w.id, "value": "no" })));
        parts.push(Part::Row(Row {
            id: format!("window-{}", w.id),
            title: w.program.clone(),
            detail: (!detail.is_empty()).then(|| detail.join(", ")),
            icon: Some(Mark::Glyph("window".into())),
            parts: vec![Part::Button { label: "Arrange".into(), icon: None, role: ButtonRole::Normal, press }],
            action: None,
            ..Row::default()
        }));
    }
    let island =
        Island { label: "Window arranging".into(), parts: vec![Part::Icon { mark: Mark::Glyph("tiles".into()), label: Some("Window arranging".into()) }], open: Some(PANEL.into()), action: None };
    Items::from([("island".into(), Item::Island(island)), (PANEL.into(), Item::Panel(Panel { title: "Window arranging".into(), parts }))])
}

/// By what Windows calls the screens. The windows are named by their handles, in the order of the layout.
pub fn state(e: &Engine, sizes: bool) -> Value {
    let screens: Map<String, Value> = e
        .screens()
        .iter()
        .map(|s| {
            let r = |r: crate::geom::Rect| json!([r.x, r.y, r.w, r.h]);
            let mut v = json!({ "on": e.on(&s.key), "layout": e.layout(&s.key).id(), "area": r(s.area), "work": r(s.work), "windows": e.windows(&s.key), "waits": e.full(&s.key) });
            if sizes {
                v["sizes"] = json!(e.sizes(&s.key));
                if let Some(t) = e.made(&s.key) {
                    v["tree"] = json!(t);
                }
            }
            (s.name.clone(), v)
        })
        .collect();
    json!({ "held": e.held(), "screens": screens })
}

fn show(hub: &Hub, d: &mut Desk) {
    let mut of = |id: Id| {
        let (floats, always) = (d.engine.floats(id)?, d.engine.listed(id));
        Some(Shown { id, program: d.world.program(id), title: None, floats, always }).filter(|s| !s.program.is_empty())
    };
    let active = d.engine.active().filter(|id| d.engine.on_here(*id));
    let window = active.and_then(&mut of);
    let mut floating: Vec<Shown> = d.engine.floating().into_iter().filter(|id| Some(*id) != active).filter_map(of).collect();
    if d.open {
        let programs: Vec<String> = floating.iter().chain(&window).map(|s| s.program.clone()).collect();
        for s in floating.iter_mut().filter(|s| programs.iter().filter(|p| **p == s.program).count() > 1) {
            s.title = Some(d.world.title(s.id).chars().take(TITLE).collect()).filter(|t: &String| !t.is_empty());
        }
    }
    let _ = hub.set(ITEMS, serde_json::to_value(items(&d.engine, window.as_ref(), &floating)).unwrap_or_default());
    let _ = hub.set(STATE, state(&d.engine, false));
}

/// What new windows do if they do not join.
const FLOAT: &str = "Float";
/// What the settings say. What cannot be read is as if it were not set.
pub fn settings(v: &Value) -> (Wants, Vec<String>) {
    let (d, text) = (Wants::default(), |k: &str| v[k].as_str().unwrap_or_default());
    let gap = text("gap").parse().ok().filter(|g| (0..=64).contains(g)).unwrap_or(d.gap);
    (Wants { gap, layout: Layout::read(text("layout")).filter(|l| *l != Layout::Hand).unwrap_or(d.layout), join: text("new") != FLOAT, ..d }, programs(text("float")))
}

fn failed(why: &str) -> Outcome {
    Outcome::failed("failed", why)
}
const OFF: &str = "The windows are not arranged here.";
const ROOM: &str = "There is no room for it here.";
const GONE: &str = "There is no such screen.";

/// Everything but what needs Core. None: there is no such command.
pub fn command(d: &mut Desk, name: &str, input: &Value) -> Option<Outcome> {
    let word = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    let named = input["screen"].as_str().map(String::from);
    let screen = move |e: &Engine| match &named {
        Some(n) => e.screen(n),
        None => e.current(),
    };
    // For what only makes sense where windows are arranged.
    let there = |d: &mut Desk, f: &dyn Fn(&mut Engine)| {
        d.change(|e| {
            if !e.any_on() {
                return failed(OFF);
            }
            f(e);
            Outcome::ok(Value::Null)
        })
    };
    let way = Way::read(&word("to"));
    Some(match name {
        "toggle" => d.change(|e| {
            let Some(key) = screen(e) else { return failed(GONE) };
            let on = input["value"].as_bool().unwrap_or(!e.on(&key));
            e.set_on(&key, on);
            Outcome::ok(json!({ "on": on }))
        }),
        "layout" => d.change(|e| {
            let Some(key) = screen(e) else { return failed(GONE) };
            if !e.on(&key) {
                return failed(OFF);
            }
            let l = Layout::read(&word("value")).unwrap_or(e.next_layout(&key));
            e.set_layout(&key, l);
            Outcome::ok(json!({ "layout": e.layout(&key).id() }))
        }),
        "even" => d.change(|e| {
            let Some(key) = screen(e) else { return failed(GONE) };
            e.even(&key);
            Outcome::ok(Value::Null)
        }),
        "focus" => there(d, &|e| way.into_iter().for_each(|w| e.focus(w))),
        "swap" => there(d, &|e| way.into_iter().for_each(|w| e.swap(w))),
        "main" => there(d, &|e| e.main()),
        "stack" => d.change(|e| match (e.any_on(), e.any_on() && e.stack()) {
            (false, _) => failed(OFF),
            (_, false) => failed(ROOM),
            _ => Outcome::ok(Value::Null),
        }),
        "size" => {
            let (across, more) = match word("to").as_str() {
                "wider" => (true, true),
                "narrower" => (true, false),
                "higher" => (false, true),
                _ => (false, false),
            };
            there(d, &|e| e.size(across, more))
        }
        "hold" => {
            let seconds = input["seconds"].as_u64().unwrap_or(10);
            let id = d.change(|e| e.hold(crate::desk::now(), seconds));
            Outcome::ok(json!({ "id": id }))
        }
        "release" => {
            // Not an error when it is too late: then it was over by itself.
            let id = input["id"].as_u64().unwrap_or_default();
            // Let go before the look, so that where the windows are now counts.
            d.engine.release(id);
            d.change(|_| ());
            Outcome::ok(Value::Null)
        }
        "state" => {
            d.change(|_| ());
            Outcome::ok(state(&d.engine, true))
        }
        "set" => d.change(|e| {
            let Some(key) = screen(e) else { return failed(GONE) };
            let sizes = match input.get("sizes").map(|s| serde_json::from_value::<Sizes>(s.clone())) {
                Some(Err(_)) => return Outcome::failed(code::BAD_INPUT, "The sizes are not as state has them."),
                Some(Ok(s)) => Some(s),
                None => None,
            };
            let tree = match input.get("tree").map(|t| serde_json::from_value::<Tree>(t.clone())) {
                Some(Err(_)) => return Outcome::failed(code::BAD_INPUT, "The tree is not as state has it."),
                Some(Ok(t)) => Some(t),
                None => None,
            };
            let ids = |k: &str| input[k].as_array().map(|w| w.iter().filter_map(|v| v.as_i64().map(|v| v as Id)).collect::<Vec<_>>());
            if let Some(on) = input["on"].as_bool() {
                e.set_on(&key, on);
            }
            if let Some(s) = sizes {
                e.set_sizes(&key, s);
            }
            let layout = Layout::read(&word("layout"));
            if let Some(l) = layout.filter(|l| *l != Layout::Hand) {
                e.set_layout(&key, l);
            }
            if let Some(w) = ids("windows") {
                e.set_order(&key, &w);
            }
            if let Some(t) = tree {
                e.set_made(&key, t);
            }
            // The tree may only be kept for later.
            if let Some(l) = layout {
                e.set_layout(&key, l);
            }
            ids("floats").into_iter().flatten().for_each(|id| e.set_float(id, true));
            Outcome::ok(Value::Null)
        }),
        _ => return None,
    })
}

/// Always is for the list, and nothing else has to know it.
fn said(e: &mut Engine, id: Id, to: &str) {
    match to {
        "always" => e.set_float(id, true),
        to => e.wish(id, to != "no"),
    }
}
/// The list as it should be, if it has to be another one.
fn float(d: &mut Desk, input: &Value) -> Result<Option<String>, Outcome> {
    let floats = d.floats.clone();
    let named = input["window"].as_i64().map(|w| w as Id);
    let Some(id) = d.change(|e| named.or(e.active()).filter(|id| e.floats(*id).is_some() && e.on_here(*id))) else { return Err(failed("There is no window that could be arranged.")) };
    let (now, listed) = (d.engine.floats(id).unwrap_or(false), d.engine.listed(id));
    let to = input["value"].as_str();
    // Asked for, it says so if it cannot be. Then it goes on floating, and does not jump into a place much later.
    if now && to.is_none_or(|t| t == "no") && !d.engine.has_room(id) {
        d.change(|e| e.set_float(id, true));
        return Err(failed(ROOM));
    }
    let Some(to) = to else {
        // The key is about this window only, and leaves the list alone.
        d.change(|e| e.wish(id, !now));
        return Ok(None);
    };
    let name = d.world.stem(id);
    let mut list: Vec<String> = floats.into_iter().filter(|p| *p != name).collect();
    if to == "always" {
        list.push(name);
    }
    if listed == (to == "always") {
        d.change(|e| said(e, id, to));
        return Ok(None);
    }
    // Counts from here on, before the setting has made its way through Core.
    d.floats = list.clone();
    d.change(|e| said(e, id, to));
    Ok(Some(list.join(", ")))
}

struct Side {
    hub: Hub,
    door: Door,
    /// How Core calls us.
    module: String,
}
impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(&names::settings_topic(&self.module));
        conn.subscribe(names::LOOK);
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            let look = Look::read(data);
            self.door.ask(move |d| d.dress(look));
        }
        if topic == names::settings_topic(&self.module) {
            let (wants, floats) = settings(data);
            self.door.ask(move |d| {
                (d.engine.wants, d.floats) = (wants, floats);
                d.settle();
            });
        }
    }
    fn call(&self, conn: &Connection, call: Call, reply: Reply) {
        let (conn, module) = (conn.clone(), self.module.clone());
        self.door.ask(move |d| {
            if call.command != "float" {
                let none = || Outcome::failed(code::UNKNOWN_COMMAND, "There is no such command.");
                return reply.finish(command(d, &call.command, &call.input).unwrap_or_else(none));
            }
            match float(d, &call.input) {
                Err(o) => reply.finish(o),
                Ok(None) => reply.finish(Outcome::ok(Value::Null)),
                Ok(Some(list)) => {
                    let mut reply = Some(reply);
                    conn.call_then(Call::new(names::CORE, names::SETTINGS_SET, json!({ "module": module, "key": "float", "value": list })), move |u| {
                        if let (Update::Done(o), Some(r)) = (u, reply.take()) {
                            r.finish(o);
                        }
                    });
                }
            }
        });
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, all: Vec<ItemRef>) {
        let open = all.iter().any(|i| i.item == PANEL);
        self.door.ask(move |d| {
            if std::mem::replace(&mut d.open, open) != open {
                d.tell();
            }
        });
    }
    /// The windows stay where they are, and can be used as any others.
    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    fn ended(&self, _: &Connection, _: Ended) {
        self.door.quit();
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let world: Box<dyn World> = if dry() { Box::new(Dry) } else { Box::<Real>::default() };
    let (store, saved) = Store::open(Path::new(&launch.data))?;
    let (mut desk, door) = Desk::new(world, store, saved)?;
    let hub = Hub::new();
    let h = hub.clone();
    desk.on_change(move |d| show(&h, d));
    let side = Side { hub, door, module: launch.module.clone() };
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Window arranging", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    desk.run();
    conn.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Before, Hand, Screen, Seen, Shape, Step, View};
    use crate::geom::{rect, Rect};
    use crate::kind::Kind;
    use mantel_protocol::look::{Accent, Theme};
    use mantel_protocol::manifest::Keys;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    fn desk() -> Desk {
        let folder = std::env::temp_dir().join(format!("mantel-tiling-module-{}-{:?}", std::process::id(), std::thread::current().id()));
        let (store, _) = Store::open(&folder).unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        Desk::new(Box::new(Dry), store, Default::default()).unwrap().0
    }
    fn answer(o: Option<Outcome>) -> Value {
        serde_json::to_value(o.expect("there is such a command")).unwrap()
    }

    #[test]
    fn the_items_fit_the_manifest() {
        let (manifest, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let mut e = Engine::default();
        e.see(1, View { screens: Dry.screens(), ..View::default() });
        e.set_on("made-up-1", true);
        let shown = |id, title: Option<&str>, always| Shown { id, program: "Notes".into(), title: title.map(String::from), floats: true, always };
        for (w, floating) in [(None, vec![]), (Some(shown(5, None, false)), vec![shown(6, Some("One"), false), shown(7, None, true)])] {
            let all = items(&e, w.as_ref(), &floating);
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            let line = serde_json::to_string(&all).unwrap();
            assert_eq!((line.matches("Arrange windows").count(), line.matches(r#""label":"Layout""#).count()), (3, 1));
            assert_eq!(line.matches(r#""label":"Arrange""#).count(), floating.len(), "one button for each");
        }
        for l in LAYOUTS {
            assert_eq!((Layout::read(l.1), l.0.id()), (Some(l.0), l.1));
            for list in [&manifest.command("layout").unwrap().input.properties["value"], &manifest.settings.iter().find(|s| s.key == "layout").unwrap().value] {
                assert!(list.options.as_ref().unwrap().contains(&json!(l.1)));
            }
        }
    }
    #[test]
    fn the_keys_are_allowed_and_no_two_are_the_same() {
        let (manifest, _) = Manifest::read(MANIFEST).unwrap();
        let mut all: Vec<Keys> = manifest.shortcuts.iter().filter_map(|s| s.keys.as_deref()).map(|k| Keys::parse(k).unwrap()).collect();
        assert!(all.iter().all(|k| k.free().is_ok()));
        let n = all.len();
        all.dedup();
        assert_eq!((n, all.len()), (11, 11));
    }
    #[test]
    fn the_settings_of_the_manifest_are_the_ones_that_are_read() {
        let (m, _) = Manifest::read(MANIFEST).unwrap();
        let all: Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!((all.len(), settings(&Value::Object(all))), (4, (Wants::default(), vec![])));
        assert_eq!(settings(&json!({ "gap": "16", "layout": "grid", "float": "Calc" })), (Wants { gap: 16, layout: Layout::Grid, ..Wants::default() }, vec!["calc".into()]));
        let join = m.settings.iter().find(|s| s.key == "new").unwrap().value.options.clone().unwrap()[1].clone();
        assert!(settings(&json!({ "new": join })).0.join && !settings(&json!({ "new": "Float" })).0.join);
        assert_eq!(settings(&json!({ "gap": "-4", "layout": "" })).0, Wants::default());
    }
    /// Four windows with room for no more, and one that floats.
    #[derive(Default)]
    struct Crowd {
        corners: u8,
        /// Which windows were made round, and how much. None: given back.
        round: Rc<RefCell<Vec<(Id, Option<u8>)>>>,
    }
    impl World for Crowd {
        fn view(&mut self, floats: &[String], _: &HashSet<Id>) -> View {
            let one = |id: Id| {
                let place = rect(8 + (id as i32 - 1) % 4 * 858, 56, 850, 1376);
                let kind = if id == 5 && !floats.is_empty() { Kind::Listed } else { Kind::Tile };
                Seen { id, pid: 7, kind, shape: Shape::Normal, here: true, screen: 0, place, snapped: false, least: (800, 200), busy: false, before: Before { outer: place, large: false } }
            };
            let programs = (1..=5).map(|id| (id, crate::engine::Program { name: "notes".into(), shy: false })).collect();
            View { screens: self.screens(), seen: (1..=5).map(one).collect(), programs, active: Some(5), ..View::default() }
        }
        fn screens(&self) -> Vec<Screen> {
            Dry.screens()
        }
        fn run(&mut self, steps: &[Step]) {
            let round = steps.iter().filter_map(|s| if let Step::Round(id, on) = s { Some((*id, on.then_some(self.corners))) } else { None });
            self.round.borrow_mut().extend(round);
        }
        fn corners(&mut self, corners: u8) {
            self.corners = corners;
        }
        fn place(&self, _: Id) -> Option<Rect> {
            None
        }
        fn hand(&self, _: Id) -> Option<Hand> {
            None
        }
        fn in_hand(&self, _: Id) -> bool {
            false
        }
        fn hangs(&self, _: Id) -> bool {
            false
        }
        fn thread(&self, _: Id) -> u32 {
            0
        }
        fn program(&mut self, _: Id) -> String {
            "Notes".into()
        }
        fn stem(&self, _: Id) -> String {
            "notes".into()
        }
        fn title(&self, _: Id) -> String {
            String::new()
        }
        fn real(&self) -> bool {
            false
        }
    }
    #[test]
    fn arranged_windows_follow_the_corners_of_the_bar_at_once() {
        let (mut d, crowd) = (desk(), Crowd::default());
        let round = crowd.round.clone();
        d.world = Box::new(crowd);
        let look = |corners| Some(Look { theme: Theme::Dark, accent: Accent([1, 2, 3]), reduced_motion: false, transparency: true, corners });
        d.dress(look(100));
        d.settle();
        assert!(round.take().is_empty(), "nothing is arranged");
        d.change(|e| e.set_on("made-up-1", true));
        let ids = d.engine.arranged();
        let all = |corners| ids.iter().map(|id| (*id, corners)).collect::<Vec<_>>();
        let asked = || {
            let mut r = round.take();
            r.sort_unstable();
            r
        };
        assert!(!ids.is_empty());
        let first = asked();
        assert!(all(Some(100)).iter().all(|r| first.contains(r)), "{first:?}");
        for (corners, want) in [(0, all(Some(0))), (0, vec![]), (30, all(Some(30))), (50, vec![]), (90, all(Some(90)))] {
            d.dress(look(corners));
            assert_eq!(asked(), want, "{corners}");
        }
        d.change(|e| e.set_on("made-up-1", false));
        assert_eq!(asked(), all(None), "given back");
        d.dress(look(0));
        assert!(asked().is_empty());
    }
    #[test]
    fn who_asks_for_a_window_without_room_is_told() {
        for listed in [false, true] {
            let mut d = desk();
            (d.world, d.floats) = (Box::<Crowd>::default(), if listed { vec!["notes".into()] } else { vec![] });
            d.engine.wants.layout = Layout::Columns;
            d.settle();
            d.change(|e| e.set_on("made-up-1", true));
            d.change(|e| e.set_float(5, true));
            for input in [json!({ "window": 5, "value": "no" }), json!({ "window": 5 })] {
                let why = answer(Some(float(&mut d, &input).expect_err("there is no room")));
                assert_eq!((&why["message"], d.engine.floating(), d.floats.len()), (&json!(ROOM), vec![5], usize::from(listed)), "{input}");
            }
            assert_eq!(d.engine.windows("made-up-1"), [1, 2, 3, 4]);
        }
    }
    #[test]
    fn the_key_and_the_panel_teach_and_another_module_does_not() {
        let mut d = desk();
        d.world = Box::<Crowd>::default();
        d.settle();
        d.change(|e| e.set_on("made-up-1", true));
        let habits = |d: &Desk| {
            let mut all = serde_json::to_value(d.engine.saved()).unwrap()["habits"].take();
            all.as_array_mut().into_iter().flatten().for_each(|h| assert!(h.as_object_mut().unwrap().remove("size").is_some()));
            all
        };
        assert_eq!(answer(command(&mut d, "set", &json!({ "screen": "DISPLAY1", "floats": [5] })))["status"], "ok");
        assert_eq!(float(&mut d, &json!({ "window": 5, "value": "yes" })).ok(), Some(None));
        assert_eq!(habits(&d), Value::Null, "it floated already");
        float(&mut d, &json!({ "window": 5 })).ok().unwrap();
        assert_eq!(habits(&d), json!([{ "program": "notes", "floats": false }]));
        float(&mut d, &json!({ "window": 5, "value": "yes" })).ok().unwrap();
        assert_eq!(habits(&d), json!([{ "program": "notes", "floats": true }]));
        // Always is for the list.
        float(&mut d, &json!({ "window": 5, "value": "no" })).ok().unwrap();
        assert_eq!(float(&mut d, &json!({ "window": 5, "value": "always" })).ok(), Some(Some("notes".into())));
        assert_eq!((habits(&d), d.engine.floating()), (json!([{ "program": "notes", "floats": false }]), vec![5]));
    }
    #[test]
    fn another_module_can_hold_ask_and_set() {
        let mut d = desk();
        let held = answer(command(&mut d, "hold", &json!({ "seconds": 5 })));
        assert_eq!(answer(command(&mut d, "state", &Value::Null))["value"]["held"], true);
        let sizes = json!({ "grid/2": [0.3, 0.7] });
        let set = json!({ "screen": "DISPLAY2", "on": true, "layout": "grid", "windows": [1, 2], "sizes": sizes });
        assert_eq!(answer(command(&mut d, "set", &set))["status"], "ok");
        assert_eq!(answer(command(&mut d, "release", &json!({ "id": held["value"]["id"] })))["status"], "ok");
        let s = answer(command(&mut d, "state", &Value::Null))["value"].clone();
        let two = &s["screens"]["DISPLAY2"];
        assert_eq!((&s["held"], &two["on"], &two["layout"], &two["sizes"]), (&json!(false), &json!(true), &json!("grid"), &sizes));
        assert_eq!((&two["work"], &two["windows"], &s["screens"]["DISPLAY1"]["on"]), (&json!([3440, 48, 3440, 1392]), &json!([]), &json!(false)));
        // Without a screen it is the one with the pointer, and that is at 0, 0 here.
        assert_eq!(answer(command(&mut d, "layout", &Value::Null))["status"], "failed", "off");
        assert_eq!(answer(command(&mut d, "toggle", &Value::Null))["value"]["on"], true);
        assert_eq!(answer(command(&mut d, "layout", &Value::Null))["value"]["layout"], "middle", "after main and stack");
        assert_eq!(answer(command(&mut d, "toggle", &json!({ "screen": "DISPLAY9" })))["status"], "failed");
        assert_eq!(answer(command(&mut d, "set", &json!({ "screen": "DISPLAY1", "sizes": { "grid/2": "x" } })))["code"], "bad_input");
        assert_eq!(answer(command(&mut d, "set", &json!({ "screen": "DISPLAY1", "tree": { "across": 1 } })))["code"], "bad_input");
        assert!(command(&mut d, "nothing", &Value::Null).is_none());
    }
    #[test]
    fn what_was_made_by_hand_can_be_read_set_and_chosen() {
        let mut d = desk();
        d.world = Box::<Crowd>::default();
        d.settle();
        let tree = json!({ "across": true, "parts": [[1.0, 1], [2.0, { "across": false, "parts": [[1.0, 2], [3.0, 3]] }]] });
        let set = json!({ "screen": "DISPLAY1", "on": true, "layout": "hand", "windows": [1, 2, 3], "sizes": {}, "tree": tree, "floats": [4, 5] });
        assert_eq!(answer(command(&mut d, "set", &set))["status"], "ok");
        let one = |d: &mut Desk| answer(command(d, "state", &Value::Null))["value"]["screens"]["DISPLAY1"].clone();
        let s = one(&mut d);
        assert_eq!((&s["layout"], &s["tree"], &s["windows"]), (&json!("hand"), &tree, &json!([1, 2, 3])));
        let mut floats = d.engine.floating();
        floats.sort_unstable();
        assert_eq!(floats, [4, 5]);
        assert!(state(&d.engine, false)["screens"]["DISPLAY1"].get("tree").is_none(), "the topic says no shares");
        let names = |d: &Desk| serde_json::to_string(&items(&d.engine, None, &[])).unwrap().matches("By hand").count();
        assert_eq!(names(&d), 1);
        // Another layout, and back. It is kept meanwhile.
        for (value, layout) in [(json!("spiral"), "spiral"), (Value::Null, "hand"), (Value::Null, "columns"), (json!("hand"), "hand")] {
            let input = if value.is_null() { json!({ "screen": "DISPLAY1" }) } else { json!({ "screen": "DISPLAY1", "value": value }) };
            assert_eq!(answer(command(&mut d, "layout", &input))["value"]["layout"], layout);
            assert_eq!((&one(&mut d)["tree"], names(&d)), (&tree, 1));
        }
        // Somebody who knows nothing of trees names the windows in another order, and then another layout.
        assert_eq!(answer(command(&mut d, "set", &json!({ "screen": "DISPLAY1", "windows": [3, 1] })))["status"], "ok");
        let s = one(&mut d);
        assert_eq!((&s["windows"], &s["layout"]), (&json!([3, 1, 2]), &json!("hand")));
        assert_eq!(answer(command(&mut d, "set", &json!({ "screen": "DISPLAY1", "layout": "main", "windows": [2, 1, 3], "sizes": {} })))["status"], "ok");
        let s = one(&mut d);
        assert_eq!((&s["windows"], &s["layout"]), (&json!([2, 1, 3]), &json!("main")));
        assert_eq!(settings(&json!({ "layout": "hand" })).0, Wants::default(), "no screen begins with it");
    }
}
