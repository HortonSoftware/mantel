//! The PC side with the real code of the app, but for Android, in a Java machine on 127.0.0.1. It has to be built first:
//!
//! ```text
//! gradle -p phone :link:madeUpPhone
//! cargo test -p mantel-phone --test kotlin -- --ignored
//! ```

mod common;

use common::{bmp, Bed, Fake, Log, Modules};
use mantel_phone::desk::Fate;
use mantel_phone::engine::{Engine, Tools};
use mantel_phone::keep::hex;
use mantel_phone::module;
use mantel_phone::pair::pair;
use mantel_phone::parcels::Way;
use mantel_phone::play::Told;
use mantel_phone::remote::{Heard, Track};
use mantel_phone::talk::Why;
use mantel_protocol::{json, Outcome, Value};
use ring::digest::{digest, SHA256};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Phone {
    child: Child,
    said: Receiver<String>,
}
impl Phone {
    /// `android`: with Conscrypt, which is the TLS of Android, in place of that of Java.
    fn start(android: bool) -> Phone {
        let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../phone/link/build/made-up-phone.txt");
        let files = std::fs::read_to_string(list).expect("build it first, see above");
        let java = Path::new(&std::env::var_os("JAVA_HOME").expect("JAVA_HOME")).join("bin/java.exe");
        let mut c = Command::new(java);
        if android {
            c.env("MANTEL_TLS", "conscrypt");
        }
        // In the environment, because the list may be longer than a command line.
        let mut child = c.env("CLASSPATH", files).args(["--enable-native-access=ALL-UNNAMED", "app.mantel.phone.link.MadeUpKt"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (to, said) = channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(to.send(l))));
        Phone { child, said }
    }
    fn tell(&mut self, what: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{what}").unwrap();
    }
    /// Waits for a line that begins so, and gives the rest of it.
    fn hears(&self, what: &str) -> String {
        let mut others = Vec::new();
        loop {
            let l = self.said.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("the phone did not say {what}, but {others:?}"));
            if let Some(rest) = l.strip_prefix(what) {
                return rest.trim().into();
            }
            others.push(l);
        }
    }
    /// Waits for all of these, in whatever order they come.
    fn hears_all(&self, what: &[&str]) {
        let mut left = what.to_vec();
        while !left.is_empty() {
            let l = self.said.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("the phone did not say {left:?}"));
            left.retain(|w| *w != l);
        }
    }
}
impl Drop for Phone {
    fn drop(&mut self) {
        // It ends with its input, and takes its files along.
        drop(self.child.stdin.take());
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}: it did not happen");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Both of them, paired and connected, the port of the phone and the folder of the PC.
fn paired(android: bool) -> (Arc<Engine>, Phone, String, PathBuf) {
    paired_with(android, |t| t)
}
fn paired_with(android: bool, tools: impl FnOnce(Tools) -> Tools) -> (Arc<Engine>, Phone, String, PathBuf) {
    let folder = std::env::temp_dir().join(format!("mantel-phone-kotlin-{android}-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&folder).unwrap();
    let engine = Arc::new(Engine::with_tools(folder.clone(), "PC".into(), tools(Tools::made_up(&folder))).unwrap());
    module::run_by(&engine);
    let mut phone = Phone::start(android);
    let port = phone.hears("port ");
    let address = format!("127.0.0.1:{port}");

    // Without the person on the phone nobody gets in.
    let (us, name) = engine.identity();
    assert!(pair(&us, &name, &address, |_| (), |_, _| true).is_err());
    phone.tell("pair");
    phone.hears("waiting");
    let found = std::thread::scope(|s| {
        let (to, code) = channel();
        let pairing = s.spawn(|| {
            pair(
                &us,
                &name,
                &address,
                |_| (),
                move |c, _| {
                    to.send(c.to_string()).unwrap();
                    true
                },
            )
        });
        assert_eq!(phone.hears("code "), code.recv().unwrap());
        phone.tell("same");
        pairing.join().unwrap().unwrap()
    });
    engine.paired(found).unwrap();
    until("the link", || engine.with(|s| s.desk.up && s.desk.access == Some(true)));
    (engine, phone, port, folder)
}

/// Replies, ringing and what is copied, and a line that breaks right after the app has the reply.
#[test]
#[ignore = "needs Java and the app, see above"]
fn replies_ringing_and_copies_with_the_real_app() {
    let (engine, mut phone, port, folder) = paired(true);
    phone.tell("chat a Coffee at noon?");
    until("the chat", || engine.with(|s| s.desk.notices().count()) == 1);
    let held = engine.with(|s| s.desk.notices().next().unwrap().notice.clone());
    assert_eq!((held.lines.len(), held.acts.len()), (2, 2));
    let answer = |act: &str, text: Option<&str>| {
        let (to, fate) = channel();
        engine.answer(&held.id, act, text.map(Into::into), Box::new(move |f| to.send(f).unwrap()));
        fate
    };
    let soon = Duration::from_secs(20);
    let fate = answer("to-robin", Some("Yes, at 4:00 PM \u{1F6A2}"));
    // What Java writes to a pipe on Windows has not all letters.
    assert!(phone.hears("press a ").starts_with("Yes, at 4:00 PM "));
    assert_eq!(fate.recv_timeout(soon), Ok(Fate::Done));
    let fate = answer("read", None);
    assert_eq!(phone.hears("press a "), "read");
    assert_eq!(fate.recv_timeout(soon), Ok(Fate::Done));

    let ring = |on: bool| {
        let (to, done) = channel();
        engine.ring(on, Box::new(move |r| to.send(r).unwrap()));
        assert_eq!(done.recv_timeout(soon), Ok(Ok(())));
    };
    ring(true);
    phone.hears("ring true");
    assert!(engine.with(|s| s.desk.ringing));
    phone.tell("silence");
    phone.hears("ring false");
    until("the end of the ringing", || !engine.with(|s| s.desk.ringing));

    phone.tell("give Harbour");
    phone.hears("given done");
    let (to, done) = channel();
    engine.send_clip(Box::new(move |r| to.send(r).unwrap()));
    assert_eq!(phone.hears("copy "), "7 Harbour");
    assert_eq!(done.recv_timeout(soon), Ok(Ok(())));
    // More than the first app takes in a line.
    let long = "\u{1F6A2}".repeat(50_000);
    let (to, done) = channel();
    engine.give_text(&long, Box::new(move |r| to.send(r).unwrap()));
    assert!(phone.hears("copy ").starts_with("100000 "));
    assert_eq!(done.recv_timeout(soon), Ok(Ok(())));

    phone.tell("breaks");
    let fate = answer("to-robin", Some("Once"));
    assert_eq!(phone.hears("press a "), "Once");
    until("the break", || engine.with(|s| !s.desk.up));
    assert!(fate.try_recv().is_err());
    phone.tell(&format!("open {port}"));
    assert_eq!(fate.recv_timeout(soon), Ok(Fate::Done));
    // Nothing was pressed a second time.
    phone.tell("remove a");
    until("gone", || engine.with(|s| s.desk.notices().all(|h| h.notice.title == "Copied from the phone")));
    while let Ok(l) = phone.said.try_recv() {
        assert!(!l.starts_with("press"), "{l}");
    }
    engine.forget();
    let _ = std::fs::remove_dir_all(folder);
}

fn both(android: bool) {
    let (engine, mut phone, port, folder) = paired(android);
    let shown = || engine.with(|s| s.desk.notices().map(|h| (h.notice.title.clone(), h.card)).collect::<Vec<_>>());

    // Gone here and gone there.
    phone.tell("post a Boat at noon");
    until("a new one", || shown() == [("Boat at noon".to_string(), true)]);
    let id = engine.with(|s| s.desk.notices().next().unwrap().notice.id.clone());
    let (to, answer) = channel();
    engine.hide(&id, Box::new(move |r| to.send(r).unwrap()));
    assert_eq!(phone.hears("cancel "), "a");
    assert_eq!(answer.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
    // Gone there and gone here.
    phone.tell("post b Tea");
    until("another", || shown().len() == 1);
    phone.tell("remove b");
    until("gone", || shown().is_empty());

    // The line breaks. What happens meanwhile is put in order when it is back.
    phone.tell("post c Garden");
    phone.tell("post d Harbour");
    until("two", || shown().len() == 2);
    phone.tell("close");
    until("the break", || engine.with(|s| !s.desk.up));
    let id = engine.with(|s| s.desk.notices().find(|h| h.notice.title == "Garden").unwrap().notice.id.clone());
    engine.hide(&id, Box::new(|_| ()));
    phone.tell("remove d");
    phone.tell(&format!("open {port}"));
    assert_eq!(phone.hears("cancel "), "c");
    until("all gone", || engine.with(|s| s.desk.up) && shown().is_empty());

    // The test that runs over night, once.
    engine.test(true);
    until("both directions", || {
        let (to, fresh) = channel();
        engine.fresh(Box::new(move |_| to.send(()).unwrap_or(())));
        let _ = fresh.recv_timeout(Duration::from_secs(5));
        let r = engine.report(None);
        !r.contains("never")
    });
    println!("{}", engine.report(Some(1)));
    engine.forget();
    phone.hears("forgotten");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
#[ignore = "needs Java and the app, see above"]
fn the_app_and_the_pc_understand_each_other() {
    both(false);
}
#[test]
#[ignore = "needs Java and the app, see above"]
fn also_with_the_tls_of_android() {
    both(true);
}
#[test]
#[ignore = "needs Java and the app, see above"]
fn forgotten_on_the_phone_is_forgotten_here() {
    let (engine, mut phone, _, folder) = paired(true);
    phone.tell("post a Boat");
    until("a new one", || engine.with(|s| s.desk.notices().count()) == 1);
    phone.tell("forget");
    until("the word of the phone", || engine.with(|s| s.kept.phone.is_none()));
    assert!(engine.with(|s| !s.desk.up && s.desk.notices().count() == 0 && s.trouble.is_none()));
    let _ = std::fs::remove_dir_all(folder);
}

// Since 0.4.0: files, pictures and the PC as the phone sees it.

/// As the made-up phone makes them (`content` in `MadeUp.kt`).
fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i * 31 + i / 251) as u8).collect()
}
fn sum(of: &[u8]) -> String {
    hex(digest(&SHA256, of).as_ref())
}
/// What lies in the downloads of the PC.
fn came(folder: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(folder.join("downloads")).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}
fn send(engine: &Engine, path: &Path) {
    let (to, taken) = channel();
    engine.send_files(vec![path.into()], Box::new(move |r| to.send(r).unwrap()));
    assert_eq!(taken.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
}
/// How the last files went that go this way: whether they still do, how many have arrived, and what was wrong.
fn went(engine: &Engine, way: Way) -> (bool, usize, Option<Why>) {
    engine.with(|s| s.desk.parcels.batches().find(|(_, b)| b.way == way).map_or((false, 0, None), |(busy, b)| (busy, b.done, b.trouble)))
}
fn moves(engine: &Engine, way: Way) -> bool {
    engine.with(|s| s.desk.parcels.batches().any(|(busy, b)| busy && b.way == way && b.moved > 0))
}

#[test]
#[ignore = "needs Java and the app, see above"]
fn large_files_go_both_ways_with_the_real_app() {
    let (engine, mut phone, _, folder) = paired(true);
    let (theirs, ours) = (content(7_340_033), content(9_000_001));
    let at = folder.join("evening.png");
    std::fs::write(&at, &ours).unwrap();
    phone.tell("send 7340033 harbour.jpg");
    send(&engine, &at);
    assert_eq!(phone.hears("kept "), format!("9000001 {} image/png evening.png", sum(&ours)));
    until("both", || went(&engine, Way::In) == (false, 1, None) && went(&engine, Way::Out) == (false, 1, None));
    assert!(std::fs::read(folder.join("downloads/harbour.jpg")).unwrap() == theirs);

    // Once more under the same name, and one without anything in it. Nothing is overwritten on either side.
    phone.tell("send 0 harbour.jpg");
    std::fs::write(&at, b"").unwrap();
    send(&engine, &at);
    assert_eq!(phone.hears("kept "), format!("0 {} image/png evening (2).png", sum(b"")));
    until("both", || went(&engine, Way::In).1 == 2);
    assert_eq!(came(&folder), ["harbour (2).jpg", "harbour.jpg"]);

    // The phone has no room, and says so at the door.
    phone.tell("room false");
    send(&engine, &at);
    phone.hears("file Failed full evening.png");
    until("the reason", || went(&engine, Way::Out) == (false, 2, Some(Why::Full)));
    engine.forget();
    phone.hears("forgotten");
    let _ = std::fs::remove_dir_all(folder);
}

/// Two files that take their time, one each way, and all else goes on as if they were not there.
#[test]
#[ignore = "needs Java and the app, see above"]
fn notifications_do_not_wait_behind_files() {
    let (engine, mut phone, _, folder) = paired(true);
    let at = folder.join("long.mp4");
    std::fs::write(&at, content(40_000_000)).unwrap();
    phone.tell("slow 25");
    phone.tell("send 20000000 longer.mp4");
    send(&engine, &at);
    until("both go", || moves(&engine, Way::In) && moves(&engine, Way::Out));
    let mut slowest = Duration::ZERO;
    for i in 0..10 {
        let start = Instant::now();
        phone.tell(&format!("post k{i} Boat {i}"));
        until("a new one", || engine.with(|s| s.desk.notices().any(|h| h.notice.title == format!("Boat {i}"))));
        let there = start.elapsed();
        let id = engine.with(|s| s.desk.notices().next().unwrap().notice.id.clone());
        let start = Instant::now();
        let (to, gone) = channel();
        engine.hide(&id, Box::new(move |r| to.send(r).unwrap()));
        assert_eq!(gone.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
        slowest = slowest.max(there).max(start.elapsed());
    }
    assert!(went(&engine, Way::In).0 && went(&engine, Way::Out).0, "the files were through before that, so it says nothing");
    println!("the slowest of 20 took {slowest:?}");
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    phone.tell("slow 0");
    until("both", || went(&engine, Way::In) == (false, 1, None) && went(&engine, Way::Out) == (false, 1, None));
    assert!(std::fs::read(folder.join("downloads/longer.mp4")).unwrap() == content(20_000_000));
    engine.forget();
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
#[ignore = "needs Java and the app, see above"]
fn either_side_stops_a_file_of_the_real_app() {
    let (engine, mut phone, _, folder) = paired(true);
    let at = folder.join("long.mp4");
    std::fs::write(&at, content(40_000_000)).unwrap();
    phone.tell("slow 25");
    for (way, here) in [(Way::In, false), (Way::In, true), (Way::Out, false), (Way::Out, true)] {
        let name = if way == Way::In { "longer.mp4" } else { "long.mp4" };
        if way == Way::In {
            phone.tell("send 20000000 longer.mp4")
        } else {
            send(&engine, &at)
        }
        until("it goes", || moves(&engine, way));
        phone.hears(&format!("file Going - {name}"));
        if here {
            engine.stop_files(way)
        } else {
            phone.tell(&format!("stop {name}"))
        }
        phone.hears(&format!("file Failed stopped {name}"));
        until("the end", || went(&engine, way) == (false, 0, Some(Why::Stopped)));
        until("no lane is open", || engine.lanes.count() == 0);
    }
    assert!(came(&folder).is_empty(), "{:?}", came(&folder));
    let start = Instant::now();
    loop {
        phone.tell("halves");
        if phone.hears("halves ") == "0" {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "half a file stays on the phone");
        std::thread::sleep(Duration::from_millis(50));
    }
    // What comes then goes as ever.
    phone.tell("slow 0");
    phone.tell("send 300000 harbour.jpg");
    std::fs::write(&at, content(300_000)).unwrap();
    send(&engine, &at);
    phone.hears("kept 300000 ");
    until("the file", || came(&folder) == ["harbour.jpg"]);
    engine.forget();
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
#[ignore = "needs Java and the app, see above"]
fn files_end_with_the_line_to_the_real_app() {
    let (engine, mut phone, port, folder) = paired(true);
    let at = folder.join("long.mp4");
    std::fs::write(&at, content(40_000_000)).unwrap();
    phone.tell("slow 25");
    phone.tell("send 20000000 longer.mp4");
    send(&engine, &at);
    until("both go", || moves(&engine, Way::In) && moves(&engine, Way::Out));
    phone.tell("close");
    phone.hears_all(&["file Failed away long.mp4", "file Failed away longer.mp4"]);
    until("the end", || [Way::In, Way::Out].iter().all(|w| went(&engine, *w) == (false, 0, Some(Why::Away))));
    until("no lane is open", || engine.lanes.count() == 0);
    assert!(came(&folder).is_empty(), "{:?}", came(&folder));

    // Back again, nothing begins by itself, and a new one goes.
    phone.tell("slow 0");
    phone.tell(&format!("open {port}"));
    until("the link", || engine.with(|s| s.desk.up));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(engine.lanes.count(), 0);
    phone.tell("send 300000 harbour.jpg");
    std::fs::write(&at, content(300_000)).unwrap();
    send(&engine, &at);
    phone.hears("kept 300000 ");
    until("the file", || came(&folder) == ["harbour.jpg"]);
    engine.forget();
    let _ = std::fs::remove_dir_all(folder);
}

/// What plays, presses, buttons and saved pictures. Nothing of it reaches this PC.
#[test]
#[ignore = "needs Java and the app, see above"]
fn the_real_app_sees_and_presses_the_pc() {
    let (log, told) = (Log::default(), Arc::<Mutex<Option<Told>>>::default());
    let fakes = |t: Tools| Tools { player: Box::new(Fake { log: log.clone(), told: told.clone() }), power: Box::new(Bed(log.clone())), ..t };
    let (engine, mut phone, _, folder) = paired_with(true, fakes);
    let shot = folder.join("shot.bmp");
    std::fs::write(&shot, bmp()).unwrap();
    let path = shot.display().to_string();
    engine.meets(Arc::new(Modules(
        log.clone(),
        Box::new(move |c| match (c.to.as_str(), c.command.as_str()) {
            ("capture", "files.list") => {
                Outcome::ok(json!({ "files": [{ "id": 41, "kind": "picture", "path": path, "name": "shot", "time": 1_790_000_000_000u64, "width": 40, "height": 20, "bytes": 3254 }] }))
            }
            ("capture", "delete") if c.confirmed => Outcome::ok(Value::Null),
            ("recording", "replay.save") => Outcome::ok(Value::Null),
            _ => Outcome::unavailable("off"),
        }),
    )));
    let logged = |what: &str| until(what, || log.lock().unwrap().iter().any(|l| l == what));
    assert!(log.lock().unwrap().is_empty(), "nobody looks");

    phone.tell("watch true true");
    logged("player true");
    logged("listen 5 true");
    let say = |h: Heard| told.lock().unwrap().as_ref().unwrap()(h);
    say(Heard::Track(Some(Track { title: "Harbour".into(), playing: true, position: 61_000, length: 183_000, cover: Some(Arc::new(vec![7; 9000])), ..Track::default() })));
    assert_eq!(phone.hears("playing "), "true 61000 Harbour");
    assert_eq!(phone.hears("cover "), "9000");
    say(Heard::Volume { level: 0.4, muted: false });
    assert_eq!(phone.hears("volume "), "0.4 false");
    for (tap, did) in [("toggle", "Toggle"), ("volume 0.25", "Volume(0.25)"), ("seek 90000", "Seek(90000)")] {
        phone.tell(&format!("tap {tap}"));
        logged(did);
    }

    let on = |m: &str| json!({ "state": "on", "name": m, "version": "1" });
    engine.topic("core/modules", &json!({ "capture": on("capture"), "recording": on("recording") }));
    assert_eq!(phone.hears("pc "), "clip=false recording=false can=clip,record,lock,sleep workspaces=");
    engine.topic("recording/items", &json!({ "island": { "parts": [{ "part": "button", "label": "Save replay", "action": { "command": "replay.save" } }] } }));
    assert_eq!(phone.hears("pc "), "clip=true recording=false can=clip,record,lock,sleep workspaces=");
    for (what, how) in [("clip", "ok"), ("lock", "ok"), ("workspace 7", "off"), ("sleep", "ok")] {
        phone.tell(&format!("do {what}"));
        assert_eq!(phone.hears(&format!("did {} ", what.split(' ').next().unwrap())), how);
    }
    logged("sleep");
    logged("lock");
    logged(r#"recording replay.save {} false"#);

    phone.tell("shots 60");
    assert_eq!(phone.hears("shots "), "false capture/41");
    phone.tell("browse true");
    phone.tell("thumb capture/41");
    assert!(phone.hears("thumb capture/41 ").parse::<usize>().unwrap() > 100);
    phone.tell("thumb capture/7");
    assert_eq!(phone.hears("thumb capture/7 "), "0");
    // While that lane is open.
    phone.tell("fetch capture/41 shot.bmp");
    assert!(phone.hears("kept ").starts_with(&format!("{} {} ", bmp().len(), sum(&bmp()))));
    phone.tell("fetch capture/7 other.bmp");
    phone.hears("file Failed gone other.bmp");
    assert_eq!(engine.with(|s| s.desk.parcels.batches().count()), 0, "what the phone fetches is shown there");
    phone.tell("browse false");
    until("no lane is open", || engine.lanes.count() == 0);
    phone.tell("delete capture/41");
    assert_eq!(phone.hears("deleted "), "capture/41 ok");
    phone.tell("watch false false");
    logged("player false");
    logged("listen 5 false");
    engine.forget();
    let _ = std::fs::remove_dir_all(folder);
}
