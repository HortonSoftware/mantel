//! Recording as a module of Core: the button with its panel, the pill while something is recorded, its files, and its commands.
use crate::app::{here, App, Ask as Window, Door};
use crate::footage::{Kind, Mark as Moment};
use crate::live::{lock, Answer, Ask, Back, Background, Face, Going, Live, Pick, Real, Settings, Shelf};
use crate::sound::Which;
use crate::store::{Entry, Store, PAGE};
use crate::trimmer::clock;
use mantel_capture::store::{now, when};
use mantel_protocol::files::{File, FileKind, Files};
use mantel_protocol::item::*;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::phone::{pressed, ToPhone};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::collections::{HashMap, HashSet};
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

fn microphone(face: &Face, parts: &mut Vec<Part>) {
    let mut options = vec![ChoiceOption { id: String::new(), label: "Windows default".into() }];
    for (i, (id, name)) in face.devices.iter().enumerate() {
        let n = face.devices[..i].iter().filter(|d| d.1 == *name).count() + 1;
        let label = if n == 1 { name.clone() } else { format!("{name} ({n})") };
        options.push(ChoiceOption { id: id.clone(), label });
    }
    if !options.iter().any(|o| o.id == face.device) {
        options.insert(1, ChoiceOption { id: face.device.clone(), label: "Disconnected microphone".into() });
    }
    // Allow a choice before the switch is turned on, including when replay is already running.
    if options.len() > 1 {
        parts.push(Part::Choice { label: "Microphone input".into(), options, chosen: face.device.clone(), action: Action::new("microphone_device") });
    }
    if face.settings.hear.microphone || face.background.microphone || face.going.as_ref().is_some_and(|g| g.hear.microphone) {
        let volume = face.settings.volume;
        let mut levels = [25, 50, 75, 100, 150];
        // A precise percentage from Settings replaces the closest preset.
        if let Some(near) = levels.iter_mut().min_by_key(|n| volume.abs_diff(**n)) {
            *near = volume;
        }
        let options = levels.map(|n| ChoiceOption { id: n.to_string(), label: format!("{n}%") }).into();
        parts.push(Part::Choice { label: "Microphone volume".into(), options, chosen: volume.to_string(), action: Action::new("microphone_volume") });
    }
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
        ..Row::default()
    })
}

/// "1 hr 50 min".
fn long(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} hr"),
        (h, m) => format!("{h} hr {m} min"),
    }
}
/// What background recording shows all the time, so that nobody is recorded without seeing it.
fn quiet(face: &Face) -> Vec<Part> {
    let (role, label) = match &face.back {
        Back::Off => return vec![],
        Back::Runs => (Tone::Active, "Recording in the background"),
        Back::Paused => (Tone::Neutral, "Background recording is paused"),
        Back::Waits => (Tone::Neutral, "Background recording waits for the screen"),
        Back::Full | Back::Broken(_) => (Tone::Warning, "Background recording has stopped"),
    };
    let mut out = vec![Part::Dot { role, label: label.into() }];
    if face.back == Back::Runs && face.background.microphone {
        out.push(Part::Icon { mark: Mark::Glyph("microphone".into()), label: Some("Microphone".into()) });
    }
    out
}
/// Background recording in the panel.
fn background(face: &Face) -> Vec<Part> {
    let mut out = vec![Part::Switch { label: "Background recording".into(), on: face.background.on, action: Action::new("background") }];
    let state = match &face.back {
        Back::Paused => Some("Paused"),
        Back::Waits => Some("The screen is off"),
        _ => None,
    };
    match &face.back {
        Back::Full => out.push(Part::Note { text: "The disk is nearly full. Background recording goes on when there is room.".into(), role: Tone::Warning }),
        Back::Broken(why) => out.push(Part::Note { text: why.clone(), role: Tone::Bad }),
        _ => {}
    }
    match &face.back {
        Back::Off => {}
        Back::Paused => out.push(button("Resume", "play", ButtonRole::Normal, Action::new("background.resume"))),
        _ => out.push(button("Pause", "pause", ButtonRole::Normal, Action::new("background.pause"))),
    }
    if face.back == Back::Runs {
        out.push(button("Add marker", "flag", ButtonRole::Normal, Action::new("mark")));
    }
    let words: Vec<String> = state.map(String::from).into_iter().chain(face.kept.map(|m| format!("{} kept", long(m)))).collect();
    if !words.is_empty() {
        out.push(Part::Text { text: words.join(", "), role: TextRole::Caption });
    }
    if face.kept.is_some() {
        out.push(button("Open timeline", "video", ButtonRole::Normal, Action::new("timeline")));
        out.push(button("Delete all footage", "trash", ButtonRole::Danger, Action::new("footage.delete")));
    }
    out
}

/// What the bar gets to see. `phone`: there is one that takes files.
pub fn items(face: &Face, store: &Store, phone: bool) -> Items {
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
            let mut more = vec![button("Trim", "cut", ButtonRole::Normal, of("trim", id)), button("Show in folder", "folder", ButtonRole::Normal, of("show", id))];
            if phone {
                more.push(button("Send to phone", "phone", ButtonRole::Normal, of("to_phone", id)));
            }
            out.insert("saved".into(), Item::Activity(Activity { label: "Recording saved".into(), parts, more, urgency: Urgency::Normal, open: None, action: None }));
        }
    }
    microphone(face, &mut parts);
    if let Some(t) = &face.trouble {
        parts.insert(0, Part::Note { text: t.clone(), role: Tone::Bad });
    }
    if face.combined {
        parts.push(Part::Note { text: "Windows couldn’t separate the game. Its sound stays with the computer’s sound.".into(), role: Tone::Warning });
    }
    parts.push(Part::Switch { label: "Instant replay".into(), on: s.replay, action: Action::new("replay") });
    if s.replay {
        let options = ["60", "120", "144"].map(|n| ChoiceOption { id: n.into(), label: n.into() }).into();
        parts.push(Part::Choice { label: "Replay pictures a second".into(), options, chosen: s.replay_fps.to_string(), action: Action::new("replay_fps") });
    }
    if face.no_card {
        parts.push(Part::Note { text: "Instant replay needs a graphics card that encodes video.".into(), role: Tone::Warning });
    }
    let mut island = vec![Part::Icon { mark: Mark::Glyph("record".into()), label: Some("Recording".into()) }];
    island.extend(quiet(face));
    if face.replay || face.back == Back::Runs {
        parts.push(save_replay(ButtonRole::Normal));
        island.push(save_replay(ButtonRole::Normal));
    }
    parts.extend(background(face));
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
    phone: ToPhone,
}
impl Shown {
    fn show(&self) {
        let (items, files) = {
            let (face, store) = (lock(&self.face).clone(), lock(&self.store));
            (items(&face, &store, self.phone.there()), store.latest())
        };
        let _ = self.hub.set(ITEMS, serde_json::to_value(items).unwrap_or_default());
        let mut was = lock(&self.files);
        if *was != files {
            let _ = self.hub.set(FILES, files.clone());
            *was = files;
        }
    }
}

/// How old a picture can be that is still marked. An older one only came late.
const JUST: u64 = 60_000;
/// The pictures that other modules have taken, by the newest one that is known of each.
#[derive(Default)]
struct Pictures(HashMap<String, u64>);
impl Pictures {
    /// Which of them have just been taken. What is there at first was there before.
    fn fresh(&mut self, module: &str, all: &Files, now: u64) -> Vec<File> {
        // The topic of a module that is off is empty.
        if all.count.is_none() {
            return vec![];
        }
        let newest = all.files.iter().map(|f| f.id).max().unwrap_or(0);
        let Some(known) = self.0.insert(module.into(), newest) else { return vec![] };
        self.0.insert(module.into(), newest.max(known));
        all.files.iter().filter(|f| f.id > known && f.kind == FileKind::Picture && now.abs_diff(f.time) < JUST).cloned().collect()
    }
}

struct Side {
    shown: Arc<Shown>,
    live: Sender<Ask>,
    door: Door,
    shelf: Shelf,
    /// Which other modules are on, and what they have taken.
    on: Arc<Mutex<HashSet<String>>>,
    pictures: Mutex<Pictures>,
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
    /// Listens to all other modules that make files.
    fn modules(&self, conn: &Connection, all: &Value) {
        let Ok(all) = serde_json::from_value::<names::Modules>(all.clone()) else { return };
        let now: HashSet<String> = all.into_iter().filter(|(m, s)| s.state == names::ModuleState::On && *m != self.module).map(|(m, _)| m).collect();
        let was = std::mem::replace(&mut *lock(&self.on), now.clone());
        was.difference(&now).for_each(|m| conn.unsubscribe(&names::topic(m, files::FILES)));
        for m in now.difference(&was) {
            let (m, c, on) = (m.clone(), conn.clone(), self.on.clone());
            conn.call_then(Call::new(names::CORE, names::MODULE_MANIFEST, json!({ "module": m })), move |u| {
                let Update::Done(Outcome::Ok { value }) = u else { return };
                let files = serde_json::from_value::<Manifest>(value).is_ok_and(|m| m.events.iter().any(|e| e.name == files::FILES));
                // It may have ended in the meantime.
                if files && lock(&on).contains(&m) {
                    c.subscribe(&names::topic(&m, files::FILES));
                }
            });
        }
    }
    /// Settings are kept by Core, which tells us when they have changed.
    fn set(&self, conn: &Connection, key: &str, value: &Value, reply: Reply) {
        let input = json!({ "module": self.module, "key": key, "value": value });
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
        conn.subscribe(names::MODULES);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if self.shown.phone.changed(conn, topic, data) {
            self.shown.show();
        }
        if topic == names::LOOK {
            self.door.ask(Window::Look(Look::read(data)));
        } else if topic == names::settings_topic(&self.module) {
            self.ask(Ask::All(Settings::read(data), Background::read(data)));
        } else if topic == names::MODULES {
            self.modules(conn, data);
        } else if let Some((module, files::FILES)) = names::split_topic(topic) {
            for f in lock(&self.pictures).fresh(module, &Files::read(data), now()) {
                // Without footage there is nothing to mark.
                self.ask(Ask::Mark(Moment::new(Kind::Picture, f.time, Some(f.path)), Box::new(|_| {})));
            }
        }
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        if self.shown.phone.closed(topic) {
            self.shown.show();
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
            key @ ("source" | "sound" | "microphone" | "replay" | "replay_fps" | "background") => self.set(conn, key, &call.input["value"], reply),
            "microphone_device" => self.ask(Ask::Device(call.input["value"].as_str().unwrap_or_default().into(), answer(reply))),
            "microphone_volume" => match call.input["value"].as_str().and_then(|v| v.parse::<u32>().ok()).filter(|v| *v <= 200) {
                Some(n) => self.set(conn, "microphone_volume", &json!(n), reply),
                None => answer(reply)(Err("Choose a volume from 0 to 200 percent.".into())),
            },
            "background.pause" => self.ask(Ask::Hold(true, answer(reply))),
            "background.resume" => self.ask(Ask::Hold(false, answer(reply))),
            "mark" => self.ask(Ask::Mark(Moment::new(Kind::Marker, now(), None), answer(reply))),
            "timeline" => {
                let footage = lock(&self.shelf).clone();
                match footage {
                    Some(f) => self.door.ask(Window::Timeline(f, self.shelf.clone(), answer(reply))),
                    None => answer(reply)(Err("There is no footage yet.".into())),
                }
            }
            "footage.delete" => self.ask(Ask::Forget(answer(reply))),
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
            "to_phone" if !pressed(&call) => reply.finish(Outcome::denied("Only the person can do that, in the bar.")),
            "to_phone" => match self.path(&call) {
                Some(p) => self.shown.phone.send(&[p], |o| reply.finish(o)),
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
    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        if items.iter().any(|i| i.item == "panel") {
            self.ask(Ask::Devices);
        }
    }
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
    let shown = Arc::new(Shown { hub: Hub::new(), store: store.clone(), face: Mutex::default(), files: Mutex::default(), phone: ToPhone::default() });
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
    let live = live.with(Path::new(&launch.data));
    let shelf = live.shelf();
    let app = App::new(store, to.clone())?;
    let door = app.door();
    let side = Side { shown, live: to, door: door.clone(), shelf, on: Arc::default(), pictures: Mutex::default(), module: launch.module.clone() };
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

    #[test]
    fn recording_panel_offers_devices_volume_and_replay_rate() {
        let (manifest, _) = Manifest::read(include_str!("../module.json")).unwrap();
        let dir = Folder::new("inputs");
        let store = Store::open(&dir.0).unwrap();
        let mut f = Face {
            devices: vec![("a".into(), "Desk microphone".into()), ("b".into(), "USB headset".into())],
            device: "b".into(),
            settings: Settings::read(&json!({"replay":true, "replay_fps":"144", "microphone":true, "microphone_volume":75})),
            replay: true,
            ..Face::default()
        };
        let all = items(&f, &store, false);
        assert!(check(&all, &manifest).is_empty());
        let chosen = |items: &Items, key: &str| {
            let Item::Panel(p) = &items["panel"] else { panic!() };
            p.parts
                .iter()
                .find_map(|part| match part {
                    Part::Choice { action, options, chosen, .. } if action.command == key => options.iter().find(|o| o.id == *chosen).map(|o| o.label.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(chosen(&all, "microphone_device"), "USB headset");
        assert_eq!(chosen(&all, "microphone_volume"), "75%");
        assert_eq!(chosen(&all, "replay_fps"), "144");
        f.devices.pop();
        f.settings.volume = 83;
        let missing = items(&f, &store, false);
        assert!(check(&missing, &manifest).is_empty());
        assert_eq!(chosen(&missing, "microphone_device"), "Disconnected microphone");
        assert_eq!(chosen(&missing, "microphone_volume"), "83%");
        f.device.clear();
        assert_eq!(chosen(&items(&f, &store, false), "microphone_device"), "Windows default");
    }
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
            let all = items(f, &lock(&store), true);
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            assert_eq!(all.contains_key("recording"), f.going.is_some());
            let line = serde_json::to_string(&all).unwrap();
            assert_eq!(line.contains("Save replay"), f.replay);
            // In the pill and in the panel, but not if there is none.
            let heard = f.going.as_ref().is_some_and(|g| g.silent.is_none());
            assert_eq!(line.matches(r#""glyph":"microphone""#).count(), if heard { 2 } else { 0 });
            assert!(line.contains(" PM") || line.contains(" AM"));
            // On the card of what was just saved, and only with a phone.
            assert_eq!(line.matches("Send to phone").count(), f.saved.iter().count());
            assert!(!serde_json::to_string(&items(f, &lock(&store), false)).unwrap().contains("to_phone"));
        }
        assert!(serde_json::to_string(&items(&faces[2], &lock(&store), false)).unwrap().contains("1:01:23"));
    }
    /// The phone finds its buttons in these. If this has to change, look at `crates/phone/src/pc.rs`, too.
    #[test]
    fn the_phone_knows_what_is_shown_here() {
        let shown: Value = serde_json::from_str(include_str!("../../phone/samples/shown.json")).unwrap();
        let dir = Folder::new("items-phone");
        let store = Store::open(&dir.0).unwrap();
        let hear = Hear { system: false, microphone: false };
        let going = |paused| Some(Going { since: 1_790_000_000_000, paused, lost: false, hear, silent: None });
        let faces = [
            ("idle", Face::default()),
            ("replay", Face { replay: true, ..Face::default() }),
            ("runs", Face { going: going(None), ..Face::default() }),
            ("paused", Face { going: going(Some(65_000)), replay: true, ..Face::default() }),
        ];
        let one = |(name, face): &(&str, Face)| {
            let mut all = serde_json::to_value(items(face, &store, false)).unwrap();
            all.as_object_mut().unwrap().remove("panel");
            (name.to_string(), all)
        };
        assert_eq!(Value::Object(faces.iter().map(one).collect()), shown["recording"]);
    }
    #[test]
    fn background_recording_can_always_be_seen() {
        let (manifest, _) = Manifest::read(include_str!("../module.json")).unwrap();
        let dir = Folder::new("items-back");
        let store = Store::open(&dir.0).unwrap();
        let on = Background { on: true, microphone: true, ..Background::default() };
        let line = |back: Back, kept| {
            let all = items(&Face { background: on.clone(), back, kept, ..Face::default() }, &store, false);
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            // It goes on all day. An update must not wait for it, as it does for an activity that is not of low urgency.
            assert!(all.values().all(|i| !matches!(i, Item::Activity(a) if a.urgency != Urgency::Low)));
            (serde_json::to_string(&all["island"]).unwrap(), serde_json::to_string(&all["panel"]).unwrap())
        };
        let (island, panel) = line(Back::Runs, Some(110));
        assert!(island.contains(r#""role":"active""#) && island.contains("microphone") && island.contains("Save replay"));
        assert!(panel.contains("1 hr 50 min kept") && panel.contains("background.pause") && panel.contains("footage.delete") && panel.contains("timeline"));
        let (island, panel) = line(Back::Paused, Some(3));
        assert!(!island.contains("active") && !island.contains("microphone") && panel.contains("Paused, 3 min kept") && panel.contains("background.resume"));
        assert!(line(Back::Full, None).1.contains("nearly full") && line(Back::Broken("No folder.".into()), None).1.contains("No folder."));
        assert!(line(Back::Broken("No card.".into()), None).0.contains(r#""role":"warning""#), "it is on and nothing is recorded");
        assert!(!line(Back::Off, None).0.contains("dot"));
    }
    #[test]
    fn only_pictures_that_were_just_taken_are_marked() {
        let mut p = Pictures::default();
        let all = |v: &[(u64, u64, &str)]| {
            let files: Vec<Value> = v.iter().map(|(id, time, kind)| json!({ "id": id, "kind": kind, "path": "C:\\a.png", "name": "a", "time": time, "width": 1, "height": 1, "bytes": 1 })).collect();
            Files::read(&json!({ "count": files.len(), "files": files }))
        };
        let ids = |v: Vec<File>| v.iter().map(|f| f.id).collect::<Vec<_>>();
        let now = 10_000_000;
        assert!(p.fresh("capture", &Files::read(&json!({})), now).is_empty());
        assert!(p.fresh("capture", &all(&[(4, now, "picture")]), now).is_empty(), "it was there before");
        assert_eq!(ids(p.fresh("capture", &all(&[(7, now - 500, "picture"), (6, now, "video"), (5, now - 100_000, "picture"), (4, now, "picture")]), now)), [7]);
        assert!(p.fresh("capture", &Files::read(&json!({})), now).is_empty());
        assert!(p.fresh("capture", &all(&[(7, now - 500, "picture")]), now).is_empty(), "the module was off for a moment");
        // The very first one of a module that had none.
        assert!(p.fresh("other", &all(&[]), now).is_empty());
        assert_eq!(ids(p.fresh("other", &all(&[(1, now, "picture")]), now)), [1]);
    }
    #[test]
    fn the_settings_of_the_manifest_are_the_ones_that_are_read() {
        let (m, _) = Manifest::read(include_str!("../module.json")).unwrap();
        let all: serde_json::Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!(all.len(), 15);
        let all = Value::Object(all);
        assert_eq!(Settings::read(&all), Settings::default());
        assert_eq!(Background::read(&all), Background::default());
        assert!(!Background::default().on && !Background::default().microphone);
        let v = json!({ "background": true, "background_hours": "0.5", "background_size": "100", "background_rate": "30", "background_fps": "144", "background_folder": "D:\\Footage" });
        let b = Background::read(&v);
        assert_eq!((b.on, b.long, b.bytes, b.bits, b.fps, b.folder), (true, 1800 * 90_000, 100 << 30, 30_000_000, 144, Some("D:\\Footage".into())));
    }
}
