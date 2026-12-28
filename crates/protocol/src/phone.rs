//! "Send to phone", for modules in which people have a file at hand. The module Phone does the sending; here is only whether it can right
//! now, and how it is asked.
//!
//! Its event [`READY`] is `{"files":true}` while a phone is there that takes files. Its command [`SEND_FILE`] takes `{"paths":[…]}`, whole
//! paths, from 1 to [`MOST`].

use crate::message::code;
use crate::names::{ModuleState, BAR, CORE, MODULES};
use crate::{json, lock, Call, Connection, Outcome, Update, Value};
use std::path::Path;
use std::sync::Mutex;

/// The module.
pub const PHONE: &str = "phone";
/// Its topic that says whether files can be sent.
pub const READY: &str = "phone/ready";
pub const SEND_FILE: &str = "send_file";
/// So many files at once.
pub const MOST: usize = 200;

/// Whether the person has pressed for it, in the bar or with a shortcut. A module that sends a file when it is called asks this first: the
/// phone takes the word of the module for that of the person, and a script must not get around that.
pub fn pressed(call: &Call) -> bool {
    [BAR, CORE].contains(&call.from.as_str())
}

/// Hand it what comes from Core, and it knows whether to offer it. The one who has it subscribes to [`MODULES`].
#[derive(Default)]
pub struct ToPhone(Mutex<Now>);
#[derive(Default)]
struct Now {
    /// While the module is on and we listen to it.
    conn: Option<Connection>,
    ready: bool,
}
impl ToPhone {
    /// For every topic that has changed, whatever it is. True if there is something new about the phone.
    pub fn changed(&self, conn: &Connection, topic: &str, data: &Value) -> bool {
        let mut now = lock(&self.0);
        let was = now.ready;
        match topic {
            MODULES => {
                let on = serde_json::from_value::<ModuleState>(data[PHONE]["state"].clone()).is_ok_and(|s| s == ModuleState::On);
                if on && now.conn.is_none() {
                    now.conn = Some(conn.clone());
                    drop(now);
                    // Only now, because Core does not know the topic before the module is installed.
                    conn.subscribe(READY);
                    return false;
                }
                if !on && now.conn.take().is_some() {
                    now.ready = false;
                    drop(now);
                    conn.unsubscribe(READY);
                    return was;
                }
            }
            READY => now.ready = now.conn.is_some() && data["files"] == true,
            _ => {}
        }
        now.ready != was
    }
    /// The same for a topic that was closed. An older module Phone has none, and the next one may.
    pub fn closed(&self, topic: &str) -> bool {
        topic == READY && {
            let mut now = lock(&self.0);
            now.conn = None;
            std::mem::take(&mut now.ready)
        }
    }
    /// A phone is there and takes files.
    pub fn there(&self) -> bool {
        lock(&self.0).ready
    }
    /// So many files can be sent now.
    pub fn takes(&self, files: usize) -> bool {
        (1..=MOST).contains(&files) && self.there()
    }
    /// Does not wait. `then` runs on the thread that reads, or right here if nothing can be sent.
    pub fn send<P: AsRef<Path>>(&self, paths: &[P], then: impl FnOnce(Outcome) + Send + 'static) {
        let conn = {
            let now = lock(&self.0);
            now.conn.clone().filter(|_| now.ready)
        };
        let Some(conn) = conn else { return then(Outcome::unavailable("The phone is not there.")) };
        // A name that is no text would become that of another file.
        let Some(paths) = paths.iter().map(|p| p.as_ref().to_str()).collect::<Option<Vec<_>>>() else {
            return then(Outcome::failed(code::BAD_INPUT, "The name of a file has characters that cannot be sent."));
        };
        let mut then = Some(then);
        // Choosing "Send to phone" is the word of the person.
        conn.call_then(Call::new(PHONE, SEND_FILE, json!({ "paths": paths })).confirmed(), move |u| {
            if let Update::Done(o) = u {
                if let Some(then) = then.take() {
                    then(o);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ends::duplex;
    use crate::{Handler, Hello, Hub, Reply, Role};
    use std::sync::{mpsc::channel, Arc};
    use std::time::{Duration, Instant};

    const SHORT: Duration = Duration::from_secs(5);

    #[derive(Default)]
    struct Core {
        hub: Hub,
        asked: Mutex<Vec<Call>>,
    }
    impl Core {
        fn state(&self, state: &str) {
            self.hub.set(MODULES, json!({ "phone": { "state": state, "name": "Phone", "version": "1" } })).unwrap();
        }
    }
    impl Handler for Core {
        fn subscribe(&self, conn: &Connection, topic: &str) {
            if self.hub.subscribe(topic, conn).is_none() {
                conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
            }
        }
        fn unsubscribe(&self, conn: &Connection, topic: &str) {
            self.hub.unsubscribe(topic, conn);
        }
        fn call(&self, _: &Connection, call: Call, reply: Reply) {
            lock(&self.asked).push(call);
            reply.finish(Outcome::failed("full", "The phone is full."));
        }
    }
    #[derive(Default)]
    struct Side {
        phone: ToPhone,
        /// How often it said that something was new, and how often a topic was closed.
        news: Mutex<(usize, usize)>,
    }
    impl Handler for Side {
        fn started(&self, conn: &Connection) {
            conn.subscribe(MODULES);
        }
        fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
            let new = self.phone.changed(conn, topic, data);
            lock(&self.news).0 += new as usize;
        }
        fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
            let new = self.phone.closed(topic);
            let mut n = lock(&self.news);
            *n = (n.0 + new as usize, n.1 + 1);
        }
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < SHORT, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn only_the_bar_and_a_shortcut_are_the_person() {
        let from = |who: &str| pressed(&Call { from: who.into(), ..Call::new("capture", "to_phone", json!({ "id": 1 })) });
        assert!(from("bar") && from("core"));
        assert!(!from("tool") && !from("library") && !from(""));
    }

    #[test]
    fn send_to_phone_is_offered_only_while_a_phone_takes_files() {
        let (core, side) = (Arc::new(Core::default()), Arc::new(Side::default()));
        core.state("on");
        let (a, b) = duplex(1 << 16);
        let c = core.clone();
        let there = std::thread::spawn(move || Connection::accept(b, &Hello::new("Core", "1", Role::Core), SHORT, |_| Ok(c)).unwrap());
        let _here = Connection::open(a, &Hello::new("Library", "1", Role::Tool), side.clone(), SHORT).unwrap();
        let _there = there.join().unwrap();
        let ready = |v: Value| core.hub.set(READY, v).unwrap();
        // An older module that does not have the topic. The next one has it.
        until("closed", || lock(&side.news).1 == 1);
        assert!(!side.phone.there());
        ready(json!({ "files": true }));
        core.state("updating");
        core.state("on");
        until("a phone", || side.phone.there());
        assert!(side.phone.takes(1) && side.phone.takes(MOST) && !side.phone.takes(0) && !side.phone.takes(MOST + 1));

        let (to, said) = channel();
        side.phone.send(&[r"C:\Pictures\harbour.jpg", r"C:\Videos\boat.mp4"], move |o| to.send(o).unwrap());
        assert_eq!(said.recv_timeout(SHORT).unwrap(), Outcome::failed("full", "The phone is full."));
        let call = lock(&core.asked).pop().unwrap();
        assert_eq!((call.to.as_str(), call.command.as_str(), call.confirmed), ("phone", "send_file", true));
        assert_eq!(call.input, json!({ "paths": [r"C:\Pictures\harbour.jpg", r"C:\Videos\boat.mp4"] }));

        ready(json!({ "files": false }));
        until("the phone went", || !side.phone.there());
        ready(json!({ "files": true }));
        until("and is back", || side.phone.there());
        // A module that is off has empty topics. Whichever of the two is heard first, nothing is offered.
        core.state("off");
        until("off", || !side.phone.there());
        let (to, said) = channel();
        side.phone.send(&[r"C:\Pictures\harbour.jpg"], move |o| to.send(o).unwrap());
        assert!(matches!(said.recv().unwrap(), Outcome::Unavailable { .. }) && lock(&core.asked).is_empty());
        assert_eq!(lock(&side.news).0, 4, "said once for each");
    }
}
