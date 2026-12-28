//! A made-up phone on 127.0.0.1, for the tests of the line and the lanes, and a made-up PC for it to press.
#![allow(dead_code)]

use mantel_phone::engine::Core;
use mantel_phone::keep::{unhex, Identity};
use mantel_phone::play::{Player, Press, Told};
use mantel_phone::power::Power;
use mantel_phone::talk::{Notice, Say, VERSION};
use mantel_phone::tls;
use mantel_protocol::{Call, Outcome};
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

pub struct Phone {
    pub us: Identity,
    door: TcpListener,
}
pub struct Line(pub BufReader<StreamOwned<ServerConnection, TcpStream>>);

impl Phone {
    pub fn new() -> Self {
        Self { us: tls::identity().unwrap(), door: TcpListener::bind("127.0.0.1:0").unwrap() }
    }
    pub fn address(&self) -> String {
        self.door.local_addr().unwrap().to_string()
    }
    /// The next call.
    pub fn answer(&self) -> Line {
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
    pub fn hear(&mut self) -> Option<Say> {
        let mut l = String::new();
        self.0.read_line(&mut l).ok().filter(|n| *n > 0)?;
        Some(serde_json::from_str(&l).unwrap())
    }
    pub fn say(&mut self, s: &Say) {
        let to = self.0.get_mut();
        to.write_all((serde_json::to_string(s).unwrap() + "\n").as_bytes()).unwrap();
        to.flush().unwrap();
    }
    pub fn print(&self) -> [u8; 32] {
        unhex(&tls::print(&self.0.get_ref().conn.peer_certificates().unwrap()[0])).unwrap()
    }
    pub fn greet(&mut self, notices: Vec<Notice>) {
        self.greet_as(&["answer", "ring", "clip"]);
        self.say(&Say::All { notices });
    }
    pub fn greet_as(&mut self, can: &[&str]) {
        let Some(Say::Hello { version: VERSION, .. }) = self.hear() else { panic!() };
        self.say(&Say::Hello {
            version: VERSION,
            name: "Made-up phone".into(),
            seen: None,
            addresses: vec![],
            access: Some(true),
            unrestricted: Some(true),
            can: can.iter().map(|c| c.to_string()).collect(),
            life: Some("one".into()),
        });
    }
}

pub struct Folder(pub PathBuf);
impl Folder {
    pub fn new(name: &str) -> Self {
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

pub fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: it did not happen");
        std::thread::sleep(Duration::from_millis(5));
    }
}
pub fn boat(stamp: u64) -> Notice {
    serde_json::from_value(serde_json::json!({ "id": "b0a7", "app": "Mail", "package": "example.mail", "title": "Boat", "time": stamp, "stamp": stamp, "dismissable": true })).unwrap()
}
pub const T: u64 = 1_790_000_000_000;

/// What happened on the PC, in order.
pub type Log = Arc<Mutex<Vec<String>>>;
pub struct Fake {
    pub log: Log,
    pub told: Arc<Mutex<Option<Told>>>,
}
impl Player for Fake {
    fn watch(&self, told: Option<Told>) {
        self.log.lock().unwrap().push(format!("player {}", told.is_some()));
        *self.told.lock().unwrap() = told;
    }
    fn press(&self, what: Press) {
        self.log.lock().unwrap().push(format!("{what:?}"));
    }
}
pub struct Bed(pub Log);
impl Power for Bed {
    fn sleeps(&self) -> bool {
        true
    }
    fn lock(&self) -> bool {
        self.0.lock().unwrap().push("lock".into());
        true
    }
    fn sleep(&self) -> bool {
        self.0.lock().unwrap().push("sleep".into());
        true
    }
    fn awake(&self, on: bool) {
        self.0.lock().unwrap().push(format!("awake {on}"));
    }
}
pub type Answers = Box<dyn Fn(&Call) -> Outcome + Send + Sync>;
pub struct Modules(pub Log, pub Answers);
impl Core for Modules {
    fn call(&self, call: Call, done: Box<dyn FnOnce(Outcome) + Send>) {
        self.0.lock().unwrap().push(format!("{} {} {} {}", call.to, call.command, call.input, call.confirmed));
        done((self.1)(&call));
    }
    fn listen(&self, topics: &[&str], on: bool) {
        self.0.lock().unwrap().push(format!("listen {} {on}", topics.len()));
    }
}

/// A picture of one colour, 40 by 20.
pub fn bmp() -> Vec<u8> {
    let mut out = b"BM".to_vec();
    for v in [54 + 3200u32, 0, 54, 40, 40, 20, 32 << 16 | 1, 0, 3200, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0x40, 0x80, 0xc0, 0xff].repeat(800));
    out
}
