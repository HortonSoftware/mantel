//! The whole PC side but for the window, with a made-up phone on 127.0.0.1.

use mantel_phone::clip::{Board, Clip, Memory};
use mantel_phone::desk::Fate;
use mantel_phone::engine::Engine;
use mantel_phone::keep::{hex, unhex, Identity};
use mantel_phone::pair::{code, commit, pair, No};
use mantel_phone::talk::{Act, How, Notice, Say, State, Went, VERSION};
use mantel_phone::{module, tls};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, ServerConfig, ServerConnection, SignatureScheme, StreamOwned};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug)]
struct Anybody;
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}
impl ClientCertVerifier for Anybody {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: UnixTime) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        unreachable!()
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

struct Phone {
    us: Identity,
    door: TcpListener,
}
struct Line(BufReader<StreamOwned<ServerConnection, TcpStream>>);

impl Phone {
    fn new() -> Self {
        Self { us: tls::identity().unwrap(), door: TcpListener::bind("127.0.0.1:0").unwrap() }
    }
    fn address(&self) -> String {
        self.door.local_addr().unwrap().to_string()
    }
    /// The next call.
    fn answer(&self) -> Line {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.us.key.clone()));
        let config = ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_client_cert_verifier(Arc::new(Anybody))
            .with_single_cert(vec![self.us.certificate.clone().into()], key)
            .unwrap();
        let (tcp, _) = self.door.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        Line(BufReader::new(StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), tcp)))
    }
}
impl Line {
    fn hear(&mut self) -> Option<Say> {
        let mut l = String::new();
        self.0.read_line(&mut l).ok().filter(|n| *n > 0)?;
        Some(serde_json::from_str(&l).unwrap())
    }
    fn say(&mut self, s: &Say) {
        let to = self.0.get_mut();
        to.write_all((serde_json::to_string(s).unwrap() + "\n").as_bytes()).unwrap();
        to.flush().unwrap();
    }
    fn print(&self) -> [u8; 32] {
        unhex(&tls::print(&self.0.get_ref().conn.peer_certificates().unwrap()[0])).unwrap()
    }
    fn greet(&mut self, notices: Vec<Notice>) {
        let Some(Say::Hello { version: VERSION, .. }) = self.hear() else { panic!() };
        self.say(&Say::Hello {
            version: VERSION,
            name: "Made-up phone".into(),
            seen: None,
            addresses: vec![],
            access: Some(true),
            unrestricted: Some(true),
            can: ["answer", "ring", "clip"].map(String::from).into(),
            life: Some("one".into()),
        });
        self.say(&Say::All { notices });
    }
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let f = std::env::temp_dir().join(format!("mantel-phone-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&f).unwrap();
        Self(f)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: it did not happen");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn boat(stamp: u64) -> Notice {
    serde_json::from_value(serde_json::json!({ "id": "b0a7", "app": "Mail", "package": "example.mail", "title": "Boat", "time": stamp, "stamp": stamp, "dismissable": true })).unwrap()
}
const T: u64 = 1_790_000_000_000;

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
    let engine = Engine::with_board(folder.0.clone(), "PC".into(), Box::new(Shared(board.clone()))).unwrap();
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
