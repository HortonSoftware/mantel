//! The pointers as a module of Core: a line in the menu, the settings, and the window. It is off until the person switches it on.
use crate::app::{App, Ask, Door};
use crate::desk::{dry, Desk, Dry, Real};
use crate::keeper::Keeper;
use crate::plan::Settings;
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
const ITEMS: &str = "pointers/items";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

pub fn items() -> Items {
    let line = MenuLine { title: "Mouse pointers".into(), icon: Some(Mark::Glyph("cursor".into())), action: Action::new("open"), setup: false };
    Items::from([("menu".to_string(), Item::MenuLine(line))])
}

struct Side {
    hub: Hub,
    door: Door,
    /// How Core calls us.
    module: String,
}
impl Handler for Side {
    fn started(&self, conn: &Connection) {
        // Settings are kept by Core, which tells us when they have changed.
        let (c, door, module) = (conn.clone(), self.door.clone(), self.module.clone());
        self.door.ask(Ask::Keep(Arc::new(move |key, value| {
            let door = door.clone();
            let input = json!({ "module": module, "key": key, "value": value });
            c.call_then(Call::new(names::CORE, names::SETTINGS_SET, input), move |u| {
                if let Update::Done(Outcome::Failed { message, .. } | Outcome::Denied { message }) = u {
                    door.ask(Ask::Trouble(message));
                }
            });
        })));
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.door.ask(Ask::Look(Look::read(data)));
        } else if topic == names::settings_topic(&self.module) {
            self.door.ask(Ask::Set(Settings::read(data)));
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "open" => self.door.ask(Ask::Open(Box::new(move |r| {
                reply.finish(match r {
                    Ok(()) => Outcome::ok(Value::Null),
                    Err(why) => Outcome::failed("failed", why),
                })
            }))),
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "The pointers have no such command.")),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, conn: &Connection, _: Stop) {
        self.door.ask(Ask::Quit);
        conn.close();
    }
    /// Core has died, or we have closed it ourselves.
    fn ended(&self, _: &Connection, _: Ended) {
        self.door.ask(Ask::Quit);
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let desk = || if dry() { Ok(Box::new(Dry) as Box<dyn Desk>) } else { Real::new().map(|r| Box::new(r) as Box<dyn Desk>) };
    let app = App::new(desk, Keeper::new(Path::new(&launch.data))?, dry())?;
    let hub = Hub::new();
    let _ = hub.set(ITEMS, serde_json::to_value(items())?);
    let side = Side { hub, door: app.door(), module: launch.module.clone() };
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Mouse pointers", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let done = app.run();
    conn.close();
    Ok(done?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_fits_and_leaves_the_pointers_alone_at_first() {
        let (m, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let found = check(&items(), &m);
        assert!(found.is_empty(), "{found:?}");
        let all: serde_json::Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!((all.len(), Settings::read(&Value::Object(all))), (5, Settings::default()));
        assert!(!Settings::default().on && !Settings::default().instead);
    }
}
