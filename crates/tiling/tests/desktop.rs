//! With real windows of another program, on a desktop that nobody sees.
mod lab;
use lab::*;
use mantel_protocol::message::ItemRef;
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::*;
use mantel_tiling::bubble::ABOVE;
use mantel_tiling::geom::{rect, Rect, Way};
use mantel_tiling::layout::Layout;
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
    l.joining();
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
fn hidden_new_windows_join_and_float_once_they_are_let_go_of_for_that() {
    if !hidden("hidden_new_windows_join_and_float_once_they_are_let_go_of_for_that") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::today("join");
    l.ask(|d| d.dress(Some(look(true))));
    let (work, gap) = (l.screen.work, (8.0 * l.screen.scale).round() as i32);
    // Large enough on every screen not to be one of the small ones, which float.
    let mut open = |x: i32| p.window("plain", x, 100, 1000, 760);
    let a = open(100);
    l.on(true);
    l.columns("the first one has the screen", &[a]);
    assert!(seen(ABOVE).is_empty(), "it was there already");
    let b = open(300);
    wait("it glides there", || seen(ABOVE).iter().map(|w| w.outer()).eq([Rect { h: work.h - 1, ..work }]));
    wait("beside it", || a.seen().right() + gap == b.seen().x && b.seen().right() == work.right() - gap);
    let main = a.seen();
    assert!(main.w > b.seen().w);
    wait("the shape has gone", || seen(ABOVE).is_empty());
    let c = open(500);
    wait("under the second one", || c.seen().y == b.seen().bottom() + gap && c.seen().bottom() == work.bottom() - gap);
    assert_eq!((l.order(), a.seen(), l.floating()), (vec![a, b, c], main, vec![]));
    let key = l.screen.key.clone();
    l.ask(move |d| d.change(|e| e.set_layout(&key, Layout::Columns)));
    l.columns("three", &[a, b, c]);
    assert_eq!(bubble(), None);

    // Let go of at the bottom of the screen it floats, as large as it was opened.
    let own = rect(500, 100, 1000, 760);
    let out = (work.x + work.w / 2, work.bottom() - (48.0 * l.screen.scale) as i32);
    c.hold();
    l.pointer.go(out);
    c.put(Rect { x: out.0 - 200, y: out.1 - 10, ..c.outer() });
    wait("where it will float", || l.scene().and_then(|s| s.on[0].out).is_some_and(|o| o.hot));
    let all = [a, b, c].map(|w| l.spot(w));
    let pill = l.scene().unwrap().on[0].out.unwrap().place;
    wait("the place for that", || matches!(seen(ABOVE)[..], [w] if w.outer().covers(&pill) && !w.outer().covers(&work)));
    c.drop();
    l.columns("the other two", &[a, b]);
    wait("in the middle", || c.outer() == own.centred(&work));
    assert_eq!(([a, b, c].map(|w| Some(w.seen())), l.floating()), (all, vec![c]), "all are where they were shown");
    // And so does the next one of its program, where it was opened.
    let d = open(700);
    let there = d.outer();
    wait("it floats too", || l.floating().contains(&d));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!((d.outer(), l.order()), (there, vec![a, b]));
    d.close();
    wait("it is closed", || l.floating() == [c]);
    wait("nothing is shown any more", || bubble().is_none() && seen(ABOVE).is_empty());
    let was = [a, b].map(Win::outer);

    // Held over the left part of the second one, and over its middle.
    let at = |x: f32| (b.seen().x + (b.seen().w as f32 * x) as i32, b.seen().centre().1);
    let over = |p: (i32, i32)| rect(p.0 - 200, p.1 - 10, own.w, own.h);
    c.hold();
    l.pointer.go(at(0.1));
    c.put(over(at(0.1)));
    wait("the preview", || l.shown().is_some());
    wait("and its window", || bubble().is_some());
    let (ex, r, above) = bubble().unwrap();
    assert!(ex.contains(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED) && !ex.contains(WS_EX_TOPMOST), "{ex:?}");
    assert_eq!((above, r.x, r.y, r.w), (c, l.screen.work.x, l.screen.work.y, l.screen.work.w), "right below the one in hand");
    assert_eq!([a, b].map(Win::outer), was, "nothing moves yet");
    l.pointer.go(at(0.5));
    c.put(over(at(0.5)));
    wait("nothing would happen, and it shows where something would", || l.scene().is_some_and(|s| s.on[0].spots.is_empty() && !s.on[0].hints.is_empty()));
    assert!(bubble().is_some());
    l.pointer.go(at(0.1));
    c.put(over(at(0.1)));
    wait("the preview again", || l.shown().is_some());
    let said = l.shown().unwrap();
    c.drop();
    l.columns("between them", &[a, c, b]);
    assert_eq!((c.seen(), l.shown()), (said, None), "where the preview was");
    wait("it is gone", || bubble().is_none());
    // The person has arranged it, so the next one joins again.
    let d = open(700);
    l.columns("the next one", &[a, c, b, d]);
    d.close();
    l.columns("without it", &[a, c, b]);

    // With Shift it floats where it is dropped, as large as it is there.
    l.pointer.shift(true);
    l.pointer.go(at(0.5));
    let r = Rect { x: 500, y: 400, ..c.outer() };
    c.drag(r);
    l.columns("two again", &[a, b]);
    assert_eq!((c.outer(), l.floating()), (r, vec![c]));
    l.pointer.shift(false);
    // And from the bar.
    l.ask(move |d| d.change(|e| e.set_float(c.0, false)));
    wait("three", || l.order().len() == 3);
    let all = l.order();
    l.columns("arranged again", &all);
    // Somebody puts it elsewhere. It is not sent back even once.
    std::thread::sleep(Duration::from_millis(500));
    let r = rect(300, 350, 800, 600);
    c.put(r);
    l.columns("two at last", &[a, b]);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((c.outer(), l.floating()), (r, vec![c]));
    // The keys of Windows, from where the hook hands them over.
    l.ask(move |d| d.press(a.0, Way::Right, false));
    l.columns("changed places", &[b, a]);
    l.ask(move |d| d.press(a.0, Way::Up, false));
    wait("large", || a.large());
    l.ask(move |d| d.press(a.0, Way::Down, false));
    l.columns("not large", &[b, a]);
    l.ask(move |d| d.press(a.0, Way::Down, false));
    wait("small", || a.small());
    l.columns("alone", &[b]);
}

#[test]
fn hidden_windows_are_stacked_where_they_are_dropped() {
    if !hidden("hidden_windows_are_stacked_where_they_are_dropped") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("stack");
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    l.on(true);
    l.columns("two", &[a, b]);
    let c = p.window("plain", 600, 300, 800, 600);
    wait("it is known", || l.floating() == [c]);
    // Held over the upper, the lower and the right edge of the second one, and dropped there.
    let gap = (8.0 * l.screen.scale).round() as i32;
    let drop_at = |w: Win, at: &dyn Fn(Rect) -> (i32, i32)| {
        let (p, own) = (at(b.seen()), w.outer());
        let to = rect(p.0 - 200, p.1 - 10, own.w, own.h);
        w.hold();
        l.pointer.go(p);
        w.put(to);
        wait("the preview", || l.shown().is_some());
        wait("and its window", || bubble().is_some());
        let said = l.shown().unwrap();
        w.drop();
        wait("where the preview was", || w.seen() == said);
        said
    };
    let two = b.seen();
    let above = drop_at(c, &|r| (r.centre().0, r.y + 30));
    assert_eq!((above.x, above.y, above.w), (two.x, two.y, two.w));
    wait("the other one below it", || b.seen().y == above.bottom() + gap && b.seen().bottom() == two.bottom());
    assert_eq!(l.order(), [a, c, b]);
    let below = drop_at(c, &|r| (r.centre().0, r.bottom() - r.h / 8));
    assert_eq!((below.x, below.bottom()), (two.x, two.bottom()));
    wait("and above it", || b.seen().y == two.y && b.seen().bottom() == below.y - gap);
    // The edge between them, and the keys.
    let (r, s) = (b.outer(), b.seen());
    l.pointer.go((s.centre().0, s.bottom() + 80));
    b.drag(Rect { h: r.h + 80, ..r });
    wait("both sides", || b.seen().h == s.h + 80 && c.seen().y == below.y + 80);
    let was = [a, b, c].map(Win::seen);
    c.show(SW_MINIMIZE);
    l.columns("two again", &[a, b]);
    c.show(SW_SHOWNOACTIVATE);
    wait("as it was", || [a, b, c].map(Win::seen) == was);
    // One for the whole height at the edge of the screen.
    drop_at(c, &|_| (l.screen.work.right() - 5, 500));
    l.columns("three", &[a, b, c]);
}

#[test]
fn hidden_what_was_shown_is_what_happens() {
    if !hidden("hidden_what_was_shown_is_what_happens") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("shown");
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    l.on(true);
    l.columns("two", &[a, b]);
    // A tab pulled out of a window: it is in hand before anybody has looked at it.
    let left = |w: Win| (w.seen().x + 60, w.seen().y + 200);
    let over = |p: (i32, i32)| rect(p.0 - 200, p.1 - 10, 800, 600);
    l.pointer.go(left(b));
    l.pointer.button(true);
    let c = p.window("torn", 600, 300, 800, 600);
    // It goes on moving, as a hand does.
    let mut more = 0..;
    wait("it is followed", || {
        let r = over(left(b));
        c.put(Rect { x: r.x + more.next().unwrap(), ..r });
        l.shown().is_some()
    });
    std::thread::sleep(Duration::from_millis(100));
    let said = l.shown();
    // The button is up, and so is Shift, and the pointer flies on. We hear of the end only now.
    l.pointer.button(false);
    l.pointer.shift(true);
    l.pointer.go(left(a));
    c.drop();
    l.columns("between them", &[a, c, b]);
    assert_eq!(Some(c.seen()), said);
    // The other way round: held with Shift, no place is shown, and none is given.
    l.pointer.button(true);
    l.pointer.go(left(b));
    let there = over(left(b));
    c.hold();
    c.put(there);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(l.shown(), None);
    l.pointer.button(false);
    l.pointer.shift(false);
    l.ask(|d| d.shift(false));
    assert_eq!(l.shown(), None, "the button was up before");
    c.drop();
    l.columns("two again", &[a, b]);
    assert_eq!((c.outer(), l.floating()), (there, vec![c]));
}

#[test]
fn hidden_windows_change_places_between_screens() {
    if !hidden("hidden_windows_change_places_between_screens") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("across");
    let Some(far) = l.ask(|d| d.engine.screens().to_vec()).into_iter().find(|s| s.key != l.screen.key) else {
        return println!("there is only one screen");
    };
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    let c = p.window("plain", far.work.x + 100, far.work.y + 100, 700, 500);
    l.on(true);
    l.columns("two", &[a, b]);
    let key = far.key.clone();
    l.ask(move |d| d.change(|e| e.set_on(&key, true)));
    wait("alone on the other screen", || c.seen().w > far.work.w - 60);
    let (own, there) = (b.seen(), c.seen());
    let (r, mid) = (b.outer(), there.centre());
    let over = |p: (i32, i32)| rect(p.0 - 200, p.1 - 10, r.w, r.h);
    b.hold();
    l.pointer.go(mid);
    b.put(over(mid));
    wait("both places", || (l.spot(b), l.spot(c)) == (Some(there), Some(own)));
    let on = |s: &mantel_tiling::engine::Screen| bubbles().iter().filter(|r| (r.x, r.y, r.w) == (s.work.x, s.work.y, s.work.w)).count();
    wait("and a window on each screen", || (on(&far), on(&l.screen)) == (1, 1));
    assert_eq!((a.seen().right() < own.x, c.seen()), (true, there), "nothing moves yet");
    // At its edge there is room made, and nobody has to go.
    let edge = (there.x + 60, mid.1);
    l.pointer.go(edge);
    b.put(over(edge));
    let narrow = |w: Win| l.spot(w).is_some_and(|s| s.w < there.w && far.work.covers(&s));
    wait("both there, and the first one closes up", || narrow(b) && narrow(c) && l.spot(a).is_some_and(|s| s.w > a.seen().w) && bubbles().len() == 2);
    l.pointer.go(mid);
    b.put(over(mid));
    wait("both again", || (l.spot(b), l.spot(c)) == (Some(there), Some(own)) && bubbles().len() == 2);
    b.drop();
    wait("they have changed places", || (b.seen(), c.seen()) == (there, own));
    l.columns("the other one is here", &[a, c]);
    wait("both are gone", || bubbles().is_empty());
}

#[test]
fn hidden_an_app_opened_in_an_old_frame_is_new() {
    if !hidden("hidden_an_app_opened_in_an_old_frame_is_new") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("frames");
    let a = p.window("plain", 100, 100, 700, 500);
    let (app, old) = (p.window("frame", 900, 100, 700, 500), p.window("empty", 500, 300, 800, 600));
    // One is on another virtual desktop, and in the other one there was an app.
    app.cloak(true);
    old.cloak(true);
    l.on(true);
    l.columns("one", &[a]);
    let own = old.outer();
    app.cloak(false);
    l.columns("back from the other desktop", &[a, app]);
    old.cloak(false);
    wait("it floats", || l.floating() == [old]);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(old.outer(), own);
    l.columns("nothing has moved", &[a, app]);
}

#[test]
fn hidden_a_busy_window_is_waited_for() {
    if !hidden("hidden_a_busy_window_is_waited_for") {
        return;
    }
    let mut p = Program::start();
    let l = Lab::new("busy");
    let (a, b) = (p.window("plain", 100, 100, 700, 500), p.window("plain", 900, 100, 700, 500));
    l.joining();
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
