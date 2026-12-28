//! Capture as a module of Core: its island, the panel with the last picture, and its commands.
use crate::app::{Answer, App, Ask, Door, Ear};
use crate::store::{when, Store};
use mantel_protocol::files::{self, ListInput};
use mantel_protocol::item::*;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::phone::{pressed, ToPhone};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "capture/items";
const FILES: &str = "capture/files";

/// What the bar gets to see. `trouble` is the last thing that went wrong, until something works again.
/// `phone`: there is one that takes files.
pub fn items(store: &Store, trouble: Option<&str>, phone: bool) -> Items {
    let shoot = |label: &str, role| Part::Button { label: label.into(), icon: Some(Mark::Glyph("camera".into())), role, press: Press::Action(Action::new("shoot")) };
    let mut parts = vec![shoot("Take a picture", ButtonRole::Primary)];
    if let Some(t) = trouble {
        parts.push(Part::Note { text: t.into(), role: Tone::Bad });
    }
    match store.last() {
        Some(e) => {
            let id = json!({ "id": e.id });
            let button = |label: &str, glyph: &str, role, command: &str| Part::Button {
                label: label.into(),
                icon: Some(Mark::Glyph(glyph.into())),
                role,
                press: Press::Action(Action::with(command, id.clone())),
            };
            let mut buttons = vec![button("Copy", "copy", ButtonRole::Normal, "copy"), button("Show in folder", "folder", ButtonRole::Normal, "show")];
            if phone {
                buttons.push(button("Send to phone", "phone", ButtonRole::Normal, "to_phone"));
            }
            buttons.push(button("Delete", "trash", ButtonRole::Danger, "delete"));
            parts.push(Part::Row(Row {
                id: e.id.to_string(),
                title: when(e.time),
                detail: Some(format!("{} \u{d7} {}", e.w, e.h)),
                icon: Some(Mark::Picture(store.path(e).to_string_lossy().into_owned())),
                parts: buttons,
                action: Some(Action::with("copy", id.clone())),
                ..Row::default()
            }));
        }
        None => parts.push(Part::Text { text: "No pictures yet".into(), role: TextRole::Caption }),
    }
    Items::from([
        ("island".into(), Item::Island(Island { label: "Capture".into(), parts: vec![shoot("Take a picture", ButtonRole::Normal)], open: Some("recent".into()), action: None })),
        ("recent".into(), Item::Panel(Panel { title: "Capture".into(), parts })),
    ])
}

/// What all threads share.
struct Shown {
    hub: Hub,
    store: Arc<Mutex<Store>>,
    trouble: Mutex<Option<String>>,
    phone: ToPhone,
}
impl Shown {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn tell(&self, trouble: Option<String>) {
        *self.trouble.lock().unwrap_or_else(|e| e.into_inner()) = trouble;
        self.show();
    }
    fn show(&self) {
        let trouble = self.trouble.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (items, files) = {
            let s = self.store();
            (items(&s, trouble.as_deref(), self.phone.there()), s.latest())
        };
        let _ = self.hub.set(ITEMS, serde_json::to_value(items).unwrap_or_default());
        let _ = self.hub.set(FILES, serde_json::to_value(files).unwrap_or_default());
    }
}
impl Ear for Shown {
    fn saved(&self, path: Result<PathBuf, String>) {
        self.tell(path.err().map(|e| format!("The picture could not be saved: {e}")));
    }
    fn copied(&self, ok: bool) {
        self.tell((!ok).then(|| "The picture could not be copied.".into()));
    }
    fn failed(&self, why: &str) {
        self.tell(Some(why.into()));
    }
}

struct Side {
    shown: Arc<Shown>,
    door: Door,
}
impl Side {
    fn picture(&self, call: &Call) -> Option<PathBuf> {
        let s = self.shown.store();
        s.get(call.input["id"].as_u64()?).map(|e| s.path(e))
    }
}
fn answer(reply: Reply) -> Answer {
    Box::new(move |r| {
        reply.finish(match r {
            Ok(()) => Outcome::ok(Value::Null),
            Err(why) => Outcome::failed("failed", &why),
        })
    })
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        // Only for the phone.
        conn.subscribe(names::MODULES);
    }
    fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if self.shown.phone.changed(conn, topic, data) {
            self.shown.show();
        }
        if topic == names::LOOK {
            self.door.ask(Ask::Look(Look::read(data)));
        }
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        if self.shown.phone.closed(topic) {
            self.shown.show();
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let gone = |reply: Reply| reply.finish(Outcome::failed("gone", "This picture is not there any more."));
        match call.command.as_str() {
            "shoot" => self.door.ask(Ask::Shoot(answer(reply))),
            "copy" => match self.picture(&call) {
                Some(p) => self.door.ask(Ask::Copy(p, answer(reply))),
                None => gone(reply),
            },
            "show" => match self.picture(&call) {
                Some(p) => answer(reply)(show(&p).map_err(|e| e.to_string())),
                None => gone(reply),
            },
            "to_phone" if !pressed(&call) => reply.finish(Outcome::denied("Only the person can do that, in the bar.")),
            "to_phone" => match self.picture(&call) {
                Some(p) => self.shown.phone.send(&[p], |o| reply.finish(o)),
                None => gone(reply),
            },
            files::LIST => {
                let found = serde_json::from_value::<ListInput>(call.input).ok().and_then(|i| self.shown.store().older(i.before, i.limit));
                match found {
                    Some(f) => reply.finish(Outcome::ok(serde_json::to_value(f).unwrap_or_default())),
                    None => gone(reply),
                }
            }
            "draw" => {
                let path = PathBuf::from(call.input["path"].as_str().unwrap_or_default());
                if !files::on_drive(&path) {
                    return reply.finish(Outcome::failed(code::BAD_INPUT, "The picture has to be on a drive of this computer."));
                }
                self.door.ask(Ask::Draw(path, answer(reply)));
            }
            "delete" => {
                let done = call.input["id"].as_u64().map_or(Ok(false), |id| self.shown.store().delete(id));
                self.shown.show();
                match done {
                    Ok(true) => reply.finish(Outcome::ok(Value::Null)),
                    Ok(false) => gone(reply),
                    Err(e) => reply.finish(Outcome::failed("disk", e.to_string())),
                }
            }
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Capture has no such command.")),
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
    /// The connection stays until all is written: once it is closed, Core waits less long. If it takes longer than Core allows, Core
    /// ends us.
    fn stop(&self, _: &Connection, _: Stop) {
        self.door.ask(Ask::Quit);
    }
    /// Core has died, or we have closed it ourselves, when nobody hears this any more.
    fn ended(&self, _: &Connection, _: Ended) {
        self.door.ask(Ask::Quit);
    }
}

/// Opens the folder with the picture marked. Explorer must not end with this module.
fn show(path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
    // Explorer reads its own command line and wants the quotes exactly there.
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let store = Arc::new(Mutex::new(Store::open(&Path::new(&launch.data).join("pictures"))?));
    let shown = Arc::new(Shown { hub: Hub::new(), store: store.clone(), trouble: Mutex::new(None), phone: ToPhone::default() });
    shown.show();
    let app = App::new(store, shown.clone(), false)?;
    let side = Side { shown, door: app.door() };
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Capture", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let done = app.run();
    conn.close();
    Ok(done?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shots::Picture;
    use crate::store::Made;

    #[test]
    fn the_items_fit_the_manifest() {
        let (manifest, found) = Manifest::read(include_str!("../module.json")).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let folder = std::env::temp_dir().join(format!("mantel-capture-test-items-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut store = Store::open(&folder).unwrap();
        for with in [false, true] {
            if with {
                store.add(&Made::of(&Picture { w: 2, h: 1, bgra: vec![255; 8] }).unwrap()).unwrap();
            }
            let all = items(&store, with.then_some("The picture could not be copied."), with);
            let found = check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            let line = serde_json::to_string(&all).unwrap();
            assert_eq!(line.contains("Send to phone"), with);
            assert_eq!(line.contains(" PM") || line.contains(" AM"), with);
        }
        assert!(!serde_json::to_string(&items(&store, None, false)).unwrap().contains("to_phone"), "without a phone it is not offered");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
