//! The conversation with Core: one line for the bar, and two commands.
use crate::player::{Face, Mouse, Player};
use crate::store::Store;
use crate::{lock, HOST};
use mantel_browser::native;
use mantel_browser::setup::{Done, Door};
use mantel_protocol::item::*;
use mantel_protocol::message::{code, ItemRef, Stop, StopReason};
use mantel_protocol::*;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "miniplayer/items";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

/// A line in the menu of the bar, which the bar also offers beside what is playing. There is none if there is nothing to do.
pub fn items(face: Face, known: bool) -> Items {
    let line =
        |title: &str, glyph: &str, command: &str| Item::MenuLine(MenuLine { title: title.into(), icon: Some(Mark::Glyph(glyph.into())), action: Action::new(command), setup: command == "open" });
    let mut out = Items::new();
    if face.out {
        out.insert("video".into(), line("Back to its tab", "restore", "toggle"));
    } else if face.can {
        out.insert("video".into(), line("Mini player", "open", "toggle"));
    } else if !known {
        out.insert("setup".into(), line("Set up the mini player", "video", "open"));
    }
    out
}

struct Side {
    hub: Hub,
    /// None: another copy of this module has the browser.
    player: Option<Player>,
    store: Arc<Mutex<Store>>,
    setup: Door,
    data: PathBuf,
    over: Mutex<Sender<()>>,
    since: Instant,
    /// The person was told that the extension is not there, though it was once. Until it is, the bar offers the set-up again.
    told: Arc<AtomicBool>,
}
/// The extension tries again every half minute.
const DIALS: Duration = Duration::from_secs(40);
/// Why no extension is connected.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Missing {
    /// It never was, or the person was told and asks again.
    SetUp,
    /// Browser or module have only just been started.
    Soon,
    /// The browser that has it is not open. Another one may be.
    Closed,
    /// It was removed, or this is another profile, or Developer mode was switched off.
    Gone,
}
/// `open`: for how long the browser that has it has been running. `here`: for how long we have.
fn missing(known: bool, told: bool, open: Option<Duration>, here: Duration) -> Missing {
    match open {
        _ if !known => Missing::SetUp,
        None => Missing::Closed,
        Some(open) if open.min(here) < DIALS => Missing::Soon,
        _ if told => Missing::SetUp,
        _ => Missing::Gone,
    }
}
/// Said once the extension has been here.
pub const DONE: Done = ("The mini player works", "Play a video. The button for it is beside what is playing in the bar.");
impl Side {
    fn toggle(&self, p: &Player, reply: Reply) {
        if !p.face().joined {
            let (known, browser) = {
                let s = lock(&self.store);
                (s.now.known, s.now.browser.clone())
            };
            let open = native::runs((!browser.is_empty()).then_some(browser.as_str()));
            let name = native::called(&browser);
            let why = match missing(known, self.told.load(SeqCst), open, self.since.elapsed()) {
                Missing::SetUp => return reply.finish(self.open(browser.strip_suffix(".exe"))),
                Missing::Soon => "The browser is not connected yet. Try again in half a minute.".into(),
                Missing::Closed => format!("Play a video in {name} first."),
                Missing::Gone => {
                    self.told.store(true, SeqCst);
                    let _ = self.hub.set(ITEMS, json!(items(p.face(), false)));
                    format!("{name} is open without the mini player, perhaps in another profile. Try again to set it up there.")
                }
            };
            return reply.finish(Outcome::failed("failed", why));
        }
        p.toggle(Box::new(move |r| {
            reply.finish(match r {
                Ok(()) => Outcome::ok(Value::Null),
                Err(why) => Outcome::failed("failed", why),
            })
        }));
    }
    fn open(&self, browser: Option<&str>) -> Outcome {
        let Some(p) = &self.player else { return Outcome::failed("taken", "Another Mantel is running, and it has the mini player.") };
        if p.face().joined {
            return Outcome::failed("done", "The mini player is set up. Play a video in the browser.");
        }
        let program = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => return Outcome::failed("failed", e.to_string()),
        };
        if native::register(&HOST, &program, &self.data).is_err() {
            return Outcome::failed("failed", "The browser could not be told about the mini player.");
        }
        self.setup.open("Mini player", program.with_file_name("extension"), native::browser(browser));
        if self.player.as_ref().is_some_and(|p| p.face().joined) {
            self.setup.done(DONE);
        }
        Outcome::ok(Value::Null)
    }
    /// The tab goes home first. Browsers are told about us only while we are there.
    fn end(&self) {
        if let Some(p) = &self.player {
            p.end();
            native::unregister(&HOST, &self.data);
        }
        self.setup.close();
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
    }
    fn changed(&self, _: &Connection, _: &str, _: u64, data: &Arc<Value>) {
        let look = Look::read(data);
        self.setup.look(look);
        if let Some(p) = &self.player {
            p.look(look);
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match (call.command.as_str(), &self.player) {
            ("toggle", Some(p)) => self.toggle(p, reply),
            ("toggle" | "open", _) => reply.finish(self.open(call.input["browser"].as_str())),
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "The mini player has no such command.")),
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
    fn stop(&self, conn: &Connection, stop: Stop) {
        if stop.reason == StopReason::Off {
            // Switched on again, the bar offers the setup until the extension has been here.
            lock(&self.store).change(|s| s.known = false);
        }
        // Not on this thread, which still has to hear Core.
        let conn = conn.clone();
        let _ = lock(&self.over).send(());
        std::thread::spawn(move || {
            // Closed by `run` once the tab is home; this is only if that never ends.
            std::thread::sleep(SHORT);
            conn.close();
        });
    }
    /// Core has died.
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// The program.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let data = Path::new(&launch.data).to_path_buf();
    let store = Arc::new(Mutex::new(Store::open(&data)));
    let (hub, setup) = (Hub::new(), Door::default());
    let known = lock(&store).now.known;
    let _ = hub.set(ITEMS, json!(items(Face::default(), known)));
    let told = Arc::<AtomicBool>::default();
    let (h, s, d, t) = (hub.clone(), store.clone(), setup.clone(), told.clone());
    let player = Player::start(&HOST, store.clone(), Box::new(Mouse), move |face| {
        if face.joined {
            t.store(false, SeqCst);
            if !lock(&s).now.known {
                lock(&s).change(|s| s.known = true);
            }
            // The window may be open also for an extension that was here before and was missing.
            d.done(DONE);
        }
        let known = lock(&s).now.known;
        let _ = h.set(ITEMS, json!(items(face, known && !t.load(SeqCst))));
    })
    .ok();
    if player.is_some() {
        // The extension may be there already, for another module. If this fails, the person sees no video to take, and `open` says why.
        let _ = std::env::current_exe().and_then(|p| native::register(&HOST, &p, &data));
    }
    let (over, wait) = channel();
    let side = Arc::new(Side { hub, player, store, setup, data, over: Mutex::new(over), since: Instant::now(), told });
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Mini player", env!("CARGO_PKG_VERSION"), role), side.clone(), SHORT)?;
    let _ = wait.recv();
    side.end();
    conn.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_only_missing_where_it_was() {
        let (long, short) = (Duration::from_secs(600), Duration::from_secs(5));
        assert_eq!(missing(false, false, None, short), Missing::SetUp);
        // Only another browser is open, which is not asked for here.
        assert_eq!((missing(true, false, None, long), missing(true, true, None, long)), (Missing::Closed, Missing::Closed));
        assert_eq!((missing(true, false, Some(short), long), missing(true, true, Some(long), short)), (Missing::Soon, Missing::Soon));
        // First it is said, and then it is done.
        assert_eq!((missing(true, false, Some(long), long), missing(true, true, Some(long), long)), (Missing::Gone, Missing::SetUp));
    }
    #[test]
    fn the_bar_offers_it_only_while_there_is_something_to_do() {
        let (manifest, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let face = |can, out| Face { joined: true, can, out };
        for (f, known, what) in [
            (Face::default(), false, "open"),
            (Face::default(), true, ""),
            (face(false, false), true, ""),
            (face(true, false), true, "toggle"),
            (face(true, true), true, "toggle"),
            (face(false, true), true, "toggle"),
        ] {
            let all = items(f, known);
            assert!(check(&all, &manifest).is_empty());
            let line = json!(all).to_string();
            assert_eq!((all.len(), line.contains(&format!("\"command\":\"{what}\""))), (usize::from(!what.is_empty()), !what.is_empty()), "{f:?}");
        }
        assert!(manifest.shortcuts[0].keys.is_none(), "the person picks the keys");
    }
}
