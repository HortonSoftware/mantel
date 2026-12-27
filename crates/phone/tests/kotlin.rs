//! The PC side with the real code of the app, but for Android, in a Java machine on 127.0.0.1. It has to be built first:
//!
//! ```text
//! gradle -p phone :link:madeUpPhone
//! cargo test -p mantel-phone --test kotlin -- --ignored
//! ```

use mantel_phone::desk::Fate;
use mantel_phone::engine::Engine;
use mantel_phone::module;
use mantel_phone::pair::pair;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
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
        loop {
            let l = self.said.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("the phone did not say {what}"));
            if let Some(rest) = l.strip_prefix(what) {
                return rest.trim().into();
            }
        }
    }
}
impl Drop for Phone {
    fn drop(&mut self) {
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
    let folder = std::env::temp_dir().join(format!("mantel-phone-kotlin-{android}-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&folder).unwrap();
    let engine = Arc::new(Engine::open(folder.clone(), "PC".into()).unwrap());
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
