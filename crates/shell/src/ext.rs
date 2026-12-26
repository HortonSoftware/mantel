//! The connection to Core, on a thread of its own. The bar never waits for it: what comes in is read and compared
//! here, and only what is different is passed on.
//!
//! Without Core the thread sleeps in `connect_when_up`, on a named event that Core sets as soon as it listens. Nothing asks
//! again and again whether it is there.
use mantel_protocol::item::Items;
use mantel_protocol::message::ItemRef;
use mantel_protocol::names::{topic, ModuleInput, SearchInput, CORE, ITEMS, MODULES, MODULE_MANIFEST};
use mantel_protocol::pipe::{connect_when_up, PipeName, Stopper, HELLO_TIME};
use mantel_protocol::{json, names, Call, Connection, Ended, Handler, Hello, Manifest, Outcome, Role, Update, Value};
use smooth_core::ext::{self, item::Row, Ask, News};
use std::collections::BTreeMap;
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
    /// What a module found for these words.
    Found(String, String, Vec<Row>),
}
type Tell = Arc<dyn Fn(Told) + Send + Sync>;

#[derive(Default)]
struct Inbox {
    conn: Option<Connection>,
    /// The last of each topic that was not looked at yet.
    modules: Option<Arc<Value>>,
    items: BTreeMap<String, Arc<Value>>,
    ended: bool,
    visible: Vec<ItemRef>,
    searching: Vec<u64>,
    stopped: bool,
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
        let conn = self.inner.lock().conn.clone();
        let Some(conn) = conn else {
            return (self.inner.tell)(Told::Ended(a, Outcome::unavailable("")));
        };
        let mut call = Call::new(&a.module, &a.command, a.input.clone());
        call.confirmed = confirmed;
        let tell = self.inner.tell.clone();
        conn.call_then(call, move |u| {
            if let Update::Done(o) = u {
                tell(Told::Ended(a.clone(), o));
            }
        });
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
                if let Update::Done(Outcome::Ok { value }) = u {
                    tell(Told::Found(query.clone(), module.clone(), ext::found(&value)));
                }
            })
        };
        let ids: Vec<u64> = commands.into_iter().map(ask).collect();
        self.inner.lock().searching = ids;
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

/// Runs on the thread that reads the pipe, so it only puts things down.
struct Ear(Arc<Inner>);
impl Ear {
    fn put(&self, name: &str, data: Arc<Value>) {
        let mut i = self.0.lock();
        if name == MODULES {
            i.modules = Some(data);
        } else if let Some((module, ITEMS)) = names::split_topic(name) {
            i.items.insert(module.into(), data);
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
                (i.modules, i.ended) = (None, false);
                i.items.clear();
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
            i.visible.clone()
        };
        if !visible.is_empty() {
            conn.visible(visible);
        }
        conn.subscribe(MODULES);
        let mut on: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut shown: BTreeMap<String, Items> = BTreeMap::new();
        loop {
            let (modules, items, over) = {
                let i = self.lock();
                let mut i = self.moved.wait_while(i, |i| i.modules.is_none() && i.items.is_empty() && !i.ended && !i.stopped).unwrap_or_else(|e| e.into_inner());
                (i.modules.take(), std::mem::take(&mut i.items), i.ended || i.stopped)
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
                        shown.remove(id);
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
            }
            for (id, data) in items.into_iter().filter(|(id, _)| on.contains_key(id)) {
                let new = ext::read(&data);
                if shown.get(&id) != Some(&new) {
                    shown.insert(id.clone(), new.clone());
                    (self.tell)(Told::News(News::Items(id, new)));
                }
            }
            // Whatever comes meanwhile is looked at together.
            std::thread::sleep(ext::PACE);
        }
        let mut i = self.lock();
        i.conn = None;
        i.searching.clear();
        drop(i);
        (self.tell)(Told::News(News::Gone));
    }

    /// Which commands a module has, and which of them need a question first.
    fn look_up(&self, conn: &Connection, id: &str) {
        let (tell, id) = (self.tell.clone(), id.to_string());
        conn.call_then(Call::new(CORE, MODULE_MANIFEST, json!(ModuleInput { module: id.clone() })), move |u| {
            if let Update::Done(Outcome::Ok { value }) = u {
                if let Ok(m) = serde_json::from_value::<Manifest>(value) {
                    tell(Told::News(News::Commands(id.clone(), m.commands)));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::pipe::Listener;
    use mantel_protocol::{Hub, Reply, Server};
    use std::sync::mpsc::{channel, Receiver, Sender};

    const SOON: Duration = Duration::from_secs(10);

    /// As much of Core as the bar can tell from the real one.
    struct Core {
        hub: Hub,
        seen: Mutex<Sender<Vec<ItemRef>>>,
        calls: Mutex<Vec<(String, bool)>>,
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
            self.calls.lock().unwrap().push((format!("{}/{}", call.to, call.command), call.confirmed));
            reply.finish(match call.command.as_str() {
                MODULE_MANIFEST => Outcome::ok(json!({
                    "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 0 }, "program": "demo.exe", "data_version": 1,
                    "commands": [{ "name": "find", "about": "Finds.", "search": true }, { "name": "delete", "about": "Deletes.", "destructive": true }]
                })),
                "find" => Outcome::ok(json!({ "results": [{ "id": "1", "title": call.input["query"], "action": { "command": "open" } }] })),
                "delete" if call.confirmed => Outcome::ok(Value::Null),
                _ => Outcome::denied("No."),
            });
        }
    }
    fn core(name: &PipeName) -> (Arc<Core>, Server, Receiver<Vec<ItemRef>>) {
        let (tx, rx) = channel();
        let c = Arc::new(Core { hub: Hub::new(), seen: Mutex::new(tx), calls: Default::default(), conn: Default::default() });
        c.hub.set(MODULES, json!({})).unwrap();
        let give = c.clone();
        let server = Server::start(Listener::bind(name).unwrap(), Hello::new("test", "1", Role::Core), Arc::new(move |_, _| Ok(give.clone()))).unwrap();
        (c, server, rx)
    }
    fn client(name: &PipeName) -> (Client, Receiver<Told>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let c = Client::start(Some(name.clone()), move |t| {
            let _ = tx.lock().unwrap().send(t);
        });
        (c, rx)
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
}
