//! Core with real modules: the samples, each a process of its own.

mod common;

use common::Scratch;
use mantel_hub::keyboard::{Keyboard, Pressed};
use mantel_hub::{store, Core, Home, Times};
use mantel_protocol::line::{write_line, LineReader};
use mantel_protocol::manifest::Keys;
use mantel_protocol::message::{code, ItemRef};
use mantel_protocol::names::{self, ModuleState, ModuleStatus, Modules, ShortcutState};
use mantel_protocol::pipe::{connect, connect_when_up, PipeName, Stopper};
use mantel_protocol::*;
use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

/// Much longer than anything here should take, so that a busy computer fails no test.
const LONG: Duration = Duration::from_secs(20);

// --- a bar ---

#[derive(Default)]
struct Seen {
    topics: Mutex<HashMap<String, Arc<Value>>>,
    came: Condvar,
}

impl Handler for Seen {
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        self.topics.lock().unwrap().insert(topic.into(), data.clone());
        self.came.notify_all();
    }
    /// Kept under the name of the command, as if it were a topic.
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        self.topics.lock().unwrap().insert(call.command, Arc::new(call.input));
        self.came.notify_all();
        reply.finish(Outcome::ok(Value::Null));
    }
}

struct Bar {
    conn: Connection,
    seen: Arc<Seen>,
}

impl Bar {
    fn new(pipe: &PipeName) -> Bar {
        let seen = Arc::new(Seen::default());
        let ends = connect(pipe, LONG).unwrap().ends().unwrap();
        let conn = Connection::open(ends, &Hello::new("Bar", "0.0.1", Role::Bar), seen.clone(), LONG).unwrap();
        conn.subscribe(names::MODULES);
        Bar { conn, seen }
    }

    fn wait(&self, topic: &str, what: &str, good: impl Fn(&Value) -> bool) -> Arc<Value> {
        let until = Instant::now() + LONG;
        let mut topics = self.seen.topics.lock().unwrap();
        loop {
            if let Some(v) = topics.get(topic).filter(|v| good(v)) {
                return v.clone();
            }
            let left = until.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("never {what}: {:?}", topics.get(topic)));
            topics = self.seen.came.wait_timeout(topics, left).unwrap().0;
        }
    }

    fn state(&self, module: &str, state: ModuleState) -> ModuleStatus {
        let of = |v: &Value| serde_json::from_value::<Modules>(v.clone()).unwrap().remove(module);
        let v = self.wait(names::MODULES, &format!("{module} {state:?}"), |v| of(v).is_some_and(|m| m.state == state));
        of(&v).unwrap()
    }

    fn ask(&self, to: &str, command: &str, input: Value) -> Outcome {
        self.conn.call(Call::new(to, command, input)).wait_for(LONG).unwrap_or_else(|| panic!("{to}/{command} is not answered"))
    }
    fn ok(&self, to: &str, command: &str, input: Value) -> Value {
        match self.ask(to, command, input) {
            Outcome::Ok { value } => value,
            other => panic!("{to}/{command}: {other:?}"),
        }
    }
    fn core(&self, command: &str, module: &str) -> Outcome {
        self.ask(names::CORE, command, json!({ "module": module }))
    }
}

/// The counter with one more setting, for long texts. It does not know it, and Core does not mind.
fn counter_with_text(home: &Scratch) {
    let file = home.install("counter").join("module.json");
    let manifest = std::fs::read_to_string(&file).unwrap();
    let more = r#""settings": [{ "key": "text", "title": "Text", "value": { "type": "string" }, "default": "" }, { "key": "step""#;
    std::fs::write(file, manifest.replace(r#""settings": [{ "key": "step""#, more)).unwrap();
}

/// The number on the island of the counter.
fn number(items: &Value) -> Option<u64> {
    items["island"]["parts"][0]["text"].as_str()?.parse().ok()
}

// --- a Core in this process ---

fn quick() -> Times {
    Times { waits: [Duration::from_millis(100), Duration::from_millis(400)], ..Times::default() }
}

struct Here {
    scratch: Scratch,
    pipe: PipeName,
    core: Option<Core>,
}

impl Here {
    fn new(what: &str) -> Here {
        Here { scratch: Scratch::new(what), pipe: PipeName::for_test(what), core: None }
    }
    fn begin(&mut self) -> Bar {
        self.core = Some(Core::start(Home::at(&self.scratch.0), &self.pipe, quick()).unwrap_or_else(|e| panic!("{e:?}")));
        Bar::new(&self.pipe)
    }
    fn begin_with(&mut self, keyboard: &Made) -> Bar {
        let core = Core::with(Home::at(&self.scratch.0), &self.pipe, quick(), Box::new(keyboard.clone()));
        self.core = Some(core.unwrap_or_else(|e| panic!("{e:?}")));
        let bar = Bar::new(&self.pipe);
        bar.conn.subscribe(names::SHORTCUTS);
        bar
    }
    fn end(&mut self) {
        if let Some(core) = self.core.take() {
            core.quit();
            core.wait();
        }
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.scratch.0.join("log").join("core.log")).unwrap()
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        self.end();
    }
}

// --- programs of their own ---

const PART: &str = "MANTEL_TEST_PART";

/// Not a test of anything: this program, started again by a test, is a Core, a bar or a writer here.
#[test]
fn part_in_another_process() {
    match std::env::var(PART).as_deref() {
        Ok("core") => {
            let core = Core::start(Home::current().unwrap(), &PipeName::current().unwrap(), Times::default());
            core.unwrap_or_else(|e| panic!("{e:?}")).wait();
        }
        // Writes the same file again and again, the way Core writes settings.
        Ok("writer") => {
            for n in 0u64.. {
                store::write(&Home::current().unwrap().path().join("large"), &large(n)).unwrap();
            }
        }
        // There before Core and after it, and says in a file how often it has seen one.
        Ok("bar") => {
            struct Told(Mutex<std::sync::mpsc::Sender<()>>);
            impl Handler for Told {
                fn ended(&self, _: &Connection, _: Ended) {
                    let _ = self.0.lock().unwrap().send(());
                }
            }
            let file = Home::current().unwrap().path().join("bar.txt");
            let (mut tries, mut met) = (0, 0);
            loop {
                tries += 1;
                let stream = connect_when_up(&PipeName::current().unwrap(), &Stopper::new().unwrap()).unwrap();
                let (tell, over) = std::sync::mpsc::channel();
                if let Ok(_conn) = Connection::open(stream.ends().unwrap(), &Hello::new("Bar", "0.0.1", Role::Bar), Arc::new(Told(Mutex::new(tell))), LONG) {
                    met += 1;
                    std::fs::write(&file, format!("{met} of {tries}")).unwrap();
                    let _ = over.recv();
                }
            }
        }
        _ => {}
    }
}

struct Other(Child);

impl Other {
    fn start(part: &str, home: &Scratch, pipe: &PipeName) -> Other {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "part_in_another_process"]).env(PART, part).env("MANTEL_HOME", &home.0).env("MANTEL_PIPE", pipe.as_str());
        Other(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
    }
    /// As the task manager would.
    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
    fn runs(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn eventually(what: &str, good: impl Fn() -> bool) {
    let until = Instant::now() + LONG;
    while !good() {
        assert!(Instant::now() < until, "never {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn core_elsewhere(home: &Scratch, pipe: &PipeName) -> (Other, Bar) {
    let core = Other::start("core", home, pipe);
    eventually("a Core", || connect(pipe, LONG).is_ok());
    (core, Bar::new(pipe))
}

/// A handle keeps the number of the process from being given to another.
struct Process(OwnedHandle);

impl Process {
    fn of_counter(bar: &Bar) -> Process {
        let id = bar.ok("counter", "process", json!({})).as_u64().unwrap() as u32;
        // SAFETY: the handle is new and ours.
        Process(unsafe { OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, id).unwrap().0) })
    }
    /// As if it had crashed.
    fn kill(&self) {
        // SAFETY: the handle is open, and it is the module that this test has started.
        unsafe { TerminateProcess(HANDLE(self.0.as_raw_handle()), 9) }.unwrap();
    }
    fn ends_within(&self, time: Duration) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), time.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

/// Goes up as soon as any thread of the process runs at all.
fn cycles(process: HANDLE) -> u64 {
    let mut n = 0;
    // SAFETY: the callers hold the handle open.
    unsafe { QueryProcessCycleTime(process, &mut n) }.unwrap();
    n
}

// --- the tests ---

#[test]
fn core_killed_ends_its_modules_but_not_the_bar() {
    let (home, pipe) = (Scratch::new("killed"), PipeName::for_test("killed"));
    home.install("counter");
    let mut standing = Other::start("bar", &home, &pipe);
    let seen = |n: &str| std::fs::read_to_string(home.0.join("bar.txt")).is_ok_and(|t| t.starts_with(n));
    let (core, bar) = core_elsewhere(&home, &pipe);
    bar.state("counter", ModuleState::On);
    eventually("a bar", || seen("1"));
    let module = Process::of_counter(&bar);
    assert!(!module.ends_within(Duration::ZERO));
    core.kill();
    assert!(module.ends_within(Duration::from_secs(5)), "the module outlives Core");
    assert!(standing.runs(), "the bar went with Core");
    // And both find each other again.
    let (_core, bar) = core_elsewhere(&home, &pipe);
    bar.state("counter", ModuleState::On);
    eventually("the bar again", || seen("2"));
    eprintln!("the bar met Core {}", std::fs::read_to_string(home.0.join("bar.txt")).unwrap());
}

/// The one above could pass because the counter ends when its pipe does. This one never ends by itself.
#[test]
fn core_killed_ends_a_module_that_would_stay() {
    let (home, pipe) = (Scratch::new("stay"), PipeName::for_test("stay"));
    home.install("counter");
    let folder = home.stumbler("stays");
    let (core, bar) = core_elsewhere(&home, &pipe);
    bar.state("stumbler", ModuleState::On);
    core.kill();
    // A program that runs cannot be deleted.
    let program = folder.join("mantel-sample-stumbler.exe");
    eventually("the end of the module", || std::fs::remove_file(&program).is_ok());
}

#[test]
fn core_holds_a_module_that_crashes_three_times() {
    let mut here = Here::new("held");
    here.scratch.install("counter");
    let folder = here.scratch.stumbler("crash");
    let bar = here.begin();
    let held = bar.state("stumbler", ModuleState::Held);
    assert_eq!(held.why.as_deref(), Some("it ended by itself with code 7"));
    let log = here.log();
    assert!(log.contains("stumbler: failed, 3 in a row") && !log.contains("4 in a row"), "{log}");
    assert_eq!(log.matches("stumbler: on").count(), 3, "{log}");
    // The other one does not mind.
    bar.ok("counter", "add", json!({}));
    assert!(matches!(bar.ask("stumbler", "work", json!({})), Outcome::Unavailable { .. }));
    // It stays held until somebody says so, and then it gets a new chance.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(bar.state("stumbler", ModuleState::Held), held);
    std::fs::remove_file(folder.join("fault.txt")).unwrap();
    assert!(matches!(bar.core(names::MODULE_ON, "stumbler"), Outcome::Ok { .. }));
    bar.ok("stumbler", "work", json!({ "ms": 0 }));
}

#[test]
fn core_lets_nobody_claim_an_id_twice() {
    let mut here = Here::new("claim");
    let first = here.scratch.install("counter");
    // A second folder with the same module in it.
    let copy = here.scratch.0.join("modules").join("counter-copy");
    std::fs::create_dir_all(&copy).unwrap();
    for f in ["module.json", "mantel-sample-counter.exe"] {
        std::fs::copy(first.join(f), copy.join(f)).unwrap();
    }
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    let held = bar.state("counter-copy", ModuleState::Held);
    assert!(held.why.unwrap().contains("so its folder has to be called counter"));
    let Outcome::Failed { .. } = bar.core(names::MODULE_ON, "counter-copy") else { panic!("the copy runs") };

    // A second program that says it is the counter.
    let role = Role::Module { module: "counter".into(), token: Token::from_text("guessed") };
    let refused = Connection::open(connect(&here.pipe, LONG).unwrap().ends().unwrap(), &Hello::new("Counter", "0.1.0", role), Arc::new(()), LONG);
    assert!(matches!(refused, Err(OpenError::Refused(r)) if r.code == code::TOKEN));
    bar.ok("counter", "add", json!({}));

    let log = here.log();
    assert!(log.contains("refused an unknown module"), "{log}");
}

/// Speaks for itself, line by line, and stops reading when it wants to.
#[test]
fn core_does_not_wait_for_a_slow_listener() {
    let mut here = Here::new("slow");
    counter_with_text(&here.scratch);
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    bar.conn.subscribe("counter/items");

    let ends = connect(&here.pipe, LONG).unwrap().ends().unwrap();
    let (mut lines, mut to) = (LineReader::new(ends.read), ends.write);
    write_line(&mut to, &serde_json::to_string(&Message::Hello(Hello::new("Slow", "1", Role::Bar))).unwrap()).unwrap();
    write_line(&mut to, r#"{"kind":"subscribe","topic":"core/settings.counter"}"#).unwrap();
    write_line(&mut to, r#"{"kind":"subscribe","topic":"counter/items"}"#).unwrap();
    let mut next = || Message::decode(&lines.next_line().unwrap().unwrap()).unwrap();
    assert!(matches!(next(), Message::Hello(_)));
    assert!(matches!(next(), Message::Snapshot { .. }));
    assert!(matches!(next(), Message::Snapshot { .. }));

    // From here on it reads nothing. The settings are so large that its pipe is full after the first.
    const LAST: u64 = 60;
    let start = Instant::now();
    for n in 1..=LAST {
        let text = format!("{n} {}", "x".repeat(100_000));
        bar.ok(names::CORE, names::SETTINGS_SET, json!({ "module": "counter", "key": "text", "value": text }));
        bar.ok("counter", "add", json!({}));
    }
    bar.wait("counter/items", "the last number", |v| number(v) == Some(LAST));
    eprintln!("{} calls beside a listener that does not read took {:?}", 2 * LAST, start.elapsed());

    // When it reads again it does not get all of it, and still ends up with how things are.
    let mut topics: HashMap<String, Value> = HashMap::new();
    let mut got = 0;
    let done = |t: &HashMap<String, Value>| {
        let text = t.get("core/settings.counter").and_then(|v| v["text"].as_str()).unwrap_or_default();
        text.starts_with(&format!("{LAST} ")) && t.get("counter/items").and_then(number) == Some(LAST)
    };
    while !done(&topics) {
        got += 1;
        match next() {
            Message::Snapshot { topic, data, .. } => drop(topics.insert(topic, data)),
            Message::Change { topic, data, .. } => events::apply(topics.entry(topic).or_default(), &data),
            other => panic!("{other:?}"),
        }
    }
    eprintln!("it got {got} lines for {} changes", 2 * LAST);
    assert!(got < LAST, "{got}");
}

#[test]
fn core_keeps_settings_when_killed_while_writing() {
    let (home, pipe) = (Scratch::new("writing"), PipeName::for_test("writing"));
    // The module does not have to run: the settings are Core's.
    counter_with_text(&home);
    std::fs::write(home.0.join("core.json"), r#"{"counter":{"off":true}}"#).unwrap();
    let file = home.0.join("settings").join("counter.json");

    let text = |n: u64| format!("{n} {}", "x".repeat(300_000));
    let mut last = 0u64;
    for round in 0..8u64 {
        let (core, bar) = core_elsewhere(&home, &pipe);
        let topic = names::settings_topic("counter");
        bar.conn.subscribe(&topic);
        // What was answered before the kill is there; what was on its way may be.
        let now = bar.wait(&topic, "settings", |_| true);
        let now = now["text"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap_or(0);
        assert!(now == last || now == last + 1, "round {round}: {now} after {last}");
        last = now;
        let killer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150 + round * 13));
            core.kill();
        });
        while let Outcome::Ok { .. } = bar.ask(names::CORE, names::SETTINGS_SET, json!({ "module": "counter", "key": "text", "value": text(last + 1) })) {
            last += 1;
        }
        killer.join().unwrap();
        let there: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).expect("half a file");
        assert_eq!(there["text"].as_str().unwrap().len(), text(there["text"].as_str().unwrap().split(' ').next().unwrap().parse().unwrap()).len());
    }
    assert!(last > 8, "too few writes to have been killed in one: {last}");
    assert!(!home.0.join("settings").join("counter.broken.json").exists());
}

/// So large that nearly every kill comes in the middle of a write.
fn large(n: u64) -> Vec<u8> {
    n.to_le_bytes().repeat(1024 * 1024)
}

#[test]
fn core_writes_whole_files_even_when_killed() {
    let (home, pipe) = (Scratch::new("whole"), PipeName::for_test("whole"));
    let file = home.0.join("large");
    let mut halves = 0;
    for round in 0..10 {
        let _ = std::fs::remove_file(&file);
        let writer = Other::start("writer", &home, &pipe);
        eventually("a first file", || file.exists());
        std::thread::sleep(Duration::from_millis(40 + round * 7));
        writer.kill();
        let there = std::fs::read(&file).unwrap();
        let n = u64::from_le_bytes(there[..8].try_into().unwrap());
        assert!(there == large(n), "round {round}: half a file");
        halves += u32::from(home.0.join("large.new").exists());
    }
    assert!(halves > 0, "no kill came in the middle of a write, so this has shown nothing");
}

#[test]
fn core_does_not_wake_up_when_idle() {
    let (home, pipe) = (Scratch::new("idle"), PipeName::for_test("idle"));
    home.install("counter");
    let (core, bar) = core_elsewhere(&home, &pipe);
    bar.state("counter", ModuleState::On);
    // As with a real bar: it listens, and an island can be seen.
    bar.conn.subscribe("counter/items");
    bar.conn.visible(vec![ItemRef { module: "counter".into(), item: "island".into() }]);
    bar.ok("counter", "add", json!({}));
    let module = Process::of_counter(&bar);
    let both = [HANDLE(core.0.as_raw_handle()), HANDLE(module.0.as_raw_handle())];
    // Windows itself lets threads of a new process end after a while. Anything of ours that repeats would show in every one of these looks.
    let mut looks = Vec::new();
    for _ in 0..8 {
        let before = both.map(cycles);
        std::thread::sleep(Duration::from_millis(2500));
        let after = both.map(cycles);
        looks.push([after[0] - before[0], after[1] - before[1]]);
        if looks.last() == Some(&[0, 0]) {
            return;
        }
    }
    panic!("processor cycles of Core and the module while nothing happens: {looks:?}");
}

#[test]
fn core_passes_calls_on() {
    let mut here = Here::new("calls");
    here.scratch.install("counter");
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    // Checked before the module sees it.
    assert!(matches!(bar.ask("counter", "count", json!({ "times": 0 })), Outcome::Failed { code, .. } if code == code::BAD_INPUT));
    assert!(matches!(bar.ask("counter", "dance", json!({})), Outcome::Failed { code, .. } if code == code::UNKNOWN_COMMAND));
    assert!(matches!(bar.ask("nobody", "add", json!({})), Outcome::Unavailable { .. }));
    bar.ok("core", "settings.set", json!({ "module": "counter", "key": "step", "value": 5 }));
    // The module hears of the setting on its own way, so this may take a moment.
    eventually("a step of 5", || {
        let before = bar.ok("counter", "add", json!({})).as_u64().unwrap();
        bar.ok("counter", "add", json!({})).as_u64().unwrap() == before + 5
    });
    assert!(matches!(bar.ask("counter", "reset", json!({})), Outcome::Denied { .. }));
    let confirmed = bar.conn.call(Call::new("counter", "reset", json!({})).confirmed()).wait_for(LONG);
    assert_eq!(confirmed, Some(Outcome::ok(Value::Null)));

    // Progress and cancel go through, and another call is answered meanwhile.
    let slow = bar.conn.call(Call::new("counter", "count", json!({ "times": 1000, "pause_ms": 50 })));
    let Some(Update::Progress(p)) = slow.next() else { panic!("no progress") };
    assert_eq!(p.id, slow.id);
    // Whoever wants to end Core can ask what would be cut off.
    let on = mantel_hub::client::going_on(&here.pipe).unwrap();
    assert!(on.iter().any(|(name, a)| name == "Counter" && a.label == "Counting"), "{on:?}");
    bar.ok("counter", "add", json!({}));
    slow.cancel();
    assert_eq!(slow.wait_for(LONG), Some(Outcome::Cancelled));

    // Off in the middle: nobody knows how far it came.
    let slow = bar.conn.call(Call::new("counter", "count", json!({ "times": 1000, "pause_ms": 50 })));
    let Some(Update::Progress(_)) = slow.next() else { panic!("no progress") };
    let module = Process::of_counter(&bar);
    assert_eq!(bar.core(names::MODULE_OFF, "counter"), Outcome::ok(Value::Null));
    assert!(module.ends_within(Duration::ZERO), "off is said only once the process has ended");
    assert!(matches!(slow.wait_for(LONG), Some(Outcome::Uncertain { .. })));
    assert!(matches!(bar.ask("counter", "add", json!({})), Outcome::Unavailable { .. }));

    let log = here.log();
    assert!(log.contains("counter/reset from bar: denied, not confirmed") && log.contains("counter/reset from bar: done"), "{log}");
    assert!(!log.contains("dance") && !log.contains("nobody"), "{log}");
}

#[test]
fn core_says_what_is_visible_and_who_listens() {
    let mut here = Here::new("visible");
    here.scratch.install("counter");
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    bar.conn.subscribe("counter/items");
    bar.wait("counter/items", "an island", |v| v["island"].is_object());
    // The panel has a chart that grows only while it is seen.
    let chart = |v: &Value| v["panel"]["parts"].as_array().and_then(|p| p.iter().find(|p| p["part"] == "chart")).map_or(0, |c| c["points"].as_array().unwrap().len());
    let panel = || vec![ItemRef { module: "counter".into(), item: "panel".into() }];
    bar.conn.visible(panel());
    bar.wait("counter/items", "a chart", |v| chart(v) >= 2);
    // A second bar sees it too, and then the first one no longer.
    let second = Bar::new(&here.pipe);
    second.conn.visible(panel());
    second.ok("counter", "add", json!({}));
    bar.conn.visible(Vec::new());
    let now = chart(&bar.wait("counter/items", "items", |_| true));
    bar.wait("counter/items", "a longer chart", |v| chart(v) > now);
    // Nobody any more, because the second has left.
    second.conn.close();
    std::thread::sleep(Duration::from_millis(500));
    let now = chart(&bar.wait("counter/items", "items", |_| true));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(chart(&bar.wait("counter/items", "items", |_| true)), now);
    // Off: what it showed is gone, the topic is not.
    assert!(matches!(bar.core(names::MODULE_OFF, "counter"), Outcome::Ok { .. }));
    bar.wait("counter/items", "nothing", |v| *v == json!({}));
    assert!(matches!(bar.core(names::MODULE_ON, "counter"), Outcome::Ok { .. }));
    bar.wait("counter/items", "an island again", |v| v["island"].is_object());
}

#[test]
fn core_passes_on_how_the_bar_looks_until_it_leaves() {
    let mut here = Here::new("look");
    let bar = here.begin();
    // The same reader, but not as a bar.
    let seen = Arc::new(Seen::default());
    let ends = connect(&here.pipe, LONG).unwrap().ends().unwrap();
    let other = Bar { conn: Connection::open(ends, &Hello::new("Tool", "0.0.1", Role::Tool), seen.clone(), LONG).unwrap(), seen };
    other.conn.subscribe(names::LOOK);
    other.wait(names::LOOK, "empty", |v| *v == json!({}));

    let look = json!({ "theme": "dark", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true });
    assert!(matches!(other.ask(names::CORE, names::LOOK_SET, look.clone()), Outcome::Denied { .. }));
    assert!(matches!(bar.ask(names::CORE, names::LOOK_SET, json!({ "theme": "dark" })), Outcome::Failed { code, .. } if code == code::BAD_INPUT));
    bar.ok(names::CORE, names::LOOK_SET, look.clone());
    other.wait(names::LOOK, "dark", |v| *v == look);
    bar.conn.close();
    other.wait(names::LOOK, "empty again", |v| *v == json!({}));
}

#[test]
fn core_slows_a_flood_down() {
    let mut here = Here::new("flood");
    here.scratch.install("counter");
    here.scratch.stumbler("flood");
    let bar = here.begin();
    bar.state("stumbler", ModuleState::On);
    bar.state("counter", ModuleState::On);
    bar.conn.subscribe("stumbler/items");
    std::thread::sleep(Duration::from_secs(3));
    let (first, _) = revision(&here.pipe, "stumbler/items");
    std::thread::sleep(Duration::from_secs(3));
    let (second, _) = revision(&here.pipe, "stumbler/items");
    // At most a hundred in each second begun.
    assert!(second > first && second - first <= 500, "{first} to {second}");
    bar.ok("counter", "add", json!({}));
    assert!(here.log().contains("stumbler: changes its topics too often"));
    assert!(matches!(bar.core(names::MODULE_OFF, "stumbler"), Outcome::Ok { .. }));
}

/// The revision of a topic now.
fn revision(pipe: &PipeName, topic: &str) -> (u64, Value) {
    struct One(Mutex<std::sync::mpsc::Sender<(u64, Value)>>);
    impl Handler for One {
        fn changed(&self, _: &Connection, _: &str, revision: u64, data: &Arc<Value>) {
            let _ = self.0.lock().unwrap().send((revision, (**data).clone()));
        }
    }
    let (tell, told) = std::sync::mpsc::channel();
    let conn = Connection::open(connect(pipe, LONG).unwrap().ends().unwrap(), &Hello::new("Look", "1", Role::Tool), Arc::new(One(Mutex::new(tell))), LONG).unwrap();
    conn.subscribe(topic);
    let got = told.recv_timeout(LONG).unwrap();
    conn.close();
    got
}

#[test]
fn core_ends_who_does_not_end_himself() {
    let mut here = Here::new("ends");
    let folder = here.scratch.stumbler("stays");
    let bar = here.begin();
    bar.state("stumbler", ModuleState::On);
    let start = Instant::now();
    assert!(matches!(bar.core(names::MODULE_OFF, "stumbler"), Outcome::Ok { .. }));
    let took = start.elapsed();
    assert!(took >= Duration::from_secs(5) && took < Duration::from_secs(10), "{took:?}");
    std::fs::remove_file(folder.join("mantel-sample-stumbler.exe")).unwrap();
}

#[test]
fn core_remembers_what_is_off_and_whose_data_is_newer() {
    let mut here = Here::new("remembers");
    let folder = here.scratch.install("counter");
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    bar.ok("counter", "add", json!({}));
    bar.core(names::MODULE_OFF, "counter");
    here.end();
    let bar = here.begin();
    bar.state("counter", ModuleState::Off);
    // A newer one writes, then the older one comes back.
    let manifest = std::fs::read_to_string(folder.join("module.json")).unwrap();
    std::fs::write(folder.join("module.json"), manifest.replace("\"data_version\": 1", "\"data_version\": 3")).unwrap();
    assert!(matches!(bar.core(names::MODULE_ON, "counter"), Outcome::Ok { .. }));
    assert_eq!(bar.ok("counter", "add", json!({})), json!(2));
    bar.core(names::MODULE_OFF, "counter");
    std::fs::write(folder.join("module.json"), manifest).unwrap();
    let Outcome::Failed { message, .. } = bar.core(names::MODULE_ON, "counter") else { panic!("it runs on newer data") };
    assert!(message.contains("version 3, and this one reads 1"), "{message}");
    bar.state("counter", ModuleState::Held);
}

/// What a fast one has said before its end is still in the pipe then, and is read slowly.
#[test]
fn core_forgets_a_flood_that_has_ended() {
    let mut here = Here::new("after");
    here.scratch.stumbler("flood");
    let bar = here.begin();
    bar.state("stumbler", ModuleState::On);
    bar.conn.subscribe("stumbler/items");
    // Until the pipe is full.
    std::thread::sleep(Duration::from_secs(4));
    assert!(matches!(bar.core(names::MODULE_OFF, "stumbler"), Outcome::Ok { .. }));
    let (first, now) = revision(&here.pipe, "stumbler/items");
    assert_eq!(now, json!({}), "it is off and still shows something");
    let got = bar.ask("stumbler", "work", json!({}));
    assert!(matches!(got, Outcome::Unavailable { .. }), "{got:?}");
    // And nothing old comes after that.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(revision(&here.pipe, "stumbler/items"), (first, json!({})));
}

#[test]
fn core_refuses_settings_that_do_not_fit_together() {
    let mut here = Here::new("fit");
    counter_with_text(&here.scratch);
    let bar = here.begin();
    let topic = names::settings_topic("counter");
    bar.conn.subscribe(&topic);
    let set = |key: &str, value: Value| bar.ask(names::CORE, names::SETTINGS_SET, json!({ "module": "counter", "key": key, "value": value }));
    let got = set("text", json!("x".repeat(1_046_000)));
    assert!(matches!(&got, Outcome::Failed { code, .. } if code == code::BAD_INPUT), "{got:?}");
    // The others still arrive, and nothing of it is on the disk.
    assert_eq!(set("step", json!(7)), Outcome::ok(Value::Null));
    bar.wait(&topic, "a step of 7", |v| v["step"] == 7 && v["text"] == "");
    let file = std::fs::read_to_string(here.scratch.0.join("settings").join("counter.json")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&file).unwrap(), json!({ "step": 7 }));
}

#[test]
fn core_reads_the_manifest_again_after_a_crash() {
    let mut here = Here::new("again");
    let file = here.scratch.install("counter").join("module.json");
    let bar = here.begin();
    bar.state("counter", ModuleState::On);
    let first = Process::of_counter(&bar);
    // A newer one is put in its place while it runs.
    let manifest = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, manifest.replace("\"version\": \"0.1.0\"", "\"version\": \"0.2.0\"").replace("\"data_version\": 1", "\"data_version\": 3")).unwrap();
    bar.ok(names::CORE, names::MODULES_SCAN, json!({}));
    assert_eq!(bar.state("counter", ModuleState::On).version, "0.1.0", "the old one still runs");
    first.kill();
    eventually("the counter again", || matches!(bar.ask("counter", "process", json!({})), Outcome::Ok { .. }));
    assert_eq!(here.log().matches("counter: on").count(), 2);
    assert_eq!(remembered(&here)["counter"]["data_version"], 3);
    assert_eq!(bar.state("counter", ModuleState::On).version, "0.2.0");
}

fn remembered(here: &Here) -> Value {
    serde_json::from_slice(&std::fs::read(here.scratch.0.join("core.json")).unwrap()).unwrap()
}

#[test]
fn core_says_when_it_cannot_remember() {
    let mut here = Here::new("forgets");
    here.scratch.install("counter");
    // A folder where the new file should be: it cannot be written.
    let block = here.scratch.0.join("core.json.new");
    std::fs::create_dir(&block).unwrap();
    let bar = here.begin();
    bar.state("counter", ModuleState::Held);
    // Still not without a word about its data.
    assert!(matches!(bar.core(names::MODULE_ON, "counter"), Outcome::Failed { .. }));
    std::fs::remove_dir(&block).unwrap();
    assert!(matches!(bar.core(names::MODULE_ON, "counter"), Outcome::Ok { .. }));
    assert_eq!(remembered(&here)["counter"]["data_version"], 1);

    std::fs::create_dir(&block).unwrap();
    let got = bar.core(names::MODULE_OFF, "counter");
    assert!(matches!(&got, Outcome::Failed { code, .. } if code == "disk"), "{got:?}");
    // It is off all the same, and asking once more writes it.
    bar.state("counter", ModuleState::Off);
    std::fs::remove_dir(&block).unwrap();
    assert_eq!(bar.core(names::MODULE_OFF, "counter"), Outcome::ok(Value::Null));
    here.end();
    let bar = here.begin();
    bar.state("counter", ModuleState::Off);
}

// --- shortcuts ---

#[derive(Default)]
struct Board {
    /// Number 0 is another program.
    has: HashMap<String, u32>,
    pressed: Option<Pressed>,
    forward: Option<u32>,
}

/// A keyboard that only this test has.
#[derive(Clone, Default)]
struct Made(Arc<Mutex<Board>>);

impl Made {
    fn press(&self, keys: &str) -> bool {
        let board = self.0.lock().unwrap();
        let number = board.has.get(keys).copied().filter(|n| *n != 0);
        number.map(|n| board.pressed.as_ref().unwrap()(n)).is_some()
    }
}

impl Keyboard for Made {
    fn listen(&mut self, pressed: Pressed) -> std::io::Result<()> {
        self.0.lock().unwrap().pressed = Some(pressed);
        Ok(())
    }
    fn take(&mut self, number: u32, keys: &Keys) -> bool {
        let has = &mut self.0.lock().unwrap().has;
        let free = !has.contains_key(&keys.to_string());
        if free {
            has.insert(keys.to_string(), number);
        }
        free
    }
    fn give_back(&mut self, number: u32) {
        self.0.lock().unwrap().has.retain(|_, n| *n != number);
    }
    fn let_forward(&self, process: u32) {
        self.0.lock().unwrap().forward = Some(process);
    }
}

fn counter_with_shortcut(home: &Scratch, keys: &str) {
    let file = home.install("counter").join("module.json");
    let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    m["shortcuts"] = json!([
        { "id": "add", "title": "Count", "command": "add", "keys": keys },
        { "id": "slow", "title": "Count slowly", "command": "count", "input": { "times": 1000, "pause_ms": 1000 }, "keys": "Ctrl+Alt+L" }
    ]);
    std::fs::write(file, m.to_string()).unwrap();
}

fn shortcut(bar: &Bar, state: ShortcutState, keys: &str) {
    let good = |v: &Value| {
        let all: names::Shortcuts = serde_json::from_value(v.clone()).unwrap();
        all.get("counter").is_some_and(|m| m["add"].state == state && m["add"].keys.as_deref().unwrap_or("") == keys)
    };
    bar.wait(names::SHORTCUTS, &format!("{state:?} with {keys}"), good);
}

#[test]
fn shortcut_calls_its_command_while_the_module_is_on() {
    let mut here = Here::new("shortcut");
    counter_with_shortcut(&here.scratch, "Ctrl+Shift+K");
    let board = Made::default();
    let bar = here.begin_with(&board);
    bar.conn.subscribe("counter/items");
    bar.state("counter", ModuleState::On);
    shortcut(&bar, ShortcutState::On, "Ctrl+Shift+K");
    let before = number(&bar.wait("counter/items", "a number", |v| number(v).is_some())).unwrap();
    assert!(board.press("Ctrl+Shift+K"));
    bar.wait("counter/items", "one more", |v| number(v) == Some(before + 1));
    let process = bar.ok("counter", "process", json!({})).as_u64();
    assert_eq!(process, board.0.lock().unwrap().forward.map(u64::from), "it may come to the front");

    // Or the bar has heard the keys, because its hook comes first.
    let input = json!({ "module": "counter", "shortcut": "add" });
    assert_eq!(bar.ask(names::CORE, names::SHORTCUT_PRESS, input.clone()), Outcome::ok(Value::Null));
    bar.wait("counter/items", "one more", |v| number(v) == Some(before + 2));

    // It is lost with its module, and the bar hears of it because nobody else could say so.
    assert!(board.press("Ctrl+Alt+L"));
    assert!(matches!(bar.core(names::MODULE_OFF, "counter"), Outcome::Ok { .. }));
    let ended = bar.wait(names::SHORTCUT_ENDED, "told", |_| true);
    assert_eq!((&ended["module"], &ended["title"]), (&json!("counter"), &json!("Count slowly")));
    shortcut(&bar, ShortcutState::Off, "Ctrl+Shift+K");
    assert!(!board.press("Ctrl+Shift+K"), "the keys are given back");
    assert!(matches!(bar.ask(names::CORE, names::SHORTCUT_PRESS, input), Outcome::Failed { code, .. } if code == "no_shortcut"));
    assert!(matches!(bar.core(names::MODULE_ON, "counter"), Outcome::Ok { .. }));
    shortcut(&bar, ShortcutState::On, "Ctrl+Shift+K");
}

#[test]
fn shortcut_is_changed_by_a_command_and_kept() {
    let mut here = Here::new("shortcut-set");
    counter_with_shortcut(&here.scratch, "Ctrl+Shift+K");
    let board = Made::default();
    board.0.lock().unwrap().has.insert("Ctrl+Shift+K".into(), 0);
    let bar = here.begin_with(&board);
    shortcut(&bar, ShortcutState::Taken, "Ctrl+Shift+K");
    assert!(!board.press("Ctrl+Shift+K"), "the other program keeps them");
    let set = |bar: &Bar, keys: Value| bar.ask(names::CORE, names::SHORTCUT_SET, json!({ "module": "counter", "shortcut": "add", "keys": keys }));
    assert!(matches!(set(&bar, json!("Win+K")), Outcome::Failed { code, .. } if code == "bad_input"));
    assert!(matches!(bar.ask(names::CORE, names::SHORTCUT_SET, json!({ "module": "counter", "shortcut": "nothing" })), Outcome::Failed { code, .. } if code == "no_shortcut"));
    assert_eq!(set(&bar, json!("Ctrl+Alt+K")), Outcome::ok(Value::Null));
    shortcut(&bar, ShortcutState::On, "Ctrl+Alt+K");
    drop(bar);
    here.end();
    assert_eq!(board.0.lock().unwrap().has.len(), 1, "only the other program is left");

    let bar = here.begin_with(&board);
    shortcut(&bar, ShortcutState::On, "Ctrl+Alt+K");
    assert_eq!(set(&bar, Value::Null), Outcome::ok(Value::Null));
    shortcut(&bar, ShortcutState::Taken, "Ctrl+Shift+K");
    board.0.lock().unwrap().has.remove("Ctrl+Shift+K");
    bar.ok(names::CORE, names::SHORTCUTS_RETRY, Value::Null);
    shortcut(&bar, ShortcutState::On, "Ctrl+Shift+K");
}
