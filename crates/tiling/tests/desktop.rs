//! With real windows of another program, on a desktop that nobody sees.
mod lab;
use lab::*;
use mantel_protocol::message::ItemRef;
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::*;
use mantel_tiling::geom::{rect, Rect};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
fn hidden_on_and_off() {
    if !hidden("hidden_on_and_off") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("on");
    let (a, b) = (p.window("plain", 60, 90, 700, 500), p.window("large", 500, 100, 800, 600));
    let small = p.window("plain", 200, 200, 640, 480);
    let c = p.window("broad", 1400, 120, 1200, 700);
    small.show(SW_MINIMIZE);
    let others = ["fixed", "tool", "top"].map(|k| p.window(k, 300, 300, 400, 300));
    let was = [a, c, others[0], others[1], others[2]].map(Win::outer);
    let normal = |w: Win| {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // SAFETY: the structure knows its size.
        unsafe { GetWindowPlacement(w.h(), &mut p) }.unwrap();
        p.rcNormalPosition
    };
    let (normals, there) = ([b, small].map(normal), normal(c));
    println!("corners: {:?}; borders: {:?} in {:?}", a.round(), a.seen(), a.outer());

    l.on(true);
    l.columns("on", &l.order());
    assert_eq!(l.order().len(), 3);
    assert!(c.seen().w >= 1080, "it says that it needs that: {:?}", c.seen());
    assert!(!b.large() && small.small());
    assert_eq!(others.map(Win::outer)[..], was[2..], "those are none of ours");
    small.show(SW_SHOWNOACTIVATE);
    wait("the fourth", || l.order().len() == 4);
    l.columns("four", &l.order());
    small.show(SW_MINIMIZE);
    wait("three again", || l.order().len() == 3);
    l.columns("three", &l.order());

    // The person makes one large. It stays so, and knows where it was.
    c.show(SW_MAXIMIZE);
    std::thread::sleep(Duration::from_millis(300));

    l.on(false);
    wait("where it goes when it is not large", || normal(c) == there);
    assert!(c.large());
    c.show(SW_SHOWNOACTIVATE);
    wait("all back", || [a, c].map(Win::outer)[..] == was[..2] && b.large());
    assert!(small.small());
    wait("where they go when they are not large or small", || [b, small].map(normal) == normals);
    small.show(SW_SHOWNOACTIVATE);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!([a, c].map(Win::outer)[..], was[..2], "off is off");
}

#[test]
fn hidden_windows_come_and_go() {
    if !hidden("hidden_windows_come_and_go") {
        return;
    }
    let (mut p, mut q) = (Program::start(), Program::start());
    let l = Lab::new("come");
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    l.on(true);
    l.columns("two", &[a, b]);
    let c = q.window("secret", 1500, 100, 1000, 500);
    wait("the third", || l.order().len() == 3);
    l.columns("one that needs more than it says", &[a, b, c]);
    assert!(c.seen().w >= 980);
    // Swapped by hand, over another one.
    l.pointer.go(b.seen().centre());
    let r = a.outer();
    a.drag(rect(r.x + 700, r.y + 60, r.w, r.h));
    l.columns("swapped", &[b, a, c]);
    // The edge between the first two.
    let (r, s, w) = (b.outer(), b.seen(), a.seen().w);
    l.pointer.go((s.right() + 90, 400));
    b.drag(Rect { w: r.w + 90, ..r });
    wait("both sides", || b.seen().w == s.w + 90 && a.seen().w == w - 90);
    l.columns("another size", &[b, a, c]);
    // Put elsewhere by itself.
    // SAFETY: no pointers.
    unsafe { SetWindowPos(a.h(), None, 10, 10, 500, 400, SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
    l.columns("back in its place", &[b, a, c]);
    // The person makes it large, and it stays so.
    a.show(SW_MAXIMIZE);
    std::thread::sleep(Duration::from_millis(900));
    assert!(a.large());
    a.show(SW_SHOWNOACTIVATE);
    l.columns("not large any more", &[b, a, c]);
    // One that hangs holds nobody up. The desk itself checks how long each change takes.
    a.hang(2500);
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    b.close();
    wait("the others", || c.seen().right() == l.screen.work.right() - (8.0 * l.screen.scale).round() as i32 && !b.there());
    println!("without the one that hangs: {} ms", t.elapsed().as_millis());
    l.columns("and it comes after", &[a, c]);
    // Its program is ended.
    q.kill();
    l.columns("alone", &[a]);
    // A program over the whole screen: nothing moves behind it.
    let s = l.screen.area;
    let game = p.window("game", s.x, s.y, s.w, s.h);
    let d = p.window("plain", 100, 100, 700, 500);
    let was = d.outer();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!((d.outer(), game.outer()), (was, s));
    game.close();
    l.columns("after the game", &[a, d]);
}

#[test]
fn hidden_a_busy_window_is_waited_for() {
    if !hidden("hidden_a_busy_window_is_waited_for") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("busy");
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    l.on(true);
    l.columns("two", &[a, b]);
    // Its left edge stays, so it looks as if it only did not want to be smaller.
    a.hang(2500);
    std::thread::sleep(Duration::from_millis(50));
    let c = p.window("plain", 1500, 100, 700, 500);
    std::thread::sleep(Duration::from_millis(3000));
    l.columns("three", &[a, b, c]);
    assert!((a.seen().w - c.seen().w).abs() <= 1, "{:?} {:?}", a.seen(), c.seen());
}

/// In the place of Core: it listens, starts the program, and hears its topics.
struct Core {
    child: Child,
    conn: Connection,
    state: Arc<Mutex<Value>>,
    _listener: Listener,
}
struct Ears(Arc<Mutex<Value>>);
impl Handler for Ears {
    fn started(&self, conn: &Connection) {
        conn.subscribe("tiling/state");
    }
    fn changed(&self, _: &Connection, _: &str, _: u64, data: &Arc<Value>) {
        *self.0.lock().unwrap() = Value::clone(data);
    }
    fn call(&self, _: &Connection, _: Call, reply: Reply) {
        reply.finish(Outcome::ok(Value::Null));
    }
    /// The module wants its settings.
    fn subscribe(&self, conn: &Connection, topic: &str) {
        let hub = Hub::new();
        hub.set(topic, json!({ "gap": "8", "layout": "columns", "float": "" })).unwrap();
        hub.subscribe(topic, conn);
        // It lives as long as the test.
        std::mem::forget(hub);
    }
    fn unsubscribe(&self, _: &Connection, _: &str) {}
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, _: &Connection, _: message::Stop) {}
    fn ended(&self, _: &Connection, _: Ended) {}
}
impl Core {
    fn start(data: &std::path::Path) -> Core {
        std::fs::create_dir_all(data).unwrap();
        let pipe = PipeName::for_test("tiling");
        let state = Arc::<Mutex<Value>>::default();
        let ears = Arc::new(Ears(state.clone()));
        let mut listener = Listener::bind(&pipe).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mantel-tiling")).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let launch = Launch { module: "tiling".into(), token: Token::from_text("made-up"), pipe: pipe.as_str().into(), data: data.to_string_lossy().into_owned() };
        launch.write(child.stdin.take().unwrap()).unwrap();
        let ends = listener.accept().unwrap().ends().unwrap();
        let conn = Connection::accept(ends, &Hello::new("Core", "0.1.0", Role::Core), Duration::from_secs(5), |_| Ok(ears)).unwrap_or_else(|_| panic!("it says hello"));
        Core { child, conn, state, _listener: listener }
    }
    fn call(&self, command: &str, input: Value) -> Value {
        json!(self.conn.call(Call::new("tiling", command, input)).wait_for(Duration::from_secs(10)))
    }
    fn windows(&self, screen: &str) -> Vec<Win> {
        self.state.lock().unwrap()["screens"][screen]["windows"].as_array().into_iter().flatten().map(|v| Win(v.as_i64().unwrap() as isize)).collect()
    }
    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

#[test]
fn hidden_a_crash_loses_nothing() {
    if !hidden("hidden_a_crash_loses_nothing") {
        return;
    }
    let (mut p, data, s) = (Program::start(), folder("crash"), main_screen());
    let all = [100, 900, 1700].map(|x| p.window("plain", x, 100, 700, 500));
    let was = all.map(Win::outer);
    let core = Core::start(&data);
    assert_eq!(core.call("toggle", json!({ "screen": s.name }))["status"], "ok");
    wait("three", || core.windows(&s.name).len() == 3);
    wait("their places", || all[0].seen().x == s.work.x + (8.0 * s.scale).round() as i32 && all[0].seen().h > 900);
    // Another module places windows itself.
    let id = core.call("hold", json!({ "seconds": 20 }))["value"]["id"].clone();
    let placed = all[0].outer();
    // SAFETY: no pointers.
    unsafe { SetWindowPos(all[0].h(), None, 50, 60, 600, 400, SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(all[0].outer(), rect(50, 60, 600, 400), "held still");
    assert_eq!(core.call("release", json!({ "id": id }))["status"], "ok");
    wait("back in its place", || all[0].outer() == placed);
    let there = all.map(Win::outer);
    core.kill();
    std::thread::sleep(Duration::from_millis(300));
    assert!(all.iter().all(|w| w.there()) && all.map(Win::outer) == there, "they are ordinary windows, where they were");
    let core = Core::start(&data);
    wait("it goes on", || core.windows(&s.name).len() == 3);
    assert_eq!(all.map(Win::outer), there);
    assert_eq!(core.call("toggle", json!({ "screen": s.name }))["value"]["on"], false);
    wait("where they were at the very first", || all.map(Win::outer) == was);
    core.kill();
    std::fs::remove_dir_all(&data).unwrap();
}
