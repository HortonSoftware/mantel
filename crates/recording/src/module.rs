//! Recording as a module of Core: the button with its panel, the pill while something is recorded, its files, and its commands.
use crate::app::{here, App, Ask as Window, Door};
use crate::live::{lock, Answer, Ask, Face, Going, Live, Pick, Real, Settings};
use crate::sound::Which;
use crate::store::{Entry, Store, PAGE};
use crate::trimmer::clock;
use mantel_capture::store::when;
use mantel_protocol::item::*;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "recording/items";
const FILES: &str = "recording/files";
/// How many recordings the panel shows. All of them are in the library.
const LAST: usize = 3;

fn glyph(g: &str) -> Option<Mark> {
    Some(Mark::Glyph(g.into()))
}
fn button(label: &str, icon: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: glyph(icon), role, press: Press::Action(action) }
}
fn of(command: &str, id: u64) -> Action {
    Action::with(command, json!({ "id": id }))
}
fn save_replay(role: ButtonRole) -> Part {
    button("Save replay", "history", role, Action::new("replay.save"))
}
/// The running time, or the time at which it stands.
fn time(g: &Going) -> Part {
    match g.paused {
        None => Part::Time { running: Running::Since(g.since), role: TextRole::Number },
        Some(t) => Part::Text { text: stands(t), role: TextRole::Number },
    }
}
fn stands(t: u64) -> String {
    let (h, m, s) = (t / 3_600_000, t / 60_000 % 60, t / 1000 % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
/// Whoever is near should be able to see that they are heard.
fn heard(g: &Going) -> Option<Part> {
    let on = g.hear.microphone && g.silent != Some(Which::Microphone);
    on.then(|| Part::Icon { mark: Mark::Glyph("microphone".into()), label: Some("Microphone".into()) })
}
/// What does not work at the moment, although it goes on.
fn missing(g: &Going) -> Option<Part> {
    let text = match (g.lost, g.silent) {
        (true, _) => "The screen cannot be seen at the moment.",
        (_, Some(Which::Microphone)) => "There is no microphone.",
        (_, Some(Which::System)) => "There is no device that plays sound.",
        _ => return None,
    };
    Some(Part::Note { text: text.into(), role: Tone::Warning })
}
fn row(store: &Store, e: &Entry) -> Part {
    let small = store.small(e);
    Part::Row(Row {
        id: e.id.to_string(),
        title: when(e.time),
        detail: Some(clock(e.seconds.floor()).split('.').next().unwrap_or_default().into()),
        icon: if small.is_file() { Some(Mark::Picture(small.to_string_lossy().into_owned())) } else { glyph("video") },
        parts: vec![
            button("Trim", "cut", ButtonRole::Normal, of("trim", e.id)),
            button("Copy", "copy", ButtonRole::Normal, of("copy", e.id)),
            button("Show in folder", "folder", ButtonRole::Normal, of("show", e.id)),
            button("Delete", "trash", ButtonRole::Danger, of("delete", e.id)),
        ],
        action: None,
    })
}

/// What the bar gets to see.
pub fn items(face: &Face, store: &Store) -> Items {
    let s = &face.settings;
    let mut parts = vec![];
    let mut out = Items::new();
    if let Some(g) = &face.going {
        let go = match g.paused {
            None => button("Pause", "pause", ButtonRole::Normal, Action::new("pause")),
            Some(_) => button("Resume", "play", ButtonRole::Normal, Action::new("resume")),
        };
        let stop = || button("Stop", "stop", ButtonRole::Danger, Action::new("stop"));
        let state = if g.paused.is_some() { "Paused" } else { "Recording" };
        let dot = Part::Dot { role: if g.paused.is_some() { Tone::Warning } else { Tone::Bad }, label: state.into() };
        let mut more: Vec<Part> = missing(g).into_iter().collect();
        // Stop is in the line above it already.
        more.push(go.clone());
        let line = [Some(dot), Some(time(g)), heard(g), Some(stop())].into_iter().flatten().collect();
        let pill = Activity { label: state.into(), parts: line, more, urgency: Urgency::High, open: None, action: None };
        out.insert("recording".into(), Item::Activity(pill));
        parts.extend(missing(g));
        parts.extend(heard(g));
        let heading = |text: String| Part::Text { text, role: TextRole::Heading };
        match g.paused {
            // Two texts would be two lines.
            Some(t) => parts.push(heading(format!("Paused at {}", stands(t)))),
            None => parts.extend([heading(state.into()), time(g)]),
        }
        parts.extend([go, stop()]);
    } else {
        parts.push(button("Record", "record", ButtonRole::Primary, Action::new("start")));
        let options = Pick::ALL.iter().map(|p| ChoiceOption { id: p.1.into(), label: p.2.into() }).collect();
        parts.push(Part::Choice { label: "What to record".into(), options, chosen: s.pick.id().into(), action: Action::new("source") });
        parts.push(Part::Switch { label: "Sound".into(), on: s.hear.system, action: Action::new("sound") });
        parts.push(Part::Switch { label: "Microphone".into(), on: s.hear.microphone, action: Action::new("microphone") });
        if let Some(id) = face.saved {
            let parts = vec![Part::Icon { mark: Mark::Glyph("check".into()), label: None }, Part::Text { text: "Saved".into(), role: TextRole::Heading }];
            let more = vec![button("Trim", "cut", ButtonRole::Normal, of("trim", id)), button("Show in folder", "folder", ButtonRole::Normal, of("show", id))];
            out.insert("saved".into(), Item::Activity(Activity { label: "Recording saved".into(), parts, more, urgency: Urgency::Normal, open: None, action: None }));
        }
    }
    if let Some(t) = &face.trouble {
        parts.insert(0, Part::Note { text: t.clone(), role: Tone::Bad });
    }
    parts.push(Part::Switch { label: "Instant replay".into(), on: s.replay, action: Action::new("replay") });
    if face.no_card {
        parts.push(Part::Note { text: "Instant replay needs a graphics card that encodes video.".into(), role: Tone::Warning });
    }
    let mut island = vec![Part::Icon { mark: Mark::Glyph("record".into()), label: Some("Recording".into()) }];
    if face.replay {
        parts.push(save_replay(ButtonRole::Normal));
        island.push(save_replay(ButtonRole::Normal));
    }
    parts.extend(store.newest().take(LAST).map(|e| row(store, e)));
    out.insert("island".into(), Item::Island(Island { label: "Recording".into(), parts: island, open: Some("panel".into()), action: None }));
    out.insert("panel".into(), Item::Panel(Panel { title: "Recording".into(), parts }));
    out
}

/// What all threads share.
struct Shown {
    hub: Hub,
    store: Arc<Mutex<Store>>,
    face: Mutex<Face>,
    /// What is in the topic with the files, so that it goes out only when it is different.
    files: Mutex<Value>,
}
impl Shown {
    fn show(&self) {
        let (items, files) = {
            let (face, store) = (lock(&self.face).clone(), lock(&self.store));
            (items(&face, &store), store.latest())
        };
        let _ = self.hub.set(ITEMS, serde_json::to_value(items).unwrap_or_default());
        let mut was = lock(&self.files);
        if *was != files {
            let _ = self.hub.set(FILES, files.clone());
            *was = files;
        }
    }
}

struct Side {
    shown: Arc<Shown>,
    live: Sender<Ask>,
    door: Door,
    /// How Core calls us.
    module: String,
}
fn answer(reply: Reply) -> Answer {
    Box::new(move |r| {
        reply.finish(match r {
            Ok(()) => Outcome::ok(Value::Null),
            Err(why) => Outcome::failed("failed", &why),
        })
    })
}
impl Side {
    fn ask(&self, a: Ask) {
        let _ = self.live.send(a);
    }
    fn path(&self, call: &Call) -> Option<PathBuf> {
        let s = lock(&self.shown.store);
        s.get(call.input["id"].as_u64()?).map(|e| s.path(e))
    }
    fn start(&self, pick: Option<Pick>, answer: Answer) {
        let face = lock(&self.shown.face).clone();
        if face.going.is_some() {
            return answer(Err("Something is being recorded already.".into()));
        }
        let (pick, hear) = (pick.unwrap_or(face.settings.pick), face.settings.hear);
        match pick {
            Pick::Screen => match here() {
                Some(s) => self.ask(Ask::Start(s, hear, answer)),
                None => answer(Err("There is no screen.".into())),
            },
            _ => self.door.ask(Window::Choose(pick, hear, answer)),
        }
    }
    /// Settings are kept by Core, which tells us when they have changed.
    fn set(&self, conn: &Connection, key: &str, call: &Call, reply: Reply) {
        let input = json!({ "module": self.module, "key": key, "value": call.input["value"] });
        let mut reply = Some(reply);
        conn.call_then(Call::new(names::CORE, names::SETTINGS_SET, input), move |u| {
            if let (Update::Done(o), true) = (u, reply.is_some()) {
                if let Some(r) = reply.take() {
                    r.finish(o);
                }
            }
        });
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.door.ask(Window::Look(Look::read(data)));
        } else if topic == names::settings_topic(&self.module) {
            self.ask(Ask::Set(Settings::read(data)));
        }
    }
    fn call(&self, conn: &Connection, call: Call, reply: Reply) {
        let gone = |reply: Reply| reply.finish(Outcome::failed("gone", "This recording is not there any more."));
        match call.command.as_str() {
            "start" => self.start(call.input["source"].as_str().and_then(Pick::read), answer(reply)),
            "stop" => self.ask(Ask::Stop(answer(reply))),
            "toggle" if lock(&self.shown.face).going.is_some() => self.ask(Ask::Stop(answer(reply))),
            "toggle" => self.start(None, answer(reply)),
            "pause" => self.ask(Ask::Pause(true, answer(reply))),
            "resume" => self.ask(Ask::Pause(false, answer(reply))),
            "replay.save" => self.ask(Ask::Save(answer(reply))),
            key @ ("source" | "sound" | "microphone" | "replay") => self.set(conn, key, &call, reply),
            "trim" => match self.path(&call) {
                Some(_) => self.door.ask(Window::Trim(call.input["id"].as_u64().unwrap_or_default(), answer(reply))),
                None => gone(reply),
            },
            "files.list" => {
                let limit = call.input["limit"].as_u64().unwrap_or(PAGE as u64) as usize;
                let list = lock(&self.shown.store).older(call.input["before"].as_u64(), limit);
                match list {
                    Some(v) => reply.finish(Outcome::ok(v)),
                    None => gone(reply),
                }
            }
            "copy" => match self.path(&call) {
                Some(p) => self.door.ask(Window::Copy(p, answer(reply))),
                None => gone(reply),
            },
            "show" => match self.path(&call) {
                Some(p) => answer(reply)(show(&p).map_err(|e| e.to_string())),
                None => gone(reply),
            },
            "delete" => {
                let done = call.input["id"].as_u64().map_or(Ok(false), |id| lock(&self.shown.store).delete(id));
                self.ask(Ask::Changed);
                match done {
                    Ok(true) => reply.finish(Outcome::ok(Value::Null)),
                    Ok(false) => gone(reply),
                    Err(e) => reply.finish(Outcome::failed("disk", e.to_string())),
                }
            }
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Recording has no such command.")),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.shown.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.shown.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    /// The connection stays until all is written: once it is closed, Core waits less long.
    fn stop(&self, _: &Connection, _: Stop) {
        self.ask(Ask::Quit);
    }
    /// Core has died, or we have closed it ourselves, when nobody hears this any more.
    fn ended(&self, _: &Connection, _: Ended) {
        self.ask(Ask::Quit);
    }
}

/// Opens the folder with the file marked. Explorer must not end with this module.
pub fn show(path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
    // Explorer reads its own command line and wants the quotes exactly there.
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let store = Arc::new(Mutex::new(Store::open(&Path::new(&launch.data).join("videos"))?));
    let shown = Arc::new(Shown { hub: Hub::new(), store: store.clone(), face: Mutex::default(), files: Mutex::default() });
    shown.show();
    let face = shown.clone();
    let (live, to) = Live::new(
        Box::new(Real),
        store.clone(),
        Box::new(move |f| {
            *lock(&face.face) = f.clone();
            face.show();
        }),
    );
    let app = App::new(store, to.clone())?;
    let door = app.door();
    let side = Side { shown, live: to, door: door.clone(), module: launch.module.clone() };
    // When everything is written, the windows go too.
    let writes = std::thread::spawn(move || {
        live.run();
        door.ask(Window::Quit);
    });
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Recording", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let done = app.run();
    let _ = writes.join();
    conn.close();
    Ok(done?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::add;
    use crate::read::tests::Folder;
    use crate::store::tests::video;
    use crate::tape::Hear;
    use mantel_capture::store::now;

    #[test]
    fn the_items_fit_the_manifest() {
        let (manifest, found) = Manifest::read(include_str!("../module.json")).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let dir = Folder::new("items");
        let store = Mutex::new(Store::open(&dir.0).unwrap());
        video(&dir.0.join("Recording a.mp4"), 1, true);
        let id = add(&store, &dir.0.join("Recording a.mp4")).unwrap();
        let hear = Hear { system: true, microphone: true };
        let going = |paused, lost, silent| Some(Going { since: now() - 83_000, paused, lost, hear, silent });
        let on = Settings { replay: true, ..Settings::default() };
        let faces = [
            Face::default(),
            Face { going: going(None, false, None), ..Face::default() },
            Face { going: going(Some(3_683_000), true, None), replay: true, settings: on, ..Face::default() },
            Face { going: going(None, false, Some(Which::Microphone)), ..Face::default() },
            Face { saved: Some(id), trouble: Some("The disk is full, so the recording has ended.".into()), no_card: true, settings: on, ..Face::default() },
        ];
        for f in &faces {
            let all = items(f, &lock(&store));
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            assert_eq!(all.contains_key("recording"), f.going.is_some());
            let line = serde_json::to_string(&all).unwrap();
            assert_eq!(line.contains("Save replay"), f.replay);
            // In the pill and in the panel, but not if there is none.
            let heard = f.going.as_ref().is_some_and(|g| g.silent.is_none());
            assert_eq!(line.matches(r#""glyph":"microphone""#).count(), if heard { 2 } else { 0 });
            assert!(line.contains(" PM") || line.contains(" AM"));
        }
        assert!(serde_json::to_string(&items(&faces[2], &lock(&store))).unwrap().contains("1:01:23"));
    }
    #[test]
    fn the_settings_of_the_manifest_are_the_ones_that_are_read() {
        let (m, _) = Manifest::read(include_str!("../module.json")).unwrap();
        let all: serde_json::Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!(all.len(), 6);
        assert_eq!(Settings::read(&Value::Object(all)), Settings::default());
    }
}
