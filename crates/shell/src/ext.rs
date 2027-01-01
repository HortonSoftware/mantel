//! The connection to Core, on a thread of its own. The bar never waits for it: what comes in is read and compared
//! here, and only what is different is passed on.
//!
//! Without Core the thread sleeps in `connect_when_up`, on a named event that Core sets as soon as it listens. Nothing asks
//! again and again whether it is there.
use mantel_protocol::days::{DAYS, LOOK_DAYS};
use mantel_protocol::item::Items;
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef};
use mantel_protocol::names::{topic, ModuleInput, ModuleState, ModuleStatus, SearchInput, ShortcutEnded, Shortcuts, CORE, ITEMS, LOOK_SET, MODULES, MODULE_MANIFEST, QUIT, SHORTCUTS, SHORTCUT_ENDED};
use mantel_protocol::pipe::{connect_when_up, PipeName, Stopper, HELLO_TIME};
use mantel_protocol::{json, names, Call, Connection, Ended, Handler, Hello, Manifest, Outcome, Reply, Role, Update, Value};
use smooth_core::date::Date;
use smooth_core::days::{self, Known};
use smooth_core::ext::{self, item::Row, Ask, News};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A conversation that lasted this long was a good one.
const GOOD: Duration = Duration::from_secs(10);

/// What the bar is told.
#[derive(Debug, PartialEq)]
pub enum Told {
    News(News),
    /// How a command ended.
    Ended(Ask, Outcome),
    /// The same for dismissing a notice, and the time it had.
    Dismissed(ItemRef, u64, Outcome),
    /// What a module found for these words.
    Found(String, String, Vec<Row>),
    /// What a module has from one day to before another. `None`: it did not say.
    Looked(String, Date, Date, Option<Known>),
    /// A piece of a page, or of a picture in it: for which asking, and the number of the picture.
    Page(u64, Option<u64>, Outcome),
}
type Tell = Arc<dyn Fn(Told) + Send + Sync>;

#[derive(Default)]
struct Inbox {
    conn: Option<Connection>,
    /// The last of each topic that was not looked at yet.
    modules: Option<Arc<Value>>,
    items: BTreeMap<String, Arc<Value>>,
    days: BTreeMap<String, Arc<Value>>,
    shortcuts: Option<Arc<Value>>,
    settings: BTreeMap<String, Arc<Value>>,
    ended: bool,
    /// Modules whose items the bar wants to hear once more, even if nothing is different.
    again: BTreeSet<String>,
    look: Option<Look>,
    visible: Vec<ItemRef>,
    searching: Vec<u64>,
    stopped: bool,
}

impl Inbox {
    fn nothing_new(&self) -> bool {
        self.modules.is_none() && self.items.is_empty() && self.days.is_empty() && self.again.is_empty() && self.shortcuts.is_none() && self.settings.is_empty() && !self.ended && !self.stopped
    }
}

struct Inner {
    inbox: Mutex<Inbox>,
    moved: Condvar,
    tell: Tell,
}

pub struct Client {
    inner: Arc<Inner>,
    stop: Option<Stopper>,
}

impl Client {
    /// Without a name there is nobody to talk to.
    pub fn start(name: Option<PipeName>, tell: impl Fn(Told) + Send + Sync + 'static) -> Client {
        let inner = Arc::new(Inner { inbox: Default::default(), moved: Condvar::new(), tell: Arc::new(tell) });
        let stop = Stopper::new().ok();
        if let (Some(name), Some(stop)) = (name, stop.clone()) {
            let inner = inner.clone();
            smooth_platform::util::thread("modules", move || inner.run(&name, &stop));
        }
        Client { inner, stop }
    }

    /// Have a command done. Its end is told later, always.
    pub fn ask(&self, a: Ask, confirmed: bool) {
        self.call(&a.clone(), confirmed, move |o| Told::Ended(a.clone(), o));
    }
    /// Ask a module to take a notice away.
    pub fn dismiss(&self, at: ItemRef, time: u64, a: &Ask) {
        self.call(a, false, move |o| Told::Dismissed(at.clone(), time, o));
    }
    /// Gives the number to stop it with.
    fn call(&self, a: &Ask, confirmed: bool, end: impl Fn(Outcome) -> Told + Send + 'static) -> Option<u64> {
        let conn = self.inner.lock().conn.clone();
        let Some(conn) = conn else {
            (self.inner.tell)(end(Outcome::unavailable("")));
            return None;
        };
        let mut call = Call::new(&a.module, &a.command, a.input.clone());
        call.confirmed = confirmed;
        let tell = self.inner.tell.clone();
        Some(conn.call_then(call, move |u| {
            if let Update::Done(o) = u {
                tell(end(o));
            }
        }))
    }
    /// Ask a module for other days than those it tells of by itself.
    pub fn look_days(&self, module: String, from: Date, until: Date) {
        let a = Ask { module, label: String::new(), command: LOOK_DAYS.into(), input: json!({ "from": from.key(), "until": until.key() }) };
        self.call(&a.clone(), false, move |o| {
            let known = if let Outcome::Ok { value } = o { days::read(&value) } else { None };
            Told::Looked(a.module.clone(), from, until, known)
        });
    }
    /// Have the items of this module told once more, as they are now.
    pub fn look_again(&self, module: &str) {
        self.inner.lock().again.insert(module.into());
        self.inner.moved.notify_all();
    }

    /// The bar looks like this now. Core hears it if it is different, and whenever a new Core comes.
    pub fn look(&self, look: Look) {
        let mut i = self.inner.lock();
        if i.look.replace(look) != Some(look) {
            if let Some(c) = &i.conn {
                say_look(c, look);
            }
        }
    }

    /// Ask these commands (module and name) for `query`, and forget what was asked before.
    pub fn search(&self, query: &str, commands: Vec<(String, String)>) {
        let (conn, before) = {
            let mut i = self.inner.lock();
            (i.conn.clone(), std::mem::take(&mut i.searching))
        };
        let Some(conn) = conn else { return };
        for id in before {
            conn.cancel(id);
        }
        let ask = |(module, command): (String, String)| {
            let input = json!(SearchInput { query: query.into() });
            let (tell, query) = (self.inner.tell.clone(), query.to_string());
            conn.call_then(Call::new(&module.clone(), &command, input), move |u| {
                // Also if it has failed: the person sees that nobody is waited for any more.
                if let Update::Done(o) = u {
                    let rows = if let Outcome::Ok { value } = o { ext::found(&value) } else { vec![] };
                    tell(Told::Found(query.clone(), module.clone(), rows));
                }
            })
        };
        let ids: Vec<u64> = commands.into_iter().map(ask).collect();
        self.inner.lock().searching = ids;
    }

    /// Have Core end with everything it has started. Waits for a conversation until `come` and for the answer until `end`.
    /// False if nobody answered.
    pub fn quit_core(&self, come: Instant, end: Instant) -> bool {
        let conn = {
            let left = come.saturating_duration_since(Instant::now());
            let i = self.inner.moved.wait_timeout_while(self.inner.lock(), left, |i| i.conn.is_none()).unwrap_or_else(|e| e.into_inner()).0;
            i.conn.clone()
        };
        conn.is_some_and(|c| c.call(Call::new(CORE, QUIT, Value::Null)).wait_for(end.saturating_duration_since(Instant::now())).is_some())
    }
    #[cfg(test)]
    pub fn quit_core_is_possible(&self) -> bool {
        self.inner.lock().conn.is_some()
    }

    /// These items can be seen now, and no others.
    pub fn visible(&self, items: Vec<ItemRef>) {
        let conn = {
            let mut i = self.inner.lock();
            i.visible = items.clone();
            i.conn.clone()
        };
        if let Some(c) = conn {
            c.visible(items);
        }
    }
}

impl crate::paper::Fetch for Client {
    fn page(&self, ask: Ask, asking: u64, picture: Option<u64>) -> Option<u64> {
        self.call(&ask, false, move |o| Told::Page(asking, picture, o))
    }
    fn stop(&self, call: u64) {
        let conn = self.inner.lock().conn.clone();
        if let Some(c) = conn {
            c.cancel(call);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(s) = &self.stop {
            s.stop();
        }
        let conn = {
            let mut i = self.inner.lock();
            i.stopped = true;
            i.conn.take()
        };
        self.inner.moved.notify_all();
        if let Some(c) = conn {
            c.close();
        }
    }
}

/// Called with the inbox locked, or an old look could overtake a new one. What becomes of it changes nothing for the bar.
fn say_look(conn: &Connection, look: Look) {
    conn.call_then(Call::new(CORE, LOOK_SET, json!(look)), |_| {});
}

/// Runs on the thread that reads the pipe, so it only puts things down.
struct Ear(Arc<Inner>);
impl Ear {
    fn put(&self, name: &str, data: Arc<Value>) {
        let mut i = self.0.lock();
        if name == MODULES {
            i.modules = Some(data);
        } else if name == SHORTCUTS {
            i.shortcuts = Some(data);
        } else if let Some(module) = name.strip_prefix("core/settings.") {
            i.settings.insert(module.into(), data);
        } else if let Some((module, ITEMS)) = names::split_topic(name) {
            i.items.insert(module.into(), data);
        } else if let Some((module, DAYS)) = names::split_topic(name) {
            i.days.insert(module.into(), data);
        }
        drop(i);
        self.0.moved.notify_all();
    }
}
impl Handler for Ear {
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        self.put(topic, data.clone());
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        self.put(topic, Arc::new(Value::Null));
    }
    /// Core tells what became of a shortcut, because nobody has clicked anything.
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match (call.command.as_str(), serde_json::from_value::<ShortcutEnded>(call.input)) {
            (SHORTCUT_ENDED, Ok(e)) => {
                let ask = Ask { module: e.module, label: e.title, command: String::new(), input: Value::Null };
                (self.0.tell)(Told::Ended(ask, e.outcome));
                reply.finish(Outcome::ok(Value::Null));
            }
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "The bar has no such command.")),
        }
    }
    fn ended(&self, _: &Connection, _: Ended) {
        self.0.lock().ended = true;
        self.0.moved.notify_all();
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(self: Arc<Self>, name: &PipeName, stop: &Stopper) {
        let hello = Hello::new("mantel-bar", env!("CARGO_PKG_VERSION"), Role::Bar);
        let mut failed = 0;
        while !stop.is_stopped() {
            // Sleeps for as long as there is no Core.
            let stream = connect_when_up(name, stop);
            if stop.is_stopped() {
                return;
            }
            {
                let mut i = self.lock();
                (i.modules, i.shortcuts, i.ended) = (None, None, false);
                i.items.clear();
                i.days.clear();
                i.settings.clear();
                i.again.clear();
            }
            let began = Instant::now();
            // One that refuses us or says nothing is asked again too: it may be replaced by one that does not.
            if let Ok(conn) = stream.and_then(|s| s.ends()).map_err(|_| ()).and_then(|e| Connection::open(e, &hello, Arc::new(Ear(self.clone())), HELLO_TIME).map_err(|_| ())) {
                self.talk(&conn);
                conn.close();
            }
            failed = if began.elapsed() > GOOD { 0 } else { failed + 1 };
            // Core that ends well does not come back to an answer, only to the event. So this is short, and for the broken ones.
            let i = self.lock();
            let _ = self.moved.wait_timeout_while(i, ext::again(failed), |i| !i.stopped);
        }
    }

    /// From the first word to the last.
    fn talk(&self, conn: &Connection) {
        let visible = {
            let mut i = self.lock();
            if i.stopped {
                return;
            }
            i.conn = Some(conn.clone());
            if let Some(look) = i.look {
                say_look(conn, look);
            }
            i.visible.clone()
        };
        self.moved.notify_all();
        if !visible.is_empty() {
            conn.visible(visible);
        }
        conn.subscribe(MODULES);
        conn.subscribe(SHORTCUTS);
        let mut installed: BTreeMap<String, ModuleStatus> = BTreeMap::new();
        let mut shortcuts = Shortcuts::new();
        let mut on: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut shown: BTreeMap<String, Items> = BTreeMap::new();
        // Modules that have told of days.
        let mut dated: BTreeSet<String> = BTreeSet::new();
        // Asked for once more, and not here yet.
        let mut awaited: BTreeSet<String> = BTreeSet::new();
        loop {
            let (modules, items, days, again, keys, settings, over) = {
                let i = self.lock();
                let mut i = self.moved.wait_while(i, |i| i.nothing_new()).unwrap_or_else(|e| e.into_inner());
                (i.modules.take(), std::mem::take(&mut i.items), std::mem::take(&mut i.days), std::mem::take(&mut i.again), i.shortcuts.take(), std::mem::take(&mut i.settings), i.ended || i.stopped)
            };
            if over {
                break;
            }
            if let Some(m) = modules {
                let now: BTreeMap<_, _> = ext::on(&m).into_iter().map(|(id, s)| (id, (s.name, s.version))).collect();
                if now != on {
                    (self.tell)(Told::News(News::On(now.iter().map(|(id, s)| (id.clone(), s.0.clone())).collect())));
                    for id in on.keys().filter(|id| !now.contains_key(*id)) {
                        conn.unsubscribe(&topic(id, ITEMS));
                        conn.unsubscribe(&topic(id, DAYS));
                        shown.remove(id);
                        dated.remove(id);
                    }
                    for (id, s) in &now {
                        if !on.contains_key(id) {
                            conn.subscribe(&topic(id, ITEMS));
                        }
                        if on.get(id) != Some(s) {
                            self.look_up(conn, id);
                        }
                    }
                    on = now;
                }
                let all = ext::installed(&m);
                if all != installed || all.is_empty() {
                    (self.tell)(Told::News(News::Installed(all.clone())));
                    for id in installed.keys().filter(|id| !all.contains_key(*id)) {
                        conn.unsubscribe(&names::settings_topic(id));
                    }
                    for (id, s) in &all {
                        let old = installed.get(id);
                        if old.is_none() {
                            conn.subscribe(&names::settings_topic(id));
                        }
                        // Core reads a manifest again when it starts the module.
                        if old.is_none_or(|o| o.version != s.version || o.state != s.state && s.state == ModuleState::On) {
                            self.look_up_settings(conn, id);
                        }
                    }
                    installed = all;
                }
            }
            if let Some(new) = keys.and_then(|k| serde_json::from_value::<Shortcuts>((*k).clone()).ok()).filter(|k| *k != shortcuts) {
                shortcuts = new;
                (self.tell)(Told::News(News::Shortcuts(shortcuts.clone())));
            }
            for (id, data) in settings.into_iter().filter(|(id, _)| installed.contains_key(id)) {
                (self.tell)(Told::News(News::Values(id, (*data).clone())));
            }
            for (id, data) in items.into_iter().filter(|(id, _)| on.contains_key(id)) {
                let new = ext::read(&data);
                if awaited.remove(&id) || shown.get(&id) != Some(&new) {
                    shown.insert(id.clone(), new.clone());
                    (self.tell)(Told::News(News::Items(id, new)));
                }
            }
            for (id, data) in days.into_iter().filter(|(id, _)| on.contains_key(id)) {
                let new = days::read(&data);
                // Nothing is only news where there was something.
                let had = if new.is_some() { !dated.insert(id.clone()) } else { dated.remove(&id) };
                if had || new.is_some() {
                    (self.tell)(Told::News(News::Days(id, new)));
                }
            }
            // Subscribing again is answered with a snapshot.
            for id in again.into_iter().filter(|id| on.contains_key(id)) {
                conn.subscribe(&topic(&id, ITEMS));
                awaited.insert(id);
            }
            // Whatever comes meanwhile is looked at together.
            std::thread::sleep(ext::PACE);
        }
        let mut i = self.lock();
        i.conn = None;
        i.again.clear();
        i.searching.clear();
        drop(i);
        (self.tell)(Told::News(News::Gone));
    }

    fn look_up_settings(&self, conn: &Connection, id: &str) {
        let (tell, id) = (self.tell.clone(), id.to_string());
        manifest(conn, &id.clone(), move |m, folder| {
            let program = folder.map(|f| std::path::Path::new(&f).join(&m.program).to_string_lossy().replace('/', "\\"));
            tell(Told::News(News::Listed(id.clone(), ext::Listed { program, ..ext::Listed::of(&m) })));
            tell(Told::News(News::Settings(id.clone(), m.settings)));
        });
    }

    /// Which commands a module has, which of them need a question first, and whether it tells of days.
    fn look_up(&self, conn: &Connection, id: &str) {
        let (tell, id) = (self.tell.clone(), id.to_string());
        let again = conn.clone();
        manifest(conn, &id.clone(), move |m, _| {
            tell(Told::News(News::Commands(id.clone(), m.commands)));
            if m.events.iter().any(|e| e.name == DAYS) {
                again.subscribe(&topic(&id, DAYS));
            }
        });
    }
}

/// Its manifest and its folder.
fn manifest(conn: &Connection, id: &str, then: impl Fn(Manifest, Option<String>) + Send + 'static) {
    conn.call_then(Call::new(CORE, MODULE_MANIFEST, json!(ModuleInput { module: id.into() })), move |u| {
        if let Update::Done(Outcome::Ok { value }) = u {
            // Where it lies is no part of the manifest: only Core knows it.
            let folder = value["folder"].as_str().map(str::to_string);
            if let Ok(m) = serde_json::from_value::<Manifest>(value) {
                then(m, folder);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::pipe::Listener;
    use mantel_protocol::{Hub, Server};
    use std::sync::mpsc::{channel, Receiver, Sender};

    const SOON: Duration = Duration::from_secs(10);

    /// As much of Core as the bar can tell from the real one.
    struct Core {
        hub: Hub,
        seen: Mutex<Sender<Vec<ItemRef>>>,
        looks: Mutex<Sender<Value>>,
        conn: Mutex<Option<Connection>>,
    }
    impl Handler for Core {
        fn started(&self, conn: &Connection) {
            *self.conn.lock().unwrap() = Some(conn.clone());
        }
        fn subscribe(&self, conn: &Connection, topic: &str) {
            if self.hub.subscribe(topic, conn).is_none() {
                conn.closed_topic(topic, "unknown_topic", "There is no such topic here.");
            }
        }
        fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
            let _ = self.seen.lock().unwrap().send(items);
        }
        fn call(&self, _: &Connection, call: Call, reply: Reply) {
            if call.command == LOOK_SET {
                let _ = self.looks.lock().unwrap().send(call.input.clone());
            }
            reply.finish(match call.command.as_str() {
                MODULE_MANIFEST => Outcome::ok(json!({
                    "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 0 }, "program": "demo.exe", "data_version": 1,
                    "settings": [{ "key": "step", "title": "Step", "value": { "type": "integer" }, "default": 1 }],
                    "commands": [{ "name": "find", "about": "Finds.", "search": true }, { "name": "delete", "about": "Deletes.", "destructive": true }],
                    "events": [{ "name": "items", "about": "Shows." }, { "name": "days", "about": "Days." }]
                })),
                LOOK_DAYS if call.input["from"] == "2027-03-01" => {
                    Outcome::ok(json!({ "from": "2027-03-01", "until": "2027-04-05", "events": [{ "id": "1", "title": "Tide", "start": "2027-03-02", "end": "2027-03-03" }, 7] }))
                }
                LOOK_SET => Outcome::ok(Value::Null),
                "find" => Outcome::ok(json!({ "results": [{ "id": "1", "title": call.input["query"], "action": { "command": "open" } }] })),
                "delete" if call.confirmed => Outcome::ok(Value::Null),
                _ => Outcome::denied("No."),
            });
        }
    }
    fn core(name: &PipeName) -> (Arc<Core>, Server, Receiver<Vec<ItemRef>>) {
        let (c, server, seen, _) = core_with_looks(name);
        (c, server, seen)
    }
    fn core_with_looks(name: &PipeName) -> (Arc<Core>, Server, Receiver<Vec<ItemRef>>, Receiver<Value>) {
        let ((tx, rx), (looks, told)) = (channel(), channel());
        let c = Arc::new(Core { hub: Hub::new(), seen: Mutex::new(tx), looks: Mutex::new(looks), conn: Default::default() });
        c.hub.set(MODULES, json!({})).unwrap();
        let give = c.clone();
        let server = Server::start(Listener::bind(name).unwrap(), Hello::new("test", "1", Role::Core), Arc::new(move |_, _| Ok(give.clone()))).unwrap();
        (c, server, rx, told)
    }
    fn client(name: &PipeName) -> (Client, Receiver<Told>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let c = Client::start(Some(name.clone()), move |t| {
            if !for_the_settings(&t) {
                let _ = tx.lock().unwrap().send(t);
            }
        });
        (c, rx)
    }
    /// A test of its own looks at these.
    fn for_the_settings(t: &Told) -> bool {
        matches!(t, Told::News(News::Installed(_) | News::Settings(..) | News::Listed(..) | News::Values(..) | News::Shortcuts(_)))
    }
    fn text(s: &str) -> Value {
        json!({ "i": { "item": "island", "label": "Demo", "parts": [{ "part": "text", "text": s }] } })
    }
    fn demo(state: &str) -> Value {
        json!({ "demo": { "state": state, "name": "Demo", "version": "1.0.0" } })
    }
    fn items(t: Told) -> Items {
        match t {
            Told::News(News::Items(_, i)) => i,
            t => panic!("{t:?}"),
        }
    }

    #[test]
    fn the_bar_finds_core_whenever_it_comes_and_loses_only_its_items() {
        let name = PipeName::for_test("bar-client");
        // The bar is there first.
        let (bar, told) = client(&name);
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
        bar.ask(Ask { module: "demo".into(), label: "x".into(), command: "x".into(), input: Value::Null }, false);
        assert!(matches!(told.recv_timeout(SOON).unwrap(), Told::Ended(_, Outcome::Unavailable { .. })));

        let (c, server, seen) = core(&name);
        c.hub.set("demo/items", text("one")).unwrap();
        c.hub.set(MODULES, demo("on")).unwrap();
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::News(News::On([("demo".to_string(), "Demo".to_string())].into())));
        let (mut commands, mut shown) = (None, None);
        for _ in 0..2 {
            match told.recv_timeout(SOON).unwrap() {
                Told::News(News::Commands(_, c)) => commands = Some(c),
                t => shown = Some(items(t)),
            }
        }
        assert_eq!(commands.unwrap().len(), 2);
        assert_eq!(shown.unwrap(), ext::read(&text("one")));

        // Many changes are looked at together, and one that shows nothing new is not passed on.
        for n in 0..500 {
            c.hub.set("demo/items", text(&n.to_string())).unwrap();
        }
        let (mut n, mut last) = (0, Items::new());
        while last != ext::read(&text("499")) {
            last = items(told.recv_timeout(SOON).unwrap());
            n += 1;
        }
        assert!(n < 100, "{n} times");
        let mut odd = text("499");
        odd["i"]["colour"] = json!("red");
        c.hub.set("demo/items", odd).unwrap();
        assert!(told.recv_timeout(Duration::from_millis(400)).is_err());

        bar.visible(vec![ext::at("demo", "i")]);
        assert_eq!(seen.recv_timeout(SOON).unwrap(), [ext::at("demo", "i")]);
        bar.search("boat", vec![("demo".into(), "find".into())]);
        let Told::Found(q, m, rows) = told.recv_timeout(SOON).unwrap() else { panic!() };
        assert_eq!((q.as_str(), m.as_str(), rows[0].title.as_str()), ("boat", "demo", "boat"));
        // One that cannot answer is not waited for.
        bar.search("boat", vec![("demo".into(), "nothing".into())]);
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::Found("boat".into(), "demo".into(), vec![]));
        let delete = Ask { module: "demo".into(), label: "Delete".into(), command: "delete".into(), input: Value::Null };
        for (sure, ok) in [(false, false), (true, true)] {
            bar.ask(delete.clone(), sure);
            let Told::Ended(a, o) = told.recv_timeout(SOON).unwrap() else { panic!() };
            assert_eq!((a, matches!(o, Outcome::Ok { .. })), (delete.clone(), ok));
        }

        // Off and on again.
        c.hub.set(MODULES, demo("off")).unwrap();
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::News(News::On(Default::default())));

        // Core dies, and another one comes.
        drop(server);
        c.conn.lock().unwrap().take().unwrap().close();
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::News(News::Gone));
        let (c, _server, _seen) = core(&name);
        c.hub.set(MODULES, demo("on")).unwrap();
        assert!(matches!(told.recv_timeout(SOON).unwrap(), Told::News(News::On(m)) if m.len() == 1));
        drop(bar);
    }
    #[test]
    fn days_are_heard_of_modules_that_tell_of_them() {
        let name = PipeName::for_test("bar-days");
        let (c, _server, _seen) = core(&name);
        let of = |title: &str| json!({ "from": "2026-12-01", "until": "2027-01-01", "events": [{ "id": "1", "title": title, "start": "2026-12-27", "end": "2026-12-28" }] });
        c.hub.set("demo/items", json!({})).unwrap();
        c.hub.set("demo/days", of("Tea")).unwrap();
        c.hub.set(MODULES, demo("on")).unwrap();
        let (bar, told) = client(&name);
        let next = || loop {
            match told.recv_timeout(SOON).unwrap() {
                Told::News(News::Days(id, k)) => return (id, k.map(|k| k.events[0].title.clone())),
                Told::News(_) => {}
                t => panic!("{t:?}"),
            }
        };
        assert_eq!(next(), ("demo".into(), Some("Tea".into())));
        c.hub.set("demo/days", of("Lunch")).unwrap();
        assert_eq!(next(), ("demo".into(), Some("Lunch".into())));
        // Core empties the topics of a module that is switched off.
        c.hub.set("demo/days", json!({})).unwrap();
        assert_eq!(next(), ("demo".into(), None));

        let (from, until) = (Date::new(2027, 3, 1), Date::new(2027, 4, 5));
        bar.look_days("demo".into(), from, until);
        let Told::Looked(m, a, b, Some(k)) = told.recv_timeout(SOON).unwrap() else { panic!() };
        assert_eq!((m.as_str(), a, b, k.events.len()), ("demo", from, until, 1));
        bar.look_days("demo".into(), until, until);
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::Looked("demo".into(), until, until, None));
    }
    #[test]
    fn the_settings_hear_of_every_module_and_of_a_shortcut_that_led_to_nothing() {
        let name = PipeName::for_test("bar-settings");
        let (c, _server, _seen) = core(&name);
        c.hub.set(MODULES, demo("off")).unwrap();
        c.hub.set("core/settings.demo", json!({ "step": 2 })).unwrap();
        c.hub.set(SHORTCUTS, json!({ "demo": { "go": { "title": "Go", "keys": "Ctrl+Alt+G", "state": "off" } } })).unwrap();
        let (tx, told) = channel();
        let tx = Mutex::new(tx);
        let _bar = Client::start(Some(name), move |t| tx.lock().unwrap().send(t).unwrap_or(()));
        let mut m = smooth_core::ext::Modules::default();
        let known = |m: &smooth_core::ext::Modules| m.installed().get("demo").is_some_and(|d| !d.shortcuts.is_empty() && d.setting("step").is_some_and(|s| s.1 == &json!(2)));
        while !known(&m) {
            if let Told::News(n) = told.recv_timeout(SOON).unwrap() {
                m.hear(n);
            }
        }
        assert!(!m.installed()["demo"].wanted());

        let conn = c.conn.lock().unwrap().clone().unwrap();
        let ended = json!({ "module": "demo", "title": "Go", "outcome": { "status": "failed", "code": "x", "message": "No room." } });
        assert_eq!(conn.call(Call::new("bar", SHORTCUT_ENDED, ended)).wait_for(SOON), Some(Outcome::ok(Value::Null)));
        while let Ok(t) = told.recv_timeout(SOON) {
            if let Told::Ended(a, o) = t {
                assert_eq!((a.module.as_str(), a.label.as_str(), ext::said(&o)), ("demo", "Go", Some("No room.".into())));
                return;
            }
        }
        panic!("it did not say so");
    }
    #[test]
    fn a_notice_that_could_not_be_dismissed_is_told_again() {
        let name = PipeName::for_test("bar-dismiss");
        let (c, _server, _seen) = core(&name);
        let notice = json!({ "n": { "item": "notice", "source": "Mail", "title": "Harbour plan", "time": 5, "dismiss": { "command": "hide" } } });
        c.hub.set("demo/items", notice.clone()).unwrap();
        c.hub.set(MODULES, demo("on")).unwrap();
        let (bar, told) = client(&name);
        let items_of = |told: &Receiver<Told>| loop {
            if let Told::News(News::Items(_, i)) = told.recv_timeout(SOON).unwrap() {
                return i;
            }
        };
        assert_eq!(items_of(&told), ext::read(&notice));
        while told.recv_timeout(Duration::from_millis(300)).is_ok() {}

        // This Core says no to everything it does not know.
        let ask = |command: &str| Ask { module: "demo".into(), label: "Harbour plan".into(), command: command.into(), input: Value::Null };
        bar.dismiss(ext::at("demo", "n"), 5, &ask("hide"));
        assert!(matches!(told.recv_timeout(SOON).unwrap(), Told::Dismissed(at, 5, Outcome::Denied { .. }) if at == ext::at("demo", "n")));
        // Nothing is different, and it is told all the same, but only once.
        bar.look_again("demo");
        assert_eq!(items_of(&told), ext::read(&notice));
        assert!(told.recv_timeout(Duration::from_millis(400)).is_err());
        bar.look_again("a module that is not there");
        assert!(told.recv_timeout(Duration::from_millis(400)).is_err());
    }

    #[test]
    fn core_hears_how_the_bar_looks_when_that_changes_and_when_it_comes() {
        use mantel_protocol::look::{Accent, Theme};
        let name = PipeName::for_test("bar-look");
        let (bar, told) = client(&name);
        let light = Look { theme: Theme::Light, accent: Accent([1, 2, 3]), reduced_motion: false, transparency: true, corners: 100 };
        let dark = Look { theme: Theme::Dark, ..light };
        // Said before there is anybody to hear it.
        bar.look(light);
        let (c, server, _seen, looks) = core_with_looks(&name);
        assert_eq!(looks.recv_timeout(SOON).unwrap(), json!(light));
        bar.look(light);
        bar.look(dark);
        assert_eq!(looks.recv_timeout(SOON).unwrap(), json!(dark), "the same again is not said");
        // Only the corners are others.
        let dark = Look { corners: 0, ..dark };
        bar.look(dark);
        assert_eq!(looks.recv_timeout(SOON).unwrap(), json!(dark));

        drop(server);
        c.conn.lock().unwrap().take().unwrap().close();
        assert_eq!(told.recv_timeout(SOON).unwrap(), Told::News(News::Gone));
        let (_c, _server, _seen, looks) = core_with_looks(&name);
        assert_eq!(looks.recv_timeout(SOON).unwrap(), json!(dark));
        assert!(looks.recv_timeout(Duration::from_millis(300)).is_err());
    }
}
