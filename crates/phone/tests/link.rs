//! The whole PC side but for the window, with a made-up phone on 127.0.0.1.

mod common;

use common::{boat, until, Folder, Phone, T};
use mantel_phone::clip::{Board, Clip, Memory};
use mantel_phone::desk::Fate;
use mantel_phone::engine::{Engine, Tools};
use mantel_phone::keep::{hex, unhex};
use mantel_phone::pair::{code, commit, pair, No};
use mantel_phone::talk::{Act, How, Say, State, Went, VERSION};
use mantel_phone::{module, tls};
use std::io::BufRead;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the phone does while it is paired. `lie`: it says another number than the one it was bound to, as somebody in between would.
fn pairs(phone: &Phone, lie: bool, word: Say) -> String {
    let mut l = phone.answer();
    let Some(Say::Pair { version: VERSION, .. }) = l.hear() else { panic!() };
    let (pc, us) = (l.print(), unhex(&tls::print(&phone.us.certificate)).unwrap());
    let number = [7u8; 32];
    l.say(&Say::Commit { name: "Made-up phone".into(), hash: hex(&commit(&pc, &us, &number)) });
    let Some(Say::Nonce { value }) = l.hear() else { panic!() };
    let said = if lie { [8u8; 32] } else { number };
    l.say(&Say::Nonce { value: hex(&said) });
    let code = code(&pc, &us, &unhex(&value).unwrap(), &said);
    l.say(&word);
    // Until the PC hangs up.
    while l.hear().is_some() {}
    code
}

#[test]
fn paired_only_if_both_say_so_and_nobody_is_in_between() {
    let us = tls::identity().unwrap();
    for (lie, theirs, ours, want) in [
        (false, Say::Same, true, None),
        (false, Say::Different, true, Some(No::Different)),
        (false, Say::Same, false, Some(No::Different)),
        (true, Say::Same, true, Some(No::Broken)),
        (false, Say::Forget, true, Some(No::Broken)),
    ] {
        let phone = Phone::new();
        let address = phone.address();
        let print = tls::print(&phone.us.certificate);
        let there = std::thread::spawn(move || pairs(&phone, lie, theirs));
        let shown = Mutex::new(None);
        let r = pair(
            &us,
            "PC",
            &address,
            |_| (),
            |code, _| {
                *shown.lock().unwrap() = Some(code.to_string());
                ours
            },
        );
        let code = there.join().unwrap();
        match want {
            None => {
                let f = r.unwrap();
                assert_eq!((f.print, f.name.as_str(), f.address), (print, "Made-up phone", address));
                assert_eq!(shown.into_inner().unwrap(), Some(code));
            }
            Some(no) => {
                assert_eq!(r, Err(no));
                assert!(!lie || shown.into_inner().unwrap().is_none(), "nobody is asked about a code that is a lie");
            }
        }
    }
    let nobody = Phone::new().address();
    assert_eq!(pair(&us, "PC", &nobody, |_| (), |_, _| true), Err(No::Away));
    assert_eq!(pair(&us, "PC", "not one", |_| (), |_, _| true), Err(No::Address));
}

#[test]
fn it_stays_with_the_phone_and_comes_back() {
    let folder = Folder::new("stays");
    let phone = Phone::new();
    let engine = Arc::new(Engine::open(folder.0.clone(), "PC".into()).unwrap());
    module::run_by(&engine);
    engine.paired(mantel_phone::pair::Found { print: tls::print(&phone.us.certificate), name: "Made-up phone".into(), address: phone.address() }).unwrap();
    let shown = || engine.with(|s| s.desk.notices().count());

    let mut l = phone.answer();
    l.greet(vec![boat(T)]);
    until("the first look", || shown() == 1);
    // Dismissed, and the line breaks before the phone can say anything.
    let (tell, told) = std::sync::mpsc::channel();
    engine.hide("b0a7", Box::new(move |r| tell.send(r).unwrap()));
    assert!(matches!(l.hear(), Some(Say::Dismiss { .. })));
    assert_eq!(shown(), 0);
    drop(l);
    assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));

    let mut l = phone.answer();
    l.greet(vec![boat(T)]);
    let Some(Say::Dismiss { n, id, stamp: T }) = l.hear() else { panic!() };
    assert_eq!((id.as_str(), shown()), ("b0a7", 0));
    l.say(&Say::Dismissed { n, how: How::Done, state: State::DeepIdle });
    until("the word of the phone", || engine.report(None).contains("deep idle     1 times"));
    let r = engine.report(None);
    assert!(r.contains("broke 1 times") && r.contains("no answer     1 times"), "{r}");

    // Another network: it asks at once, and calls again if nobody answers.
    engine.now();
    assert!(matches!(l.hear(), Some(Say::Ping { .. })));
    let start = Instant::now();
    let mut next = phone.answer();
    let took = start.elapsed();
    // The old line is still open on the side of the phone, as when it has left the house.
    assert!(took > Duration::from_secs(7) && took < Duration::from_secs(15), "{took:?}");
    next.greet(vec![]);
    until("up again", || engine.with(|s| s.desk.up));

    // Nothing of what was said is on the disk.
    for f in std::fs::read_dir(&folder.0).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        for word in ["Boat", "example.mail", "b0a7", "127.0.0.1", "Made-up"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word}");
        }
    }

    engine.forget();
    assert!(matches!(next.hear(), Some(Say::Forget)) && next.hear().is_none());
    assert!(engine.with(|s| s.kept.phone.is_none()));
}

/// The line breaks after the phone has heard a reply. It is not said again, and what became of it is asked for.
#[test]
fn a_reply_is_said_once_whatever_the_line_does() {
    let folder = Folder::new("once");
    let phone = Phone::new();
    let engine = Arc::new(Engine::open(folder.0.clone(), "PC".into()).unwrap());
    module::run_by(&engine);
    engine.paired(mantel_phone::pair::Found { print: tls::print(&phone.us.certificate), name: "Made-up phone".into(), address: phone.address() }).unwrap();
    let mut chat = boat(T);
    chat.acts = vec![Act { id: "to-robin".into(), label: "Reply".into(), text: true }];
    let mut l = phone.answer();
    l.greet(vec![chat.clone()]);
    until("the first look", || engine.with(|s| s.desk.notices().count()) == 1);
    let (tell, told) = std::sync::mpsc::channel();
    engine.answer("b0a7", "to-robin", Some("Quiet harbour".into()), Box::new(move |f| tell.send(f).unwrap()));
    let Some(Say::Answer { once, text: Some(text), .. }) = l.hear() else { panic!() };
    assert_eq!(text, "Quiet harbour");
    drop(l);

    let mut l = phone.answer();
    l.greet(vec![chat]);
    let Some(Say::Asked { n, once: again, life }) = l.hear() else { panic!() };
    assert_eq!((again, life.as_str()), (once, "one"));
    assert!(told.try_recv().is_err(), "nobody knows yet");
    l.say(&Say::Answered { n, how: Went::Done });
    assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Fate::Done));

    // What the phone shares lands on the clipboard, which here is one of the test, and nothing of it on the disk.
    l.say(&Say::Clip { n: 1, text: "Second pier".into(), secret: false });
    assert!(matches!(l.hear(), Some(Say::Taken { n: 1, ok: true })));
    let (tell, told) = std::sync::mpsc::channel();
    engine.send_clip(Box::new(move |r| tell.send(r).unwrap()));
    let Some(Say::Clip { n, text, secret: false }) = l.hear() else { panic!() };
    assert_eq!(text, "Second pier");
    l.say(&Say::Taken { n, ok: true });
    assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
    for f in std::fs::read_dir(&folder.0).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        for word in ["harbour", "Robin", "robin", "pier"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word}");
        }
    }
    engine.forget();
}

/// The pairing ends while a long reply is on its way. All of it can still be had.
#[test]
fn what_was_not_sent_outlives_the_pairing() {
    struct Shared(Arc<Memory>);
    impl Board for Shared {
        fn read(&self) -> Option<Clip> {
            self.0.read()
        }
        fn write(&self, clip: &Clip) -> bool {
            self.0.write(clip)
        }
    }
    let folder = Folder::new("outlives");
    let board = Arc::new(Memory::default());
    let engine = Engine::with_tools(folder.0.clone(), "PC".into(), Tools { board: Box::new(Shared(board.clone())), ..Tools::made_up(&folder.0) }).unwrap();
    let mut chat = boat(T);
    chat.acts = vec![Act { id: "to-robin".into(), label: "Reply".into(), text: true }];
    engine.change(|s| {
        let at = Default::default();
        s.desk.hear(serde_json::from_value(serde_json::json!({ "kind": "hello", "version": 1, "name": "Phone", "can": ["answer"], "life": "one" })).unwrap(), at);
        s.desk.hear(Say::All { notices: vec![chat] }, at);
        s.desk.copied(1, true, "Second pier".into(), at);
    });
    let long = "The boat leaves from the second pier. ".repeat(50);
    let answer = |id: &str, act: &str, text: Option<String>| {
        let (tell, told) = std::sync::mpsc::channel();
        engine.answer(id, act, text, Box::new(move |f| tell.send(f).unwrap()));
        told
    };
    let told = answer("b0a7", "to-robin", Some(long.clone()));
    engine.forget();
    assert_eq!(told.try_recv(), Ok(Fate::Unsure));
    let left = engine.with(|s| s.desk.notices().map(|h| h.notice.clone()).collect::<Vec<_>>());
    assert!(left.len() == 1 && left[0].text.starts_with("Perhaps sent: The boat"));
    assert_eq!(answer(&left[0].id, &left[0].acts[0].id, None).try_recv(), Ok(Fate::Done));
    assert_eq!(board.read().unwrap().text, long);
}

/// Whoever sends a file looks after every piece whether the phone has said something. A line that has ended says so once and for all.
#[test]
fn a_line_that_has_ended_is_not_asked_for_ever() {
    let phone = Phone::new();
    let us = tls::identity().unwrap();
    for ours in [false, true] {
        let (address, print) = (phone.address().parse().unwrap(), tls::print(&phone.us.certificate));
        let wire = std::thread::scope(|s| {
            let wire = s.spawn(|| tls::Wire::open(address, Duration::from_secs(5), &us, Some(&print)).unwrap());
            let mut line = phone.answer();
            line.say(&Say::Go);
            let wire = wire.join().unwrap();
            assert_eq!(wire.hear(), Ok(Say::Go));
            assert!(!wire.said());
            // Without a word of TLS, as when an app is ended.
            line.0.get_ref().sock.shutdown(std::net::Shutdown::Both).unwrap();
            wire
        });
        if ours {
            wire.close();
        }
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let first = (0..200).any(|_| wire.said() || std::thread::sleep(Duration::from_millis(5)) != ());
            tell.send((first, wire.said(), wire.hear().is_err())).unwrap();
        });
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok((true, true, true)), "closed by us: {ours}");
    }
}

#[test]
fn another_phone_at_the_address_is_told_nothing() {
    let folder = Folder::new("stranger");
    let phone = Phone::new();
    let engine = Arc::new(Engine::open(folder.0.clone(), "PC".into()).unwrap());
    module::run_by(&engine);
    engine.paired(mantel_phone::pair::Found { print: "00".repeat(32), name: "Made-up phone".into(), address: phone.address() }).unwrap();
    assert!(phone.answer().0.read_line(&mut String::new()).is_err());
    until("the trouble", || engine.with(|s| s.trouble == Some(tls::Fail::Stranger)));
}
