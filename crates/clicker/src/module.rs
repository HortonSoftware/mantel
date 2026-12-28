//! The clicker as a module of Core: the button with its panel, the pill for as long as it runs, and its commands.
use crate::app::{App, Ask, Door};
use crate::body::{dry, Body, Dry, Real};
use crate::clicker::{Face, Phase};
use crate::lock;
use crate::model::{Model, Settings};
use crate::plan::{At, Plan, BUTTONS, KINDS};
use crate::store::{Preset, Store};
use mantel_protocol::item::*;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "clicker/items";
/// How many presets the panel shows. All of them are in the window.
const FIRST: usize = 4;
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

fn glyph(g: &str) -> Option<Mark> {
    Some(Mark::Glyph(g.into()))
}
fn button(label: &str, icon: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: glyph(icon), role, press: Press::Action(action) }
}
fn stop() -> Part {
    button("Stop", "stop", ButtonRole::Danger, Action::new("stop"))
}
fn choice(label: &str, command: &str, options: &[(&str, &str)], chosen: usize) -> Part {
    let id = options.get(chosen).map_or("", |o| o.0).into();
    Part::Choice { label: label.into(), options: options.iter().map(|o| ChoiceOption { id: o.0.into(), label: o.1.into() }).collect(), chosen: id, action: Action::new(command) }
}
fn row(p: &Preset, current: Option<u64>) -> Part {
    let icon = if current == Some(p.id) { glyph("check") } else { glyph("mouse") };
    Part::Row(Row { id: p.id.to_string(), title: p.name.clone(), detail: Some(p.plan.words()), icon, parts: vec![], action: Some(Action::with("preset.use", json!({ "id": p.id }))), ..Row::default() })
}

/// What the bar gets to see. While it counts down or clicks there always is a pill with Stop.
pub fn items(face: &Face, key: &str, plan: &Plan, presets: &[&Preset], current: Option<u64>) -> Items {
    let heading = |text: &str| Part::Text { text: text.into(), role: TextRole::Heading };
    let mut out = Items::new();
    let mut parts = vec![];
    let mut island = vec![Part::Icon { mark: Mark::Glyph("mouse".into()), label: Some("Auto clicker".into()) }];
    let on = match face.phase {
        Phase::Still => None,
        Phase::Counting(t) => Some(("Starting", Tone::Warning, Running::Until(t))),
        Phase::Running { since, until } => Some(("Clicking", Tone::Bad, until.map_or(Running::Since(since), Running::Until))),
    };
    if let Some((label, role, running)) = on {
        let dot = || Part::Dot { role, label: label.into() };
        let time = Part::Time { running, role: TextRole::Number };
        let way_out = Part::Text { text: format!("{key} stops it"), role: TextRole::Caption };
        let pill = Activity {
            label: label.into(),
            parts: vec![dot(), time.clone(), stop()],
            more: vec![Part::Text { text: plan.words(), role: TextRole::Body }, way_out.clone()],
            urgency: Urgency::High,
            open: None,
            action: None,
        };
        out.insert("clicking".into(), Item::Activity(pill));
        island.push(dot());
        parts.extend([heading(label), time, Part::Text { text: plan.words(), role: TextRole::Body }, stop(), way_out]);
    } else {
        if let Some(t) = face.why.and_then(|w| w.text()) {
            parts.push(Part::Note { text: t.into(), role: Tone::Warning });
        }
        parts.push(button("Start", "play", ButtonRole::Primary, Action::new("toggle")));
        parts.push(choice("Button", "button", &BUTTONS.map(|b| (b.1, b.2)), plan.button as usize));
        parts.push(choice("How", "kind", &KINDS.map(|k| (k.1, k.2)), plan.kind as usize));
        let place = if plan.at == At::Places { crate::plan::places(plan.places.len()) } else { "At the pointer".into() };
        parts.push(Part::Row(Row { id: "more".into(), title: plan.speed(), detail: Some(place), icon: glyph("settings"), parts: vec![], action: Some(Action::new("open")), ..Row::default() }));
        parts.extend(presets.iter().take(FIRST).map(|p| row(p, current)));
    }
    out.insert("island".into(), Item::Island(Island { label: "Auto clicker".into(), parts: island, open: Some("panel".into()), action: None }));
    out.insert("panel".into(), Item::Panel(Panel { title: "Auto clicker".into(), parts }));
    out
}
fn show(hub: &Hub, m: &Model) {
    // The thread of the run and those of the commands come here. One after the other, or an older state could be sent last and the bar
    // would not show that it runs.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let (face, key, plan) = (m.face(), m.settings().key.name(), m.plan());
    let all = m.look(|s| items(&face, key, &plan, &s.presets(), s.current()));
    let _ = hub.set(ITEMS, serde_json::to_value(all).unwrap_or_default());
}

struct Side {
    hub: Hub,
    model: Arc<Model>,
    door: Door,
    /// How Core calls us.
    module: String,
}
fn outcome(r: Result<(), String>) -> Outcome {
    match r {
        Ok(()) => Outcome::ok(Value::Null),
        Err(why) => Outcome::failed("failed", why),
    }
}

/// All that needs no window. None: there is no such command. `from` is what Core says about who asks.
pub fn command(m: &Model, name: &str, from: &str, input: &Value) -> Option<Outcome> {
    let id = || input["id"].as_u64().unwrap_or_default();
    let word = || input["value"].as_str().unwrap_or_default();
    Some(match name {
        // Core has let it through only with the word of the person.
        "start" => outcome(input["preset"].as_u64().map_or(Ok(()), |id| m.edit(|s| s.take(id))).and_then(|()| m.start())),
        "stop" => {
            // One that does not run is where it should be.
            m.stop();
            Outcome::ok(Value::Null)
        }
        "toggle" => match from {
            names::CORE => outcome(m.pressed()),
            names::BAR if m.stop() => Outcome::ok(Value::Null),
            names::BAR => outcome(m.start()),
            // It is not marked as destructive, or it could have no shortcut. So it is looked at here who asks.
            _ => Outcome::denied("Only the person can do that. Use start, once the person has agreed."),
        },
        "button" => outcome(m.change(|p| p.button = BUTTONS.iter().find(|b| b.1 == word()).map_or(p.button, |b| b.0))),
        "kind" => outcome(m.change(|p| p.kind = KINDS.iter().find(|k| k.1 == word()).map_or(p.kind, |k| k.0))),
        "preset.use" => outcome(m.edit(|s| s.take(id()))),
        "preset.list" => Outcome::ok(m.look(|s| json!({ "presets": s.presets().iter().map(|p| json!({ "id": p.id, "name": p.name, "about": p.plan.words(), "uses": p.uses })).collect::<Vec<_>>() }))),
        "preset.save" => match m.edit(|s| s.save(input["name"].as_str().unwrap_or_default())) {
            Ok(id) => Outcome::ok(json!({ "id": id })),
            Err(why) => Outcome::failed("failed", why),
        },
        "preset.delete" => outcome(m.edit(|s| s.delete(id()))),
        _ => return None,
    })
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.door.ask(Ask::Look(Look::read(data)));
        } else if topic == names::settings_topic(&self.module) {
            self.model.set(Settings::read(data));
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let answer = |reply: Reply| Box::new(move |r| reply.finish(outcome(r)));
        match call.command.as_str() {
            "open" => self.door.ask(Ask::Open(answer(reply))),
            "places" => self.door.ask(Ask::Choose(answer(reply))),
            name => reply.finish(command(&self.model, name, &call.from, &call.input).unwrap_or_else(|| Outcome::failed(code::UNKNOWN_COMMAND, "The clicker has no such command."))),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            return conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
        self.model.seen(self.hub.listeners(ITEMS) > 0);
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
        self.model.seen(self.hub.listeners(ITEMS) > 0);
    }
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, conn: &Connection, _: Stop) {
        self.model.end();
        conn.close();
    }
    /// Core has died, or we have closed it ourselves.
    fn ended(&self, _: &Connection, _: Ended) {
        self.model.end();
        self.door.ask(Ask::Quit);
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let body: Box<dyn Body> = if dry() { Box::new(Dry) } else { Box::new(Real) };
    let model = Arc::new(Model::new(Store::open(Path::new(&launch.data))?, body));
    let app = App::new(model.clone())?;
    let door = app.door();
    let hub = Hub::new();
    show(&hub, &model);
    let (h, m, d) = (hub.clone(), Arc::downgrade(&model), door.clone());
    model.on_change(move || {
        if let Some(m) = m.upgrade() {
            show(&h, &m);
            d.ask(Ask::Repaint);
        }
    });
    let side = Side { hub, model: model.clone(), door, module: launch.module.clone() };
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Auto clicker", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let done = app.run();
    model.end();
    conn.close();
    Ok(done?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brake::Why;
    use crate::model::tests::{model, wait};
    use crate::store::tests::Folder;

    fn status(o: Option<Outcome>) -> String {
        serde_json::to_value(o.expect("there is such a command")).unwrap()["status"].as_str().unwrap().to_string()
    }

    #[test]
    fn the_items_fit_the_manifest_and_always_say_that_it_runs() {
        let (manifest, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let f = Folder::new();
        let s = Store::open(&f.0).unwrap();
        let faces = [
            Face::default(),
            Face { phase: Phase::Still, why: Some(Why::Corner) },
            Face { phase: Phase::Counting(1_790_000_000_000), why: None },
            Face { phase: Phase::Running { since: 1_790_000_000_000, until: None }, why: None },
            Face { phase: Phase::Running { since: 1_790_000_000_000, until: Some(1_790_000_060_000) }, why: None },
        ];
        for face in &faces {
            let all = items(face, "Esc", s.now(), &s.presets(), s.current());
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            assert_eq!(all.contains_key("clicking"), face.on());
            let line = serde_json::to_string(&all).unwrap();
            assert_eq!(line.matches(r#""command":"stop""#).count(), if face.on() { 2 } else { 0 }, "in the pill and in the panel");
            assert_eq!(line.contains("corner"), face.why.is_some());
        }
    }
    #[test]
    fn agents_cannot_start_it_unasked() {
        let (manifest, _) = Manifest::read(MANIFEST).unwrap();
        assert!(manifest.command("start").unwrap().destructive && !manifest.command("stop").unwrap().destructive);
        // Nothing else that anybody but the person can call starts anything.
        let f = Folder::new();
        let (m, log) = model(&f);
        m.seen(true);
        for from in ["tool", "capture", ""] {
            assert_eq!(status(command(&m, "toggle", from, &Value::Null)), "denied");
            for c in manifest.commands.iter().filter(|c| !c.destructive && !["toggle", "open", "places"].contains(&c.name.as_str())) {
                command(&m, &c.name, from, &json!({ "id": 1, "value": "left", "name": "Boat" }));
                assert!(!m.face().on(), "{}", c.name);
            }
        }
        assert!(log.all("down").is_empty());
        assert_eq!(status(command(&m, "toggle", "core", &Value::Null)), "ok");
        wait("a click", || !log.all("down").is_empty());
        assert_eq!(status(command(&m, "stop", "tool", &Value::Null)), "ok", "but anybody may stop it");
        wait("the end", || !m.face().on());
        assert_eq!(status(command(&m, "toggle", "bar", &Value::Null)), "ok");
        assert!(matches!(m.face().phase, Phase::Counting(_)), "from the bar there is time to get to the place");
        assert_eq!(status(command(&m, "toggle", "bar", &Value::Null)), "ok");
        wait("the end", || !m.face().on());
    }
    #[test]
    fn the_settings_of_the_manifest_are_the_ones_that_are_read() {
        let (m, _) = Manifest::read(MANIFEST).unwrap();
        let all: serde_json::Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!((all.len(), Settings::read(&Value::Object(all))), (2, Settings::default()));
        assert_eq!(Settings::read(&json!({ "stop_with": "F8", "count_down": "10" })), Settings { key: crate::watch::StopKey::F8, count: 10 });
        assert_eq!(Settings::read(&json!({ "stop_with": "", "count_down": "-1" })), Settings::default(), "there always is a key");
    }
}
