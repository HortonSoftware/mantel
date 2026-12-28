//! The line to the phone: TLS 1.3, with our certificate and that of the phone. Neither is signed by anybody. Each side knows the
//! other by the SHA-256 of its certificate, which it learned when they were paired; names and dates in it mean nothing.

use crate::keep::{hex, Identity};
use crate::talk::{Say, MAX_LINE};
use crate::{lock, tls};
use ring::digest::{digest, SHA256};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::Resumption;
use rustls::crypto::{ring as provider, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::os::windows::io::AsRawSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::IO::CancelIoEx;

/// Makes a new certificate and its key.
pub fn identity() -> io::Result<Identity> {
    let made = || -> Result<Identity, rcgen::Error> {
        let key = rcgen::KeyPair::generate()?;
        let mut p = rcgen::CertificateParams::new(Vec::<String>::new())?;
        p.distinguished_name = rcgen::DistinguishedName::new();
        p.distinguished_name.push(rcgen::DnType::CommonName, "Mantel");
        let certificate = p.self_signed(&key)?;
        Ok(Identity { certificate: certificate.der().to_vec(), key: key.serialize_der() })
    };
    made().map_err(|_| io::Error::other("no certificate could be made"))
}

/// How a certificate is known: its SHA-256, as hex.
pub fn print(certificate: &[u8]) -> String {
    hex(digest(&SHA256, certificate).as_ref())
}

/// Why there is no line, or not any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Nobody answers there.
    Away,
    /// Somebody answers, but it is not our phone.
    Stranger,
    /// The phone does not want us.
    Refused,
    /// It ended, or was closed by us.
    Ended,
}

impl From<io::Error> for Fail {
    fn from(_: io::Error) -> Self {
        Fail::Ended
    }
}

/// Lets in the one certificate that we know, or any while pairing, when the person compares the code. That whoever sent it also has the key
/// is checked by rustls in both cases.
#[derive(Debug)]
struct Known {
    print: Option<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Known {
    fn verify_server_cert(&self, cert: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        match &self.print {
            Some(p) if *p != tls::print(cert) => Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure)),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        // Never offered.
        Err(rustls::Error::General("only TLS 1.3".into()))
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// One line, that one thread reads and any thread writes to.
pub struct Wire {
    tcp: TcpStream,
    tls: Mutex<ClientConnection>,
    /// Only for the thread that reads.
    rest: Mutex<Rest>,
    /// How the phone is known.
    pub print: String,
    /// Where it is.
    pub at: SocketAddr,
}
/// What came and has not been taken yet.
#[derive(Default)]
struct Rest {
    bytes: Vec<u8>,
    /// Nothing comes after it.
    over: Option<Fail>,
}

const HANDSHAKE: Duration = Duration::from_secs(10);

impl Wire {
    /// `known`: the phone it has to be. None: any, for pairing.
    pub fn open(at: SocketAddr, patience: Duration, us: &Identity, known: Option<&str>) -> Result<Wire, Fail> {
        let mut tcp = TcpStream::connect_timeout(&at, patience).map_err(|_| Fail::Away)?;
        let _ = tcp.set_nodelay(true);
        // A phone in a lift must not hold up whoever writes.
        tcp.set_write_timeout(Some(HANDSHAKE))?;
        tcp.set_read_timeout(Some(HANDSHAKE))?;
        find_out(&tcp);

        // Deprecated because it has nothing against the quantum computers of later. The one that has brings a C library of its own.
        #[allow(deprecated)]
        let provider = Arc::new(provider::default_provider());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(us.key.clone()));
        let mut config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .and_then(|b| b.dangerous().with_custom_certificate_verifier(Arc::new(Known { print: known.map(Into::into), provider })).with_client_auth_cert(vec![us.certificate.clone().into()], key))
            .map_err(|_| Fail::Ended)?;
        // Both certificates are looked at every time.
        config.resumption = Resumption::disabled();
        config.enable_sni = false;
        // Not used for anything: no name is sent, and none is checked.
        let name = ServerName::from(IpAddr::from([127, 0, 0, 1]));
        let mut tls = ClientConnection::new(Arc::new(config), name).map_err(|_| Fail::Ended)?;
        while tls.is_handshaking() {
            if let Err(e) = tls.complete_io(&mut tcp) {
                return Err(why(&e));
            }
        }
        let print = tls.peer_certificates().and_then(|c| c.first()).map(|c| tls::print(c)).ok_or(Fail::Stranger)?;
        tcp.set_read_timeout(None)?;
        Ok(Wire { tcp, tls: Mutex::new(tls), rest: Mutex::default(), print, at })
    }

    pub fn say(&self, what: &Say) -> Result<(), Fail> {
        let mut line = serde_json::to_vec(what).map_err(|_| Fail::Ended)?;
        line.push(b'\n');
        self.send(&line)
    }
    /// Bytes as they are.
    pub fn send(&self, bytes: &[u8]) -> Result<(), Fail> {
        let mut tls = lock(&self.tls);
        // rustls keeps no more than 64 KB, so much goes piece by piece.
        for piece in bytes.chunks(32 * 1024) {
            tls.writer().write_all(piece)?;
            self.flush(&mut tls)?;
        }
        Ok(())
    }
    fn flush(&self, tls: &mut ClientConnection) -> Result<(), Fail> {
        while tls.wants_write() {
            if tls.write_tls(&mut &self.tcp).is_err() {
                // Half a record may be out, so nothing that follows could be read.
                self.close();
                return Err(Fail::Ended);
            }
        }
        Ok(())
    }

    /// Waits for the next line. Fails also if it is one that we do not know.
    pub fn hear(&self) -> Result<Say, Fail> {
        let mut rest = lock(&self.rest);
        let mut searched = 0;
        loop {
            if let Some(end) = rest.bytes[searched..].iter().position(|b| *b == b'\n').map(|i| i + searched) {
                let line: Vec<u8> = rest.bytes.drain(..=end).collect();
                // Not the words of serde, which could quote the line.
                return serde_json::from_slice(&line).map_err(|_| self.end());
            }
            searched = rest.bytes.len();
            if searched > MAX_LINE {
                return Err(self.end());
            }
            self.fill(&mut rest)?;
        }
    }
    /// Waits for so many bytes.
    pub fn take(&self, n: usize) -> Result<Vec<u8>, Fail> {
        let mut rest = lock(&self.rest);
        while rest.bytes.len() < n {
            self.fill(&mut rest)?;
        }
        Ok(rest.bytes.drain(..n).collect())
    }
    /// Whether the other side has said something, without waiting for it.
    pub fn said(&self) -> bool {
        let mut rest = lock(&self.rest);
        let waits = || {
            let _ = self.tcp.set_nonblocking(true);
            let there = !matches!(self.tcp.peek(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
            let _ = self.tcp.set_nonblocking(false);
            there
        };
        // What comes may be a word of TLS itself. A line that has ended is always ready to be read, so that is the last look.
        while rest.bytes.is_empty() && rest.over.is_none() && waits() {
            if self.fill(&mut rest).is_err() {
                return true;
            }
        }
        !rest.bytes.is_empty() || rest.over.is_some()
    }
    /// Waits for whatever comes next. Fails if nothing comes any more.
    fn fill(&self, rest: &mut Rest) -> Result<(), Fail> {
        if let Some(why) = rest.over {
            self.close();
            return Err(why);
        }
        let mut raw = [0u8; 16 * 1024];
        // Without the lock, so that others can write meanwhile.
        let n = (&self.tcp).read(&mut raw).unwrap_or(0);
        if n == 0 {
            rest.over = Some(Fail::Ended);
            return Err(self.end());
        }
        let mut tls = lock(&self.tls);
        let mut raw = &raw[..n];
        while !raw.is_empty() && rest.over.is_none() {
            tls.read_tls(&mut raw)?;
            // What came before the end still counts.
            rest.over = match tls.process_new_packets() {
                Ok(_) => None,
                Err(rustls::Error::AlertReceived(_)) => Some(Fail::Refused),
                Err(_) => Some(Fail::Ended),
            };
            let mut plain = [0u8; 16 * 1024];
            loop {
                match tls.reader().read(&mut plain) {
                    Ok(n) if n > 0 => rest.bytes.extend_from_slice(&plain[..n]),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    _ => {
                        rest.over.get_or_insert(Fail::Ended);
                        break;
                    }
                }
            }
        }
        if rest.over.is_none() {
            self.flush(&mut tls)?;
        }
        Ok(())
    }
    fn end(&self) -> Fail {
        self.close();
        Fail::Ended
    }
    /// How long `hear` waits at most.
    pub fn patience(&self, time: Option<Duration>) {
        let _ = self.tcp.set_read_timeout(time);
    }
    /// How long a write waits at most, too.
    pub fn patience_both(&self, time: Duration) {
        self.patience(Some(time));
        let _ = self.tcp.set_write_timeout(Some(time));
    }
    /// The end after a last word, which the other side still gets to read: hanging up on what it is sending would take it away.
    pub fn bye(&self) {
        {
            let mut tls = lock(&self.tls);
            tls.send_close_notify();
            let _ = self.flush(&mut tls);
        }
        let _ = self.tcp.shutdown(Shutdown::Write);
        self.patience(Some(Duration::from_millis(500)));
        let until = Instant::now() + Duration::from_secs(2);
        let mut raw = [0u8; 16 * 1024];
        while Instant::now() < until && (&self.tcp).read(&mut raw).is_ok_and(|n| n > 0) {}
        self.close();
    }
    /// From any thread. Whoever reads hears it as the end.
    pub fn close(&self) {
        let _ = self.tcp.shutdown(Shutdown::Both);
        // That is for reads that begin from now on. One that is waiting already would go on until a phone that is not there any more
        // has hung up, too.
        // SAFETY: the socket is open for as long as we are.
        let _ = unsafe { CancelIoEx(HANDLE(self.tcp.as_raw_socket() as *mut _), None) };
    }
}

fn why(e: &io::Error) -> Fail {
    match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::AlertReceived(_)) => Fail::Refused,
        Some(_) => Fail::Stranger,
        None => Fail::Ended,
    }
}

/// Lets Windows ask the phone after five quiet minutes whether it is still there, and give up when for some time nothing is
/// confirmed. The phone answers this without the app; each time wakes it for a moment, so it is not done more often.
fn find_out(tcp: &TcpStream) {
    let s = SOCKET(tcp.as_raw_socket() as usize);
    let set = |level: i32, name: i32, value: u32| {
        // SAFETY: the socket is open, and Windows copies the four bytes.
        unsafe { setsockopt(s, level, name, Some(&value.to_ne_bytes())) };
    };
    set(SOL_SOCKET, SO_KEEPALIVE, 1);
    set(IPPROTO_TCP.0, TCP_KEEPIDLE, 300);
    set(IPPROTO_TCP.0, TCP_KEEPINTVL, 5);
    set(IPPROTO_TCP.0, TCP_KEEPCNT, 6);
    set(IPPROTO_TCP.0, TCP_MAXRT, 30);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn certificates_differ_and_are_known_by_their_print() {
        let (a, b) = (identity().unwrap(), identity().unwrap());
        assert_ne!(print(&a.certificate), print(&b.certificate));
        assert_eq!(print(&a.certificate).len(), 64);
        assert!(!format!("{a:?}").contains('1'));
    }
}
