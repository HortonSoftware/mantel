//! What passes through Core: calls, topics and what is visible. Everything here runs on the threads that read
//! the conversations, so nothing waits, and whoever is slow is slow only for himself.

use crate::keyboard::Pressed;
use crate::log::{self, Log};
use crate::shortcuts::Press;
use crate::store::{SetError, Settings};
use crate::supervisor::Ask;
use crate::{lock, Home};
use mantel_protocol::item::{Item, MAX_ITEMS_BYTES};
use mantel_protocol::message::{code, ErrorReport, ItemRef};
use mantel_protocol::names::{self, ModuleInput, ModuleState, ModuleStatus, Modules, SettingInput, ShortcutEnded, ShortcutInput};
use mantel_protocol::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc::Sender, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A module that changes its topics more often than this in a second is read more slowly. Its own side then
/// leaves changes out and sends how things are now, so nothing is lost but the rush.
pub const CHANGES_PER_SECOND: u32 = 100;

pub(crate) struct Shared {
    pub home: Home,
    pub log: Log,
    pub settings: Settings,
    hub: Hub,
    tell: Sender<Ask>,
    // Locks are taken in this order: state, hub, the queue of a connection. Settings before hub.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    modules: HashMap<String, Module>,
    /// Handed out and not used yet: which module, and which of its starts.
    tokens: HashMap<Token, (String, u64)>,
    /// Everybody who is connected.
    connections: HashMap<u64, Connection>,
    /// Which of them are bars.
    bars: HashSet<u64>,
    /// What each bar shows.
    visible: HashMap<u64, Vec<ItemRef>>,
    /// The connection that said how the bar looks.
    look: Option<u64>,
    closing: bool,
}

struct Module {
    status: ModuleStatus,
    /// None if there is no readable one.
    manifest: Option<Arc<Manifest>>,
    live: Option<Live>,
}

struct Live {
    conn: Connection,
    /// Topics that we listen to because somebody listens to us.
    follows: HashSet<String>,
    /// What it was told last.
    visible: BTreeSet<String>,
}

fn status_word(m: &Module) -> String {
    let name = &m.status.name;
    match m.status.state {
        ModuleState::Off => format!("{name} is off."),
        ModuleState::Starting | ModuleState::On | ModuleState::Updating => format!("{name} is not ready yet."),
        ModuleState::Stopping => format!("{name} is stopping."),
        ModuleState::Failed => format!("{name} failed and is tried again soon."),
        ModuleState::Held => format!("{name} is held after it failed."),
    }
}

impl Shared {
    pub fn new(home: Home, tell: Sender<Ask>) -> io::Result<Shared> {
        let shared = Shared { log: Log::open(home.log())?, settings: Settings::new(home.settings()), home, hub: Hub::new(), tell, state: Mutex::default() };
        shared.publish(&lock(&shared.state));
        let _ = shared.hub.set(names::LOOK, json!({}));
        let _ = shared.hub.set(names::SHORTCUTS, json!({}));
        Ok(shared)
    }

    fn ask(&self, ask: Ask) {
        // If nobody takes it, Core is ending; a reply in it is answered by being dropped.
        let _ = self.tell.send(ask);
    }
    pub fn teller(&self) -> Sender<Ask> {
        self.tell.clone()
    }
    pub fn begin(&self) {
        self.ask(Ask::Begin);
    }
    pub fn quit(&self, reply: Option<Reply>) {
        self.ask(Ask::Quit(reply));
    }

    /// What the keyboard does with a press. It happens on its thread, so it is only written down.
    pub fn pressed(&self) -> Pressed {
        let tell = self.teller();
        Box::new(move |number| drop(tell.send(Ask::Pressed(number))))
    }

    // --- for the supervisor ---

    pub fn shortcuts(&self, all: &names::Shortcuts) {
        if let Ok(v) = serde_json::to_value(all) {
            let _ = self.hub.set(names::SHORTCUTS, v);
        }
    }

    /// Somebody has pressed the keys of a command. Its manifest was checked, so the input fits.
    pub fn press(self: &Arc<Self>, press: Press) {
        let Some(conn) = self.connection(&press.module) else { return };
        let mut call = Call::new(&press.module, &press.command, press.input);
        call.from = names::CORE.into();
        let told = Told { destructive: false, what: format!("{}/{} from a shortcut", press.module, press.command) };
        let (shared, log) = (self.clone(), LogTo(self.tell.clone()));
        let (module, title) = (press.module, press.title);
        conn.call_then(call, move |update| {
            let Update::Done(outcome) = update else { return };
            log.outcome(&told, &outcome);
            if !matches!(outcome, Outcome::Ok { .. } | Outcome::Cancelled) {
                shared.tell_bars(&json!(ShortcutEnded { module: module.clone(), title: title.clone(), outcome }));
            }
        });
    }

    fn tell_bars(&self, ended: &Value) {
        let bars: Vec<Connection> = {
            let state = lock(&self.state);
            state.bars.iter().filter_map(|id| state.connections.get(id).cloned()).collect()
        };
        for bar in bars {
            let mut call = Call::new(names::BAR, names::SHORTCUT_ENDED, ended.clone());
            call.from = names::CORE.into();
            bar.call_then(call, |_| ());
        }
    }

    fn publish(&self, state: &State) {
        let all: Modules = state.modules.iter().map(|(id, m)| (id.clone(), m.status.clone())).collect();
        if let Ok(v) = serde_json::to_value(all) {
            let _ = self.hub.set(names::MODULES, v);
        }
    }

    pub fn modules(&self) -> Modules {
        lock(&self.state).modules.iter().map(|(id, m)| (id.clone(), m.status.clone())).collect()
    }

    pub fn status(&self, module: &str) -> Option<ModuleStatus> {
        lock(&self.state).modules.get(module).map(|m| m.status.clone())
    }

    /// A module that is there, with its manifest or with what is wrong with it. Its topics exist from now on, also while it is off.
    pub fn install(&self, id: &str, manifest: Option<Arc<Manifest>>, why: Option<String>) {
        let mut state = lock(&self.state);
        let old = state.modules.remove(id);
        let events = |m: &Option<Arc<Manifest>>| m.iter().flat_map(|m| m.events.iter().map(|e| names::topic(&m.id, &e.name))).collect::<HashSet<_>>();
        let (before, now) = (events(&old.as_ref().and_then(|m| m.manifest.clone())), events(&manifest));
        before.difference(&now).for_each(|t| self.hub.remove(t, code::GONE, "The module no longer has this topic."));
        now.difference(&before).for_each(|t| drop(self.hub.set(t, json!({}))));
        let status = ModuleStatus {
            state: if manifest.is_some() { old.as_ref().map_or(ModuleState::Off, |m| m.status.state) } else { ModuleState::Held },
            name: manifest.as_ref().map_or_else(|| old.as_ref().map_or(id, |m| &m.status.name).to_owned(), |m| m.name.clone()),
            version: manifest.as_ref().map_or_else(String::new, |m| m.version.clone()),
            why,
        };
        state.modules.insert(id.into(), Module { status, manifest: manifest.clone(), live: old.and_then(|m| m.live) });
        self.publish(&state);
        drop(state);

        let topic = names::settings_topic(id);
        match manifest {
            Some(m) => {
                let broken = || self.log.line(&format!("{id}: the settings could not be read and are put aside"));
                let tell = |v| {
                    // Only a file that somebody else has written, or new defaults.
                    if self.hub.set(&topic, v).is_err() {
                        self.log.line(&format!("{id}: the settings are too long and do not reach it"));
                    }
                };
                if self.settings.all(&m, broken, tell).is_err() {
                    self.log.line(&format!("{id}: the file with the settings cannot be opened"));
                }
            }
            None => self.hub.remove(&topic, code::GONE, "The module has no settings now."),
        }
    }

    pub fn uninstall(&self, id: &str) {
        let mut state = lock(&self.state);
        if let Some(m) = state.modules.remove(id) {
            for e in m.manifest.iter().flat_map(|m| &m.events) {
                self.hub.remove(&names::topic(id, &e.name), code::GONE, "The module was removed.");
            }
        }
        self.hub.remove(&names::settings_topic(id), code::GONE, "The module was removed.");
        self.publish(&state);
    }

    pub fn set_state(&self, id: &str, now: ModuleState, why: Option<String>) {
        let mut state = lock(&self.state);
        if let Some(m) = state.modules.get_mut(id) {
            (m.status.state, m.status.why) = (now, why);
        }
        self.publish(&state);
    }

    pub fn expect(&self, token: Token, id: &str, run: u64) {
        lock(&self.state).tokens.insert(token, (id.into(), run));
    }
    /// The process has ended; what it did not use is worth nothing any more.
    pub fn forget_token(&self, id: &str, run: u64) {
        lock(&self.state).tokens.retain(|_, (i, r)| i != id || *r != run);
    }

    /// The connection of a module that is ready.
    pub fn connection(&self, id: &str) -> Option<Connection> {
        lock(&self.state).modules.get(id)?.live.as_ref().map(|l| l.conn.clone())
    }

    /// The process has ended. Its last lines may still be on their way: answers in them count, topics and new calls do not.
    pub fn let_go(&self, id: &str) {
        if let Some(m) = lock(&self.state).modules.get_mut(id) {
            self.empty(id, m);
        }
    }

    fn empty(&self, id: &str, m: &mut Module) {
        m.live = None;
        // What it said last is not how things are.
        for e in m.manifest.iter().flat_map(|m| &m.events) {
            let _ = self.hub.set(&names::topic(id, &e.name), json!({}));
        }
    }

    pub fn close_all(&self) {
        let all: Vec<Connection> = {
            let mut state = lock(&self.state);
            state.closing = true;
            state.connections.values().cloned().collect()
        };
        // Each may take a moment to read its last lines, but not one after the other.
        std::thread::scope(|s| all.iter().for_each(|c| drop(s.spawn(|| c.close()))));
    }

    // --- topics and what is visible ---

    /// Listens to the topics of a module that somebody listens to here, and to no others: that is how a module knows when not to measure.
    fn follow(&self, module: &mut Module) {
        let (Some(live), Some(manifest)) = (&mut module.live, &module.manifest) else { return };
        for event in &manifest.events {
            let topic = names::topic(&manifest.id, &event.name);
            let wanted = self.hub.listeners(&topic) > 0;
            if wanted && live.follows.insert(topic.clone()) {
                live.conn.subscribe(&topic);
            } else if !wanted && live.follows.remove(&topic) {
                live.conn.unsubscribe(&topic);
                // It would grow old, and the next one who asks would take it for the present.
                let _ = self.hub.set(&topic, json!({}));
            }
        }
    }

    fn show(&self, state: &mut State) {
        let State { modules, visible, .. } = state;
        for (id, m) in modules {
            let Some(live) = &mut m.live else { continue };
            let now: BTreeSet<String> = visible.values().flatten().filter(|i| i.module == *id).map(|i| i.item.clone()).collect();
            if now != live.visible {
                live.conn.visible(now.iter().map(|item| ItemRef { module: id.clone(), item: item.clone() }).collect());
                live.visible = now;
            }
        }
    }

    fn look(&self, bar: &Connection, look: Value) -> Outcome {
        if Look::read(&look).is_none() {
            return Outcome::failed(code::BAD_INPUT, "This is not how a bar looks.");
        }
        let mut state = lock(&self.state);
        state.look = Some(bar.id());
        // As it came, so that a newer bar can say more to newer modules.
        let _ = self.hub.set(names::LOOK, look);
        Outcome::ok(Value::Null)
    }

    // --- calls ---

    fn hand_on(&self, from: &str, mut call: Call, reply: Reply) {
        let found = {
            let state = lock(&self.state);
            match state.modules.get(&call.to) {
                None => Err(Outcome::unavailable("There is no such module.")),
                Some(m) => match &m.manifest {
                    None => Err(Outcome::unavailable(status_word(m))),
                    Some(manifest) => Ok((manifest.clone(), m.live.as_ref().map(|l| l.conn.clone()).ok_or_else(|| status_word(m)))),
                },
            }
        };
        let (manifest, conn) = match found {
            Ok(f) => f,
            Err(outcome) => return reply.finish(outcome),
        };
        // From here on the name is one from the manifest, so it can stand in the log.
        let Some(command) = manifest.command(&call.command) else {
            return reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, format!("{} has no such command.", manifest.name)));
        };
        let what = format!("{}/{} from {from}", manifest.id, command.name);
        if let Err(why) = command.check_input(&call.input) {
            return reply.finish(Outcome::failed(code::BAD_INPUT, format!("The input does not fit: {why}.")));
        }
        if command.destructive && !call.confirmed {
            self.log.line(&format!("{what}: denied, not confirmed"));
            return reply.finish(Outcome::denied("This takes something away, so the person has to agree first."));
        }
        let conn = match conn {
            Ok(c) => c,
            Err(why) => return reply.finish(Outcome::unavailable(why)),
        };

        call.from = from.into();
        // The caller may cancel before the id at the module is known. Whichever of the two comes second sees the other.
        let (asked, id) = (Arc::new(AtomicBool::new(false)), Arc::new(OnceLock::new()));
        reply.on_cancel({
            let (asked, id, conn) = (asked.clone(), id.clone(), conn.clone());
            move || {
                asked.store(true, Ordering::SeqCst);
                if let Some(id) = id.get() {
                    conn.cancel(*id);
                }
            }
        });
        let mut reply = Some(reply);
        let told = Told { destructive: command.destructive, what };
        let given = conn.call_then(call, {
            let log = LogTo(self.tell.clone());
            move |update| match update {
                Update::Progress(p) => {
                    if let Some(r) = &reply {
                        r.progress(p.share, p.text.as_deref());
                    }
                }
                Update::Done(outcome) => {
                    if let Some(r) = reply.take() {
                        log.outcome(&told, &outcome);
                        r.finish(outcome);
                    }
                }
            }
        });
        let _ = id.set(given);
        if asked.load(Ordering::SeqCst) {
            conn.cancel(given);
        }
    }

    fn own_call(&self, call: Call, reply: Reply) {
        fn read<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, Outcome> {
            serde_json::from_value(input).map_err(|_| Outcome::failed(code::BAD_INPUT, "The input does not fit this command."))
        }
        let module = |input| read::<ModuleInput>(input).map(|i| i.module);
        let manifest = |id: &str| {
            let state = lock(&self.state);
            let m = state.modules.get(id).ok_or_else(|| Outcome::failed("no_module", "There is no such module."))?;
            m.manifest.clone().ok_or_else(|| Outcome::failed("bad_manifest", m.status.why.clone().unwrap_or_default()))
        };
        let answer = match call.command.as_str() {
            names::MODULE_ON => match module(call.input) {
                Ok(id) => return self.ask(Ask::On(id, reply)),
                Err(o) => o,
            },
            names::MODULE_OFF => match module(call.input) {
                Ok(id) => return self.ask(Ask::Off(id, reply)),
                Err(o) => o,
            },
            names::SHORTCUT_SET => match read::<ShortcutInput>(call.input) {
                Ok(input) => return self.ask(Ask::Shortcut(input, reply)),
                Err(o) => o,
            },
            names::SHORTCUT_PRESS => match read::<ShortcutInput>(call.input) {
                Ok(input) => return self.ask(Ask::Press(input, reply)),
                Err(o) => o,
            },
            names::SHORTCUTS_RETRY => return self.ask(Ask::Shortcuts(reply)),
            names::MODULES_SCAN => return self.ask(Ask::Scan(reply)),
            names::QUIT => return self.quit(Some(reply)),
            names::MODULE_MANIFEST => match module(call.input).and_then(|id| manifest(&id)) {
                Ok(m) => with_folder(&m, &self.home.module(&m.id)),
                Err(o) => o,
            },
            names::SETTINGS_SET => match read::<SettingInput>(call.input).and_then(|i| manifest(&i.module).map(|m| (i, m))) {
                Ok((i, m)) => match self.settings.set(&m, &i.key, i.value, |v| drop(self.hub.set(&names::settings_topic(&m.id), v))) {
                    Ok(()) => Outcome::ok(Value::Null),
                    Err(SetError::Unknown) => Outcome::failed("no_setting", format!("{} has no such setting.", m.name)),
                    Err(SetError::Unfit(why)) => Outcome::failed(code::BAD_INPUT, format!("The setting does not fit: {why}.")),
                    Err(SetError::Io(e)) => {
                        self.log.line(&format!("{}: a setting could not be written: {:?}", m.id, e.kind()));
                        Outcome::failed("disk", format!("It could not be written: {e}"))
                    }
                },
                Err(o) => o,
            },
            _ => Outcome::failed(code::UNKNOWN_COMMAND, "Core has no such command."),
        };
        reply.finish(answer);
    }
}

struct Told {
    destructive: bool,
    what: String,
}

/// Outcomes come on the threads of others, which should not wait for the disk.
struct LogTo(Sender<Ask>);

impl LogTo {
    fn outcome(&self, told: &Told, outcome: &Outcome) {
        let how = match outcome {
            // What goes well is only worth a line if it took something away.
            Outcome::Ok { .. } if !told.destructive => return,
            Outcome::Cancelled => return,
            Outcome::Ok { .. } => "done",
            Outcome::Denied { .. } => "denied",
            Outcome::Failed { code, .. } => &format!("failed, {}", log::code(code)),
            Outcome::Unavailable { .. } => "unavailable",
            Outcome::Uncertain { .. } => "uncertain",
        };
        let _ = self.0.send(Ask::Log(format!("{}: {how}", told.what)));
    }
}

/// Who may talk to Core. A token is used up by the first hello that has it.
pub(crate) fn admit(shared: &Arc<Shared>, hello: &Hello) -> Result<Arc<dyn Handler>, Refused> {
    let who = match &hello.role {
        Role::Bar => Who::Bar,
        Role::Tool => Who::Tool,
        Role::Core => return Err(Refused::new(code::NOT_WANTED, "There is a Core already.")),
        Role::Module { module, token } => {
            let mut state = lock(&shared.state);
            match state.tokens.remove(token) {
                Some((id, run)) if id == *module => Who::Module { id, run },
                other => {
                    // The id is only a word of theirs unless a token of ours belongs to it.
                    let whose = other.map_or_else(|| "an unknown module".into(), |(id, _)| format!("another module with the token of {id}"));
                    drop(state);
                    shared.log.line(&format!("refused {whose}"));
                    return Err(Refused::new(code::TOKEN, "Only Core starts modules, and each start is good for one connection."));
                }
            }
        }
    };
    Ok(Arc::new(Side { shared: shared.clone(), who, pace: Mutex::new((Instant::now(), 0)), said: AtomicU64::new(0) }))
}

enum Who {
    Bar,
    Tool,
    Module { id: String, run: u64 },
}

/// One conversation, seen from Core.
struct Side {
    shared: Arc<Shared>,
    who: Who,
    /// The start of this second, and the changes in it.
    pace: Mutex<(Instant, u32)>,
    /// Which complaints are in the log already, one bit each.
    said: AtomicU64,
}

impl Side {
    fn name(&self) -> &str {
        match &self.who {
            Who::Bar => "bar",
            Who::Tool => "tool",
            Who::Module { id, .. } => id,
        }
    }

    fn once(&self, bit: u64, text: &str) {
        if self.said.fetch_or(1 << bit, Ordering::Relaxed) & (1 << bit) == 0 {
            self.shared.log.line(&format!("{}: {text}", self.name()));
        }
    }

    /// Waiting here fills the pipe, and that slows down whoever writes into it.
    fn keep_pace(&self) {
        let mut pace = lock(&self.pace);
        let gone = pace.0.elapsed();
        if gone >= Duration::from_secs(1) {
            *pace = (Instant::now(), 1);
            return;
        }
        pace.1 += 1;
        if pace.1 > CHANGES_PER_SECOND {
            self.once(0, "changes its topics too often and is read more slowly");
            std::thread::sleep(Duration::from_secs(1) - gone);
            *pace = (Instant::now(), 1);
        }
    }

    /// The bar gets only items that it can read, and not more than it wants to keep.
    fn items(&self, data: &Value) -> Option<Value> {
        if serde_json::to_vec(data).map_or(usize::MAX, |v| v.len()) > MAX_ITEMS_BYTES {
            self.once(1, "shows too much at once; what it showed before stays");
            return None;
        }
        let mut data = data.clone();
        if let Value::Object(items) = &mut data {
            let before = items.len();
            items.retain(|_, v| serde_json::from_value::<Item>(v.clone()).is_ok());
            if items.len() < before {
                self.once(2, "has an item that is none and is left out");
            }
        }
        Some(data)
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        let mut state = lock(&self.shared.state);
        if state.closing {
            drop(state);
            return conn.close();
        }
        state.connections.insert(conn.id(), conn.clone());
        if let Who::Bar = self.who {
            state.bars.insert(conn.id());
        }
        if let Who::Module { id, run } = &self.who {
            if let Some(m) = state.modules.get_mut(id) {
                m.live = Some(Live { conn: conn.clone(), follows: HashSet::new(), visible: BTreeSet::new() });
                self.shared.follow(m);
            }
            self.shared.show(&mut state);
            drop(state);
            self.shared.ask(Ask::Hello { module: id.clone(), run: *run });
        }
    }

    fn call(&self, conn: &Connection, call: Call, reply: Reply) {
        if call.to == names::CORE && call.command == names::LOOK_SET {
            reply.finish(match self.who {
                Who::Bar => self.shared.look(conn, call.input),
                _ => Outcome::denied("Only the bar says how it looks."),
            });
        } else if call.to == names::CORE {
            self.shared.own_call(call, reply);
        } else {
            self.shared.hand_on(self.name(), call, reply);
        }
    }

    fn subscribe(&self, conn: &Connection, topic: &str) {
        let mut state = lock(&self.shared.state);
        if self.shared.hub.subscribe(topic, conn).is_none() {
            return conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
        if let Some(m) = names::split_topic(topic).and_then(|(id, _)| state.modules.get_mut(id)) {
            self.shared.follow(m);
        }
    }

    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        let mut state = lock(&self.shared.state);
        self.shared.hub.unsubscribe(topic, conn);
        if let Some(m) = names::split_topic(topic).and_then(|(id, _)| state.modules.get_mut(id)) {
            self.shared.follow(m);
        }
    }

    fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        let Who::Module { id, .. } = &self.who else { return };
        // Something may still be on its way that nobody wants any more.
        let wanted = |state: &State| state.modules.get(id).and_then(|m| m.live.as_ref()).is_some_and(|l| l.conn.id() == conn.id() && l.follows.contains(topic));
        // Not read slowly then: an answer may come behind it.
        if !wanted(&lock(&self.shared.state)) {
            return;
        }
        self.keep_pace();
        let data = if names::split_topic(topic).is_some_and(|(_, e)| e == names::ITEMS) {
            let Some(d) = self.items(data) else { return };
            d
        } else {
            (**data).clone()
        };
        let state = lock(&self.shared.state);
        if wanted(&state) && self.shared.hub.set(topic, data).is_err() {
            self.once(3, "has a topic that is no object");
        }
    }

    fn topic_closed(&self, _: &Connection, _: &str, _: &str, _: &str) {
        self.once(4, "does not have a topic that its manifest names");
    }

    fn visible(&self, conn: &Connection, items: Vec<ItemRef>) {
        if matches!(self.who, Who::Bar) {
            let mut state = lock(&self.shared.state);
            state.visible.insert(conn.id(), items);
            self.shared.show(&mut state);
        }
    }

    fn complaint(&self, _: &Connection, report: ErrorReport) {
        self.once(5, &format!("could not use a line from here, {}", log::code(&report.code)));
    }

    fn ended(&self, conn: &Connection, why: Ended) {
        let mut state = lock(&self.shared.state);
        self.shared.hub.leave(conn);
        state.connections.remove(&conn.id());
        state.bars.remove(&conn.id());
        if state.visible.remove(&conn.id()).is_some() {
            self.shared.show(&mut state);
        }
        // Nobody would say when it changes, so the settings of Windows are the better guess from now on.
        if state.look.take_if(|id| *id == conn.id()).is_some() {
            let _ = self.shared.hub.set(names::LOOK, json!({}));
        }
        // All of them: a listener that was found dead before is in no list any more.
        state.modules.values_mut().for_each(|m| self.shared.follow(m));
        let Who::Module { id, run } = &self.who else { return };
        if let Some(m) = state.modules.get_mut(id).filter(|m| m.live.as_ref().is_some_and(|l| l.conn.id() == conn.id())) {
            self.shared.empty(id, m);
        }
        drop(state);
        let why = if let Ended::Broken(why) = why { Some(why) } else { None };
        self.shared.ask(Ask::Left { module: id.clone(), run: *run, why });
    }
}

/// A manifest as it is asked for: with the folder it lies in, which only Core knows.
fn with_folder(m: &Manifest, folder: &std::path::Path) -> Outcome {
    let Ok(mut v) = serde_json::to_value(m) else { return Outcome::failed(code::INTERNAL, "The manifest cannot be written.") };
    v["folder"] = json!(folder);
    Outcome::ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_says_where_it_lies() {
        let text = r#"{"id":"demo","name":"Demo","version":"1.0.0","protocol":{"major":1,"minor":0},"program":"demo.exe","data_version":1}"#;
        let m = Manifest::read(text).unwrap().0;
        let Outcome::Ok { value } = with_folder(&m, std::path::Path::new(r"C:\Harbour\demo")) else { panic!() };
        assert_eq!(value["folder"], r"C:\Harbour\demo");
        assert_eq!(serde_json::from_value::<Manifest>(value).unwrap(), m, "and it can still be read as one");
    }

    #[test]
    fn tokens_are_good_once_and_for_one_module() {
        let folder = std::env::temp_dir().join(format!("mantel-tokens-{}", std::process::id()));
        let shared = Arc::new(Shared::new(Home::at(&folder), std::sync::mpsc::channel().0).unwrap());
        let hello = |module: &str, token: &str| Hello::new("X", "1.0.0", Role::Module { module: module.into(), token: Token::from_text(token) });
        for (i, t) in ["a", "b", "c"].into_iter().enumerate() {
            shared.expect(Token::from_text(t), "camera", i as u64);
        }
        assert!(admit(&shared, &hello("camera", "a")).is_ok());
        assert!(admit(&shared, &hello("camera", "a")).is_err(), "used");
        assert!(admit(&shared, &hello("clock", "b")).is_err(), "of another module");
        assert!(admit(&shared, &hello("camera", "b")).is_err(), "used by the mix-up");
        shared.forget_token("camera", 2);
        assert!(admit(&shared, &hello("camera", "c")).is_err(), "its process has ended");
        assert!(admit(&shared, &Hello::new("X", "1.0.0", Role::Core)).is_err());
        drop(shared);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
