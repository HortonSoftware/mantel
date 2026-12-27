//! The PC side with the real code of the app, but for Android, in a Java machine on 127.0.0.1. It has to be built first:
//!
//! ```text
//! gradle -p phone :link:madeUpPhone
//! cargo test -p mantel-phone --test kotlin -- --ignored
//! ```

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
