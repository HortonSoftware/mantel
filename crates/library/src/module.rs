//! The library as a module of Core. It finds out which modules offer files, listens to them, and hands on what the person wants done
//! with a file to the module that owns it.
use crate::model::{key, Ask, Can, Entry};
use crate::search::Query;
use crate::time::{clock, length, local, now, Day};
use crate::window::{self, Hands, Shared};
use crate::{lock, out};
use mantel_kit::window::Handle;
use mantel_protocol::files::{self, FileKind, Files, ListInput, OfFile};
use mantel_protocol::item::*;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::names::{self, ModuleInput, ModuleState, SearchInput};
use mantel_protocol::phone::ToPhone;
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::collections::HashSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "library/items";
/// The panel in the bar is for a glance, and Start for the best few.
const FEW: usize = 5;
const FOUND: usize = 8;
const DRAW: &str = "draw";

fn row(e: &Entry, today: Day) -> Row {
    let of = json!({ "module": &*e.module, "id": e.file.id });
    let day = e.day.said(today);
    let video = e.file.kind == FileKind::Video;
    // The bar reads pictures of any size, but a small one is there at once.
    let picture = e.file.thumb.clone().or_else(|| (!video).then(|| e.file.path.clone())).filter(|p| Path::new(p).is_absolute());
    let detail = match e.file.seconds {
        Some(s) => format!("Video, {}", length(s)),
        None => e.file.name.clone(),
    };
    Row {
        id: format!("{}-{}", e.module, e.file.id),
        title: format!("{day}, {}", clock(e.minute)),
        detail: Some(detail),
        icon: Some(picture.map_or_else(|| Mark::Glyph(if video { "video" } else { "picture" }.into()), Mark::Picture)),
        parts: vec![],
        action: Some(Action::with("open", of)),
        ..Row::default()
    }
}

/// What the bar gets to see.
pub fn items(all: &[Arc<Entry>], can_copy: impl Fn(&Entry) -> bool, today: Day) -> Items {
    let button = |label: &str, glyph: &str, action: Action| Part::Button { label: label.into(), icon: Some(Mark::Glyph(glyph.into())), role: ButtonRole::Normal, press: Press::Action(action) };
    let mut parts: Vec<Part> = all
        .iter()
        .take(FEW)
        .map(|e| {
            let mut r = row(e, today);
            if can_copy(e) {
                r.parts.push(button("Copy", "copy", Action::with("copy", json!({ "module": &*e.module, "id": e.file.id }))));
            }
            Part::Row(r)
        })
        .collect();
    if parts.is_empty() {
        parts.push(Part::Text { text: "No pictures or videos yet".into(), role: TextRole::Caption });
    }
    parts.push(button("Open library", "library", Action::new("open")));
    Items::from([
        (
            "island".into(),
            Item::Island(Island { label: "Library".into(), parts: vec![Part::Icon { mark: Mark::Glyph("library".into()), label: Some("Library".into()) }], open: Some("latest".into()), action: None }),
        ),
        ("latest".into(), Item::Panel(Panel { title: "Library".into(), parts })),
    ])
}

/// What a module says of itself that matters here. `None`: it has nothing to do with files.
pub fn offers(m: &Manifest) -> Option<(Can, bool)> {
    let has = |name: &str| m.commands.iter().any(|c| c.name == name);
    let files = m.events.iter().any(|e| e.name == files::FILES);
    let can = Can { list: has(files::LIST), show: files && has(files::SHOW), copy: files && has(files::COPY), delete: files && has(files::DELETE), draw: has(DRAW) };
    (files || can.draw).then_some((can, files))
}

/// Everything there is besides the window.
pub struct Side {
    pub shared: Arc<Shared>,
    phone: ToPhone,
    hub: Hub,
    conn: Mutex<Option<Connection>>,
    /// The modules that run, by what Core said last.
    on: Mutex<HashSet<String>>,
    over: Mutex<Sender<()>>,
    me: Weak<Side>,
}

impl Side {
    pub fn new(over: Sender<()>) -> Arc<Side> {
        let side =
            Arc::new_cyclic(|me| Side { shared: Arc::default(), phone: ToPhone::default(), hub: Hub::new(), conn: Mutex::new(None), on: Mutex::default(), over: Mutex::new(over), me: me.clone() });
        side.publish();
        side
    }
    fn conn(&self) -> Option<Connection> {
        lock(&self.conn).clone()
    }
    /// Asks and does not wait. `then` runs on the thread that reads.
    fn ask(&self, call: Call, then: impl FnOnce(&Side, Outcome) + Send + 'static) {
        let (me, mut then) = (self.me.clone(), Some(then));
        let Some(conn) = self.conn() else { return };
        conn.call_then(call, move |u| {
            if let (Update::Done(o), Some(side)) = (u, me.upgrade()) {
                if let Some(then) = then.take() {
                    then(&side, o);
                }
            }
        });
    }
    /// What there is has changed.
    fn changed(&self) {
        self.publish();
        self.shared.repaint();
        self.pages();
    }
    fn publish(&self) {
        let items = {
            let m = lock(&self.shared.model);
            items(&m.all(), |e| m.can(&e.module).copy, local(now()).0)
        };
        let _ = self.hub.set(ITEMS, serde_json::to_value(items).unwrap_or_default());
    }
    /// Older files, page after page, as long as the window is open.
    fn pages(&self) {
        let asks = lock(&self.shared.model).asks();
        for a in asks {
            self.ask(list(&a), move |side, o| {
                let files = match &o {
                    Outcome::Ok { value } => Some(Files::read(value)),
                    _ => None,
                };
                lock(&side.shared.model).page(&a, files);
                side.shared.repaint();
                side.pages();
            });
        }
    }
    fn modules(&self, all: &Value) {
        let Ok(all) = serde_json::from_value::<names::Modules>(all.clone()) else { return };
        let now: HashSet<String> = all.into_iter().filter(|(_, s)| s.state == ModuleState::On).map(|(m, _)| m).collect();
        let was = std::mem::replace(&mut *lock(&self.on), now.clone());
        for m in was.difference(&now) {
            if let Some(c) = self.conn() {
                c.unsubscribe(&names::topic(m, files::FILES));
            }
            lock(&self.shared.model).without(m);
        }
        for m in now.difference(&was) {
            let m = m.clone();
            let call = Call::new(names::CORE, names::MODULE_MANIFEST, serde_json::to_value(ModuleInput { module: m.clone() }).unwrap_or_default());
            self.ask(call, move |side, o| {
                let Outcome::Ok { value } = o else { return };
                let Some((can, files)) = serde_json::from_value::<Manifest>(value).ok().and_then(|m| offers(&m)) else { return };
                // It may have ended in the meantime.
                if !lock(&side.on).contains(&m) {
                    return;
                }
                lock(&side.shared.model).module(&m, can);
                if let Some(c) = side.conn().filter(|_| files) {
                    c.subscribe(&names::topic(&m, files::FILES));
                }
                side.shared.repaint();
            });
        }
        self.changed();
    }
    fn trouble(&self, why: String) {
        lock(&self.shared.model).trouble = Some(why);
        self.shared.repaint();
    }
    fn open(&self, file: Option<u64>) {
        let Some(me) = self.me.upgrade() else { return };
        window::open(&self.shared, me.clone(), file, move || me.pages());
    }
    fn tell(&self, e: &Entry, command: &str, what: &'static str) {
        self.ask(of_file(e, command), move |side, o| {
            if let Some(why) = said(&o) {
                side.trouble(format!("{what}: {why}"));
            }
        });
    }
}

fn list(a: &Ask) -> Call {
    Call::new(&a.module, files::LIST, serde_json::to_value(ListInput { before: Some(a.before), limit: a.limit }).unwrap_or_default())
}
fn of_file(e: &Entry, command: &str) -> Call {
    Call::new(&e.module, command, serde_json::to_value(OfFile { id: e.file.id }).unwrap_or_default())
}
/// Why something did not work, for people. Nothing if it did.
fn said(o: &Outcome) -> Option<String> {
    match o {
        Outcome::Ok { .. } | Outcome::Cancelled => None,
        Outcome::Denied { message } | Outcome::Failed { message, .. } | Outcome::Unavailable { message } | Outcome::Uncertain { message } => Some(message.clone()),
    }
}

/// Several files being deleted at once, each by its own module.
#[derive(Debug)]
pub struct Batch {
    all: usize,
    left: usize,
    why: Vec<String>,
}
impl Batch {
    pub fn new(all: usize) -> Batch {
        Batch { all, left: all, why: vec![] }
    }
    /// One is through: true if the file is gone. Then what to say once all are, if something is to be said.
    pub fn done(&mut self, o: &Outcome) -> (bool, Option<String>) {
        // Somebody else was faster, which comes to the same.
        let gone = matches!(o, Outcome::Ok { .. }) || matches!(o, Outcome::Failed { code, .. } if code == code::GONE);
        if !gone {
            self.why.push(said(o).unwrap_or_else(|| "It was stopped.".into()));
        }
        self.left -= 1;
        let say = (self.left == 0 && !self.why.is_empty()).then(|| match (self.all, self.why.len()) {
            (1, _) => format!("Not deleted: {}", self.why[0]),
            (all, n) => format!("{n} of {all} not deleted: {}", self.why[0]),
        });
        (gone, say)
    }
}

impl Hands for Side {
    fn show(&self, e: &Entry) {
        allow();
        self.tell(e, files::SHOW, "Not shown");
    }
    fn copy(&self, e: &Entry) {
        self.tell(e, files::COPY, "Not copied");
    }
    fn copy_all(&self, window: Handle, paths: Vec<PathBuf>) {
        if let Err(e) = out::copy(window, &paths) {
            self.trouble(format!("Not copied: {}", e.message()));
        }
    }
    fn phone_takes(&self, files: usize) -> bool {
        self.phone.takes(files)
    }
    fn to_phone(&self, paths: Vec<PathBuf>) {
        let me = self.me.clone();
        self.phone.send(&paths, move |o| {
            if let (Some(why), Some(side)) = (said(&o), me.upgrade()) {
                side.trouble(format!("Not sent: {why}"));
            }
        });
    }
    fn delete(&self, all: Vec<Arc<Entry>>) {
        let batch = Arc::new(Mutex::new(Batch::new(all.len())));
        for e in all {
            let batch = batch.clone();
            self.ask(of_file(&e, files::DELETE).confirmed(), move |side, o| {
                let (gone, say) = lock(&batch).done(&o);
                if gone {
                    lock(&side.shared.model).gone(e.key);
                }
                match say {
                    Some(why) => side.trouble(why),
                    None => side.shared.repaint(),
                }
            });
        }
    }
    fn draw(&self, with: &str, e: &Entry) {
        allow();
        self.ask(Call::new(with, DRAW, json!({ "path": e.file.path })), |side, o| {
            if let Some(why) = said(&o) {
                side.trouble(why);
            }
        });
    }
    fn play(&self, e: &Entry) {
        allow();
        if out::play(Path::new(&e.file.path)).is_err() {
            self.trouble("The video could not be opened.".into());
        }
    }
    fn drag(&self, window: Handle, paths: Vec<PathBuf>) {
        if let Err(e) = out::drag(window.hwnd(), &paths) {
            self.trouble(format!("Not handed over: {}", e.message()));
        }
    }
}
/// The other program may come to the front, since the person has just asked for it here.
fn allow() {
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// The newest files that fit, also among those that no topic holds. Waits for the modules, so it needs a thread of its own.
fn find(side: &Side, query: &Query, over: &dyn Fn() -> bool) -> Vec<Arc<Entry>> {
    let (known, modules) = {
        let m = lock(&side.shared.model);
        (m.all(), m.modules().into_iter().filter(|x| m.can(x).list).collect::<Vec<_>>())
    };
    let mut hits: Vec<Arc<Entry>> = known.iter().filter(|e| query.fits(e)).take(FOUND).cloned().collect();
    for module in modules {
        let mut before = known.iter().rev().find(|e| e.module == module).map(|e| (e.file.id, e.file.time));
        while let Some((id, time)) = before.take() {
            // Nothing older can be among the first ones any more.
            if over() || (hits.len() >= FOUND && hits.last().is_some_and(|h| h.file.time >= time)) {
                break;
            }
            let ask = Ask { module: module.clone(), before: id, limit: files::PAGE };
            let Some(Outcome::Ok { value }) = side.conn().and_then(|c| c.call(list(&ask)).wait_for(SHORT)) else { break };
            let page = Files::read(&value).files;
            // One that says the same again and again would never end.
            before = page.last().filter(|f| page.len() >= ask.limit && f.time <= time && f.id != id).map(|f| (f.id, f.time));
            hits.extend(page.into_iter().map(|f| Arc::new(Entry::new(&module, f))).filter(|e| query.fits(e)));
            hits.sort_by_key(|e| std::cmp::Reverse((e.file.time, e.file.id)));
            hits.truncate(FOUND);
        }
    }
    hits
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        *lock(&self.conn) = Some(conn.clone());
        conn.subscribe(names::LOOK);
        conn.subscribe(names::MODULES);
    }
    fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if self.phone.changed(conn, topic, data) {
            self.shared.repaint();
        }
        match topic {
            names::LOOK => self.shared.look(Look::read(data)),
            names::MODULES => self.modules(data),
            _ => {
                if let Some((module, files::FILES)) = names::split_topic(topic) {
                    lock(&self.shared.model).latest(module, Files::read(data));
                    Side::changed(self);
                }
            }
        }
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        if self.phone.closed(topic) {
            self.shared.repaint();
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let input = &call.input;
        let file = input["module"].as_str().zip(input["id"].as_u64()).map(|(m, id)| key(m, id));
        match call.command.as_str() {
            "open" => {
                self.open(file);
                reply.finish(Outcome::ok(Value::Null));
            }
            "copy" => {
                let entry = file.and_then(|k| lock(&self.shared.model).get(k));
                match entry {
                    Some(e) => self.ask(of_file(&e, files::COPY), |_, o| reply.finish(o)),
                    None => reply.finish(Outcome::failed(code::GONE, "This file is not there any more.")),
                }
            }
            "find" => {
                let text = serde_json::from_value::<SearchInput>(call.input).map(|s| s.query).unwrap_or_default();
                let today = local(now()).0;
                let query = Query::new(&text, today);
                let Some(me) = self.me.upgrade().filter(|_| !query.is_empty()) else {
                    return reply.finish(Outcome::ok(serde_json::to_value(Results::default()).unwrap_or_default()));
                };
                std::thread::spawn(move || {
                    let hits = find(&me, &query, &|| reply.is_cancelled());
                    if reply.is_cancelled() {
                        return reply.finish(Outcome::Cancelled);
                    }
                    let results = Results { results: hits.iter().map(|e| row(e, today)).collect() };
                    reply.finish(Outcome::ok(serde_json::to_value(results).unwrap_or_default()));
                });
            }
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "The library has no such command.")),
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
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {
        // Whoever looks at the panel after midnight should not see "Today" on yesterday's pictures.
        self.publish();
    }
    fn stop(&self, _: &Connection, _: Stop) {
        let _ = lock(&self.over).send(());
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let (over, wait) = channel();
    let side = Side::new(over);
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Library", env!("CARGO_PKG_VERSION"), role), side, SHORT)?;
    // Everything else happens on the thread that reads and on that of the window.
    let _ = wait.recv();
    conn.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{file, Module};
    use mantel_protocol::ends::duplex;
    use mantel_protocol::files::File;
    use std::time::Instant;

    fn manifest(text: &str) -> Manifest {
        let (m, found) = Manifest::read(text).unwrap();
        assert!(found.is_empty(), "{found:?}");
        m
    }

    /// Core with one module behind it that has files.
    struct Core {
        hub: Hub,
        module: Mutex<Module>,
        asked: Mutex<Vec<Call>>,
    }
    impl Core {
        fn tell(&self) {
            let _ = self.hub.set("capture/files", serde_json::to_value(lock(&self.module).topic()).unwrap());
        }
        fn state(&self, state: &str) {
            let _ = self.hub.set(names::MODULES, json!({ "capture": { "state": state, "name": "Capture", "version": "1" }, "other": { "state": "on", "name": "Other", "version": "1" } }));
        }
    }
    impl Handler for Core {
        fn subscribe(&self, conn: &Connection, topic: &str) {
            self.hub.subscribe(topic, conn);
        }
        fn unsubscribe(&self, conn: &Connection, topic: &str) {
            self.hub.unsubscribe(topic, conn);
        }
        fn call(&self, _: &Connection, call: Call, reply: Reply) {
            lock(&self.asked).push(call.clone());
            let id = call.input["id"].as_u64();
            reply.finish(match call.command.as_str() {
                names::MODULE_MANIFEST if call.input["module"] == "capture" => Outcome::ok(serde_json::from_str(include_str!("../../capture/module.json")).unwrap()),
                names::MODULE_MANIFEST => Outcome::ok(json!({ "id": "other", "name": "Other", "version": "1", "protocol": { "major": 1, "minor": 0 }, "program": "x.exe" })),
                files::LIST => {
                    let i: ListInput = serde_json::from_value(call.input).unwrap();
                    lock(&self.module)
                        .page(&Ask { module: "capture".into(), before: i.before.unwrap(), limit: i.limit })
                        .map_or(Outcome::failed("gone", "Gone."), |f| Outcome::ok(serde_json::to_value(f).unwrap()))
                }
                files::DELETE if !call.confirmed => Outcome::denied("Not confirmed."),
                files::DELETE if id == Some(2) => Outcome::failed("disk", "Another program is using it."),
                files::DELETE => {
                    let mut m = lock(&self.module);
                    let n = m.0.len();
                    m.0.retain(|f| Some(f.id) != id);
                    if m.0.len() == n {
                        Outcome::failed("gone", "Gone.")
                    } else {
                        Outcome::ok(Value::Null)
                    }
                }
                "send_file" => Outcome::failed("full", "The phone is full."),
                _ => Outcome::ok(Value::Null),
            });
        }
    }
    fn both(n: u64) -> (Arc<Side>, Arc<Core>, Connection, Connection) {
        let core = Arc::new(Core { hub: Hub::new(), module: Mutex::new(Module::new(n)), asked: Mutex::default() });
        core.hub.set("core/look", json!({})).unwrap();
        core.tell();
        core.state("on");
        let (a, b) = duplex(1 << 16);
        let c = core.clone();
        let there = std::thread::spawn(move || Connection::accept(b, &Hello::new("Core", "1", Role::Core), SHORT, |_| Ok(c)).unwrap());
        let side = Side::new(channel().0);
        let here = Connection::open(a, &Hello::new("Library", "1", Role::Tool), side.clone(), SHORT).unwrap();
        (side, core, here, there.join().unwrap())
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < SHORT, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_items_fit_the_manifest() {
        let m = manifest(include_str!("../module.json"));
        let video = File { kind: FileKind::Video, seconds: Some(83.0), ..file(9, 5000) };
        let all: Vec<_> = (1..9).map(|i| file(i, i * 1000)).chain([video]).map(|f| Arc::new(Entry::new(&"capture".into(), f))).collect();
        for (all, rows) in [(&all[..], FEW), (&all[8..], 1), (&[], 0)] {
            let made = items(all, |_| true, Day(0));
            let found = check(&made, &m);
            assert!(found.is_empty(), "{found:?}");
            let Item::Panel(p) = &made["latest"] else { panic!() };
            assert_eq!(p.parts.iter().filter(|p| matches!(p, Part::Row(_))).count(), rows);
        }
        let found = Results { results: all.iter().map(|e| row(e, Day(0))).collect() };
        let found = check_results(&found, &m);
        assert!(found.is_empty(), "{found:?}");
    }
    #[test]
    fn capture_is_known_by_its_manifest() {
        let capture = manifest(include_str!("../../capture/module.json"));
        assert_eq!(offers(&capture), Some((Can { list: true, show: true, copy: true, delete: true, draw: true }, true)));
        assert_eq!(offers(&manifest(include_str!("../../google/module.json"))), None);
        assert_eq!(offers(&manifest(include_str!("../module.json"))), None, "its own copy is of something else");
    }
    #[test]
    fn a_module_is_found_paged_and_left_out_while_it_is_off() {
        let (side, core, _here, _there) = both(1700);
        let n = || lock(&side.shared.model).all().len();
        until("the latest ones", || n() == files::LATEST);
        lock(&side.shared.model).open(true);
        side.pages();
        until("all pages", || n() == 1700);
        core.state("stopping");
        until("off", || n() == 0);
        assert_eq!(lock(&side.shared.model).trouble, None);
        core.state("on");
        until("back again", || n() == 1700);
        lock(&side.shared.model).open(false);
        assert_eq!(n(), files::LATEST);
    }
    #[test]
    fn deleting_goes_to_the_owner_and_says_what_did_not_work() {
        let (side, core, _here, _there) = both(5);
        let all = || lock(&side.shared.model).all();
        until("five", || all().len() == 5);
        // Number 1 has been deleted by somebody else already, and number 2 cannot be.
        let of = all().iter().filter(|e| e.file.id != 4).cloned().collect();
        lock(&core.module).0.retain(|f| f.id != 1);
        side.delete(of);
        until("said", || lock(&side.shared.model).trouble.is_some());
        assert_eq!(lock(&side.shared.model).trouble.as_deref(), Some("1 of 4 not deleted: Another program is using it."));
        assert_eq!(all().iter().map(|e| e.file.id).collect::<Vec<_>>(), [4, 2], "what is still there stays");
        assert!(lock(&core.asked).iter().filter(|c| c.command == files::DELETE).all(|c| c.confirmed && c.to == "capture"));
        assert_eq!(Batch::new(1).done(&Outcome::denied("No.")), (false, Some("Not deleted: No.".into())));
    }
    #[test]
    fn files_go_to_the_phone_while_it_is_there_and_a_failure_is_said() {
        let (side, core, _here, _there) = both(3);
        core.hub.set("phone/ready", json!({ "files": true })).unwrap();
        let paths = || vec![PathBuf::from(r"C:\Pictures\harbour.png")];
        side.to_phone(paths());
        assert_eq!(lock(&side.shared.model).trouble.as_deref(), Some("Not sent: The phone is not there."));
        core.hub.set(names::MODULES, json!({ "phone": { "state": "on", "name": "Phone", "version": "1" } })).unwrap();
        until("a phone", || side.phone.there());
        side.to_phone(paths());
        until("said", || lock(&side.shared.model).trouble.as_deref() == Some("Not sent: The phone is full."));
        let asked = lock(&core.asked);
        let call = asked.iter().find(|c| c.command == "send_file").unwrap();
        assert_eq!((call.to.as_str(), &call.input), ("phone", &json!({ "paths": [r"C:\Pictures\harbour.png"] })));
    }
    #[test]
    fn search_finds_old_files_that_no_topic_holds() {
        let (side, _core, _here, _there) = both(3000);
        until("the latest ones", || lock(&side.shared.model).all().len() == files::LATEST);
        let ids = |q: &str| find(&side, &Query::new(q, Day(0)), &|| false).iter().map(|e| e.file.id).collect::<Vec<_>>();
        assert_eq!(ids("file 1234"), [1234]);
        assert_eq!(ids("file"), (2993..=3000).rev().collect::<Vec<_>>());
        assert_eq!(ids("nothing"), [] as [u64; 0]);
        assert_eq!(find(&side, &Query::new("1234", Day(0)), &|| true).len(), 0, "cancelled");
        assert_eq!(lock(&side.shared.model).all().len(), files::LATEST, "and keeps nothing");
    }
}
