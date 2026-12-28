//! The workspaces as a module of Core: the button with its panel, the pill while one is being opened, and the commands.
use crate::app::{App, Ask, Door, Keys};
use crate::art;
use crate::clock::said;
use crate::desk::{signed_in, Nothing, Real, World};
use crate::lock;
use crate::page::Do;
use crate::set::{count, Set, KEYS};
use crate::store::Store;
use crate::watch;
use crate::work::{now, Going, Settings, Work};
use mantel_kit::shapes::color::Color;
use mantel_protocol::item::*;
use mantel_protocol::look::{Accent, Look};
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::names::{ShortcutState, Shortcuts};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "workspaces/items";
const PANEL: &str = "panel";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

fn glyph(g: &str) -> Option<Mark> {
    Some(Mark::Glyph(g.into()))
}
fn button(label: &str, icon: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: glyph(icon), role, press: Press::Action(action) }
}
fn by_id(command: &str, id: u64) -> Action {
    Action::with(command, json!({ "id": id }))
}

/// All that the bar gets to see hangs on this.
#[derive(Default)]
pub struct Shown {
    pub sets: Vec<(Set, Option<PathBuf>)>,
    pub before: Option<(u64, Set, Option<PathBuf>)>,
    pub offered: Option<u64>,
    pub going: Option<Going>,
    pub note: Option<String>,
    pub keys: [Option<String>; KEYS as usize],
    pub now: u64,
}

fn picture(p: &Option<PathBuf>) -> Option<Mark> {
    p.as_ref().map(|p| Mark::Picture(p.to_string_lossy().into_owned())).or(glyph("screen"))
}
fn with_keys(s: &Set, keys: &[Option<String>]) -> String {
    match s.key.and_then(|k| keys.get(k as usize - 1)?.as_ref()) {
        Some(k) => format!("{} \u{b7} {k}", s.words()),
        None => s.words(),
    }
}

pub fn items(s: &Shown) -> Items {
    let mut out = Items::new();
    let mut island = vec![Part::Icon { mark: Mark::Glyph("screen".into()), label: Some("Workspaces".into()) }];
    let mut parts = vec![];
    if let Some(n) = &s.note {
        island.push(Part::Dot { role: Tone::Neutral, label: n.clone() });
        parts.push(Part::Note { text: n.clone(), role: Tone::Neutral });
    }
    if let Some(g) = &s.going {
        let level = Level::Share(g.share);
        let stop = || button("Stop", "stop", ButtonRole::Normal, Action::new("stop"));
        let label = format!("Opening {}", g.name);
        let pill = Activity {
            label: label.clone(),
            parts: vec![Part::Ring { level, label: label.clone() }, Part::Text { text: g.name.clone(), role: TextRole::Body }, stop()],
            more: vec![],
            urgency: Urgency::Normal,
            open: Some(PANEL.into()),
            action: None,
        };
        out.insert("opening".into(), Item::Activity(pill));
        parts.extend([Part::Progress { level, label }, stop()]);
    }
    for (set, icon) in &s.sets {
        parts.push(Part::Row(Row {
            id: set.id.to_string(),
            title: set.name.clone(),
            detail: Some(with_keys(set, &s.keys)),
            icon: picture(icon),
            parts: vec![button("Change", "edit", ButtonRole::Normal, by_id("edit", set.id)), button("Delete", "trash", ButtonRole::Danger, by_id("delete", set.id))],
            action: Some(by_id("open", set.id)),
            ..Row::default()
        }));
    }
    if let Some((time, set, icon)) = &s.before {
        let (day, time) = said(*time, s.now);
        let detail = Some(format!("{} \u{b7} {time}", set.words()));
        parts.push(Part::Row(Row { id: "before".into(), title: day.into(), detail, icon: picture(icon), parts: vec![], action: Some(Action::new("before.open")), ..Row::default() }));
        if let Some(offered) = s.offered {
            let when = if day == "Last time" { "last time".to_string() } else { day.to_lowercase() };
            let notice = Notice {
                source: "Workspaces".into(),
                title: format!("Bring back {} from {when}?", count(set.items.len())),
                text: None,
                icon: picture(icon),
                time: offered,
                group: None,
                show: Show::Card,
                buttons: vec![NoticeButton { label: "Bring back".into(), icon: None, role: ButtonRole::Primary, action: Action::new("before.open"), field: None }],
                action: None,
                leads: None,
                dismiss: Action::new("before.dismiss"),
            };
            out.insert("before".into(), Item::Notice(notice));
        }
    }
    parts.push(button("New", "plus", if s.sets.is_empty() { ButtonRole::Primary } else { ButtonRole::Normal }, Action::new("new")));
    out.insert("island".into(), Item::Island(Island { label: "Workspaces".into(), parts: island, open: Some(PANEL.into()), action: None }));
    out.insert(PANEL.into(), Item::Panel(Panel { title: "Workspaces".into(), parts }));
    out
}

/// By name, or all of them by what they are.
pub fn find(sets: &[Set], keys: &[Option<String>], query: &str) -> Results {
    let q = query.trim().to_lowercase();
    let q = ["open ", "workspace "].iter().fold(q.as_str(), |q, w| q.strip_prefix(w).unwrap_or(q).trim_start());
    let all = q.len() >= 4 && "workspaces".starts_with(q);
    let hit = |s: &&Set| !q.is_empty() && (all || s.name.to_lowercase().contains(q));
    let mut found: Vec<&Set> = sets.iter().filter(hit).collect();
    found.sort_by_key(|s| !s.name.to_lowercase().starts_with(q));
    let row = |s: &&Set| Row {
        id: s.id.to_string(),
        title: s.name.clone(),
        detail: Some(format!("Workspace \u{b7} {}", with_keys(s, keys))),
        icon: glyph("screen"),
        parts: vec![],
        action: Some(by_id("open", s.id)),
        ..Row::default()
    };
    Results { results: found.iter().map(row).collect() }
}

struct Face {
    hub: Hub,
    work: Arc<Work>,
    keys: Keys,
    accent: Mutex<Color>,
    pics: PathBuf,
    /// One after the other, or an older state could be sent last.
    one: Mutex<()>,
}
impl Face {
    fn show(&self) {
        let _one = lock(&self.one);
        let (sets, before, offered) = self.work.look(|s| (s.sets().to_vec(), s.before().cloned(), s.offered()));
        let accent = *lock(&self.accent);
        let all: Vec<&Set> = sets.iter().chain(before.iter().map(|b| &b.set)).collect();
        let mut pics = art::files(&self.pics, &all, accent).into_iter();
        let sets = sets.iter().map(|s| (s.clone(), pics.next().flatten())).collect();
        let before = before.as_ref().map(|b| (b.time, b.set.clone(), pics.next().flatten()));
        let shown = Shown { sets, before, offered, going: self.work.going(), note: self.work.note(), keys: lock(&self.keys).clone(), now: now() };
        let _ = self.hub.set(ITEMS, serde_json::to_value(items(&shown)).unwrap_or_default());
    }
}

struct Side {
    face: Arc<Face>,
    door: Door,
    /// How Core calls us.
    module: String,
    panel: AtomicBool,
}
fn outcome(r: Result<Value, String>) -> Outcome {
    match r {
        Ok(v) => Outcome::ok(v),
        Err(why) => Outcome::failed("failed", why),
    }
}

/// All that needs no window. None: there is no such command.
pub fn command(w: &Work, keys: &[Option<String>], name: &str, input: &Value) -> Option<Outcome> {
    let id = || input["id"].as_u64().unwrap_or_default();
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let nothing = |()| Value::Null;
    Some(outcome(match name {
        "open" => w.open(id()).map(nothing),
        "open.key" => w.open_key(input["key"].as_u64().unwrap_or_default() as u8).map(nothing),
        "stop" => {
            w.stop();
            Ok(Value::Null)
        }
        "save" => w.make(text("name")).map(|id| json!({ "id": id })),
        "update" => w.update(id()).map(nothing),
        "delete" => w.delete(id()).map(nothing),
        "list" => Ok(w.look(|s| json!({ "workspaces": s.sets().iter().map(|s| json!({ "id": s.id, "name": s.name, "windows": s.windows(), "key": s.key })).collect::<Vec<_>>() }))),
        "before.open" => w.open_before().map(nothing),
        "before.dismiss" => {
            w.dismiss();
            Ok(Value::Null)
        }
        "find" => Ok(serde_json::to_value(w.look(|s| find(s.sets(), keys, text("query")))).unwrap_or_default()),
        _ => return None,
    }))
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(names::SHORTCUTS);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            let look = Look::read(data);
            if let Some(Look { accent: Accent([r, g, b]), .. }) = look {
                *lock(&self.face.accent) = Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 };
            }
            self.door.ask(Ask::Look(look));
            self.face.show();
        } else if topic == names::SHORTCUTS {
            let all: Shortcuts = serde_json::from_value(Value::clone(data)).unwrap_or_default();
            let ours = all.get(&self.module);
            let new = std::array::from_fn(|i| ours?.get(&format!("open-{}", i + 1)).filter(|s| s.state == ShortcutState::On)?.keys.clone());
            if std::mem::replace(&mut *lock(&self.face.keys), new.clone()) != new {
                self.face.show();
                self.door.ask(Ask::Repaint);
            }
        } else if topic == names::settings_topic(&self.module) {
            // Before the first snapshot there is nothing, and nothing is forgotten because of that.
            self.face.work.set(Settings { forgetful: data["yesterday"] == false, editor: data["editor"].as_str().unwrap_or_default().into() });
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let id = call.input["id"].as_u64().unwrap_or_default();
        let window = match call.command.as_str() {
            "window" => Some(None),
            "new" => Some(Some(Do::New)),
            "edit" => Some(Some(Do::Edit(id))),
            _ => None,
        };
        match window {
            Some(what) => self.door.ask(Ask::Open(what, Box::new(move |r| reply.finish(outcome(r.map(|()| Value::Null)))))),
            None => {
                let face = self.face.clone();
                let run = move || {
                    let keys = lock(&face.keys).clone();
                    let r = command(&face.work, &keys, &call.command, &call.input);
                    reply.finish(r.unwrap_or_else(|| Outcome::failed(code::UNKNOWN_COMMAND, "There is no such command.")));
                };
                // Asking other programs for all of it may take a moment, and Core goes on talking.
                std::thread::spawn(run);
            }
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.face.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.face.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, all: Vec<ItemRef>) {
        let open = all.iter().any(|i| i.item == PANEL);
        if self.panel.swap(open, Ordering::SeqCst) && !open {
            // It has been read.
            self.face.work.read_note();
        }
    }
    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    /// Core has died, or we have closed it ourselves.
    fn ended(&self, _: &Connection, _: Ended) {
        self.face.work.end();
        self.door.ask(Ask::Quit);
    }
}

/// Asks the module that arranges windows to leave them alone while they are placed. It need not be there.
fn hold(conn: &Connection, on: bool, held: &Mutex<Option<Value>>) {
    if on {
        let r = conn.call(Call::new("tiling", "hold", json!({ "seconds": 60 }))).wait_for(Duration::from_secs(1));
        *lock(held) = match r {
            Some(Outcome::Ok { value }) => value.get("id").cloned(),
            _ => None,
        };
    } else if let Some(id) = lock(held).take() {
        drop(conn.call(Call::new("tiling", "release", json!({ "id": id }))));
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let dry = std::env::var_os("MANTEL_TEST").is_some();
    let world: Arc<dyn World> = if dry { Arc::new(Nothing) } else { Arc::new(Real::default()) };
    let data = Path::new(&launch.data);
    let mut store = Store::open(data)?;
    let signed = if dry { None } else { signed_in() };
    if let Some(s) = signed {
        store.sign_in(s);
    }
    let work = Work::start(store, world);
    let keys = Keys::default();
    let app = App::new(work.clone(), keys.clone())?;
    let door = app.door();
    let face = Arc::new(Face { hub: Hub::new(), work: work.clone(), keys, accent: Mutex::new(Color { r: 0.3, g: 0.55, b: 0.95, a: 1.0 }), pics: data.join("pics"), one: Mutex::default() });
    face.show();
    let (f, d) = (Arc::downgrade(&face), door.clone());
    work.on_change(move || {
        if let Some(f) = f.upgrade() {
            f.show();
            d.ask(Ask::Repaint);
        }
    });
    let side = Side { face, door, module: launch.module.clone(), panel: AtomicBool::new(false) };
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Workspaces", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let c = conn.clone();
    work.on_tiling(move |command, input| match c.call(Call::new("tiling", command, input)).wait_for(Duration::from_secs(1)) {
        Some(Outcome::Ok { value }) => Some(value),
        _ => None,
    });
    let (c, held) = (conn.clone(), Mutex::new(None));
    work.on_busy(move |on| hold(&c, on, &held));
    let watch = if dry { None } else { watch::start(work.clone(), signed, watch::Pace::default()) };
    let done = app.run();
    drop(watch);
    work.end();
    conn.close();
    Ok(done?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::tests::{item, set};
    use crate::store::tests::Folder;
    use crate::work::tests::{made, wait};

    fn status(o: Option<Outcome>) -> String {
        serde_json::to_value(o.expect("there is such a command")).unwrap()["status"].as_str().unwrap().to_string()
    }

    #[test]
    fn the_items_fit_the_manifest() {
        let (manifest, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let one = Set { key: Some(1), ..set(vec![item("a.exe", "A", crate::geom::area(0, 40, 900, 600))]) };
        let pic = Some(PathBuf::from(r"C:\Pictures\a.png"));
        let full = Shown {
            sets: vec![(one.clone(), pic.clone()), (Set { id: 2, name: "Code".into(), key: None, ..one.clone() }, None)],
            before: Some((1_790_000_000_000, one, pic)),
            offered: Some(1_790_000_100_000),
            going: Some(Going { id: 1, name: "Work".into(), share: 0.5 }),
            note: Some("Did not come: A.".into()),
            keys: [Some("Ctrl+Alt+Shift+1".into()), None, None, None],
            now: 1_790_000_100_000,
        };
        for s in [&full, &Shown::default()] {
            let all = items(s);
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            assert_eq!((all.contains_key("opening"), all.contains_key("before")), (s.going.is_some(), s.offered.is_some()));
        }
        let line = serde_json::to_string(&items(&full)).unwrap();
        assert!(line.contains("Ctrl+Alt+Shift+1") && line.contains("Bring back 1 window from "));
        for i in 1..=KEYS {
            assert!(manifest.shortcuts.iter().any(|s| s.id == format!("open-{i}") && s.input["key"] == i));
        }
    }
    /// The phone finds its buttons in this. If this has to change, look at `crates/phone/src/pc.rs`, too.
    #[test]
    fn the_phone_knows_what_is_shown_here() {
        let shown: Value = serde_json::from_str(include_str!("../../phone/samples/shown.json")).unwrap();
        let one = Set { key: None, ..set(vec![item("a.exe", "A", crate::geom::area(0, 40, 900, 600))]) };
        let two = Set { id: 2, name: "Code".into(), ..one.clone() };
        let all = Shown { sets: vec![(one.clone(), None), (two, None)], before: Some((1_790_000_000_000, one, None)), now: 1_790_000_100_000, ..Shown::default() };
        let mut all = serde_json::to_value(items(&all)).unwrap();
        // The time in it is that of this PC.
        all["panel"]["parts"][2].as_object_mut().unwrap().remove("detail");
        assert_eq!(all, shown["workspaces"]);
    }
    #[test]
    fn start_finds_them_by_name() {
        let all: Vec<Set> = [(1, "Homework"), (2, "Work"), (3, "Gaming")].iter().map(|(id, n)| Set { id: *id, name: n.to_string(), ..set(vec![]) }).collect();
        let ids = |q: &str| find(&all, &[], q).results.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("work"), ["2", "1", "3"], "it is also how they are called together");
        assert_eq!((ids("open gam"), ids("wor"), ids("workspace")), (vec!["3".into()], vec!["2".into(), "1".into()], vec!["1".into(), "2".into(), "3".into()]));
        assert!(ids("").is_empty() && ids("boat").is_empty() && ids("open ").is_empty());
        assert!(check_results(&find(&all, &[], "work"), &Manifest::read(MANIFEST).unwrap().0).is_empty());
    }
    #[test]
    fn the_commands_do_what_they_say() {
        let f = Folder::new();
        let (w, _) = made(&f);
        let c = |name: &str, input: Value| command(&w, &[], name, &input);
        assert_eq!(status(c("save", json!({ "name": "Work" }))), "ok");
        assert_eq!(status(c("open.key", json!({ "key": 1 }))), "ok");
        wait("the end", || w.going().is_none());
        assert_eq!((status(c("open.key", json!({ "key": 2 }))), status(c("open", json!({ "id": 9 })))), ("failed".into(), "failed".into()));
        assert_eq!((status(c("update", json!({ "id": 1 }))), status(c("before.open", json!({})))), ("ok".into(), "failed".into()));
        assert_eq!(status(c("delete", json!({ "id": 1 }))), "ok");
        assert!(w.look(|s| s.sets().is_empty()) && c("nothing", json!({})).is_none());
        assert!(Manifest::read(MANIFEST).unwrap().0.command("delete").unwrap().destructive);
    }
}
