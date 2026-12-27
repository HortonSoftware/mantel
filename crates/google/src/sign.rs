//! Signing in as a program on the desktop: the browser of the person, an answer on 127.0.0.1, PKCE and a state.
//! After <https://developers.google.com/identity/protocols/oauth2/native-app>.

use crate::api::{outcome, Fail};
use crate::http::{escape, query, read_query, Method, Request, Web};
use crate::keep::{random, Secret};
use crate::when::DAY;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

/// Where Google is. Tests have one of their own.
#[derive(Clone, Debug)]
pub struct Places {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub calendar: String,
    pub tasks: String,
    pub mail: String,
}

impl Places {
    pub fn google() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            calendar: "https://www.googleapis.com/calendar/v3".into(),
            tasks: "https://tasks.googleapis.com/tasks/v1".into(),
            mail: "https://gmail.googleapis.com/gmail/v1".into(),
        }
    }
    /// All of it on this computer.
    pub fn local(port: u16) -> Self {
        let at = |p: &str| format!("http://127.0.0.1:{port}{p}");
        Self { auth: at("/auth"), token: at("/token"), revoke: at("/revoke"), calendar: at("/calendar/v3"), tasks: at("/tasks/v1"), mail: at("/gmail/v1") }
    }
}

/// The project of the person. For a program on the desktop Google does not count the second part as a secret, but it stays out of sight all the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub secret: Secret,
}

impl Client {
    pub fn new(id: &str, secret: &str) -> Result<Client, &'static str> {
        let (id, secret) = (id.trim(), secret.trim());
        let fine = |s: &str| !s.is_empty() && s.len() <= 512 && s.bytes().all(|b| b.is_ascii_graphic());
        if !fine(id) || !id.ends_with(".apps.googleusercontent.com") {
            return Err("A client ID ends with .apps.googleusercontent.com.");
        }
        if !fine(secret) {
            return Err("The client secret is missing.");
        }
        Ok(Client { id: id.into(), secret: Secret::new(secret) })
    }
    /// The file that Google offers to download, as text.
    pub fn from_file(text: &str) -> Option<(String, String)> {
        let v: Value = serde_json::from_str(text).ok()?;
        let of = v.get("installed")?;
        Some((of["client_id"].as_str()?.into(), of["client_secret"].as_str()?.into()))
    }
}

pub const CALENDAR: &str = "https://www.googleapis.com/auth/calendar.events";
/// Which calendars there are. Without it there is only the main one.
pub const CALENDARS: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly";
pub const TASKS: &str = "https://www.googleapis.com/auth/tasks";
/// The least that can mark as read and archive.
pub const MAIL: &str = "https://www.googleapis.com/auth/gmail.modify";

/// What the person has allowed. Google lets them untick each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    pub calendar: bool,
    pub calendars: bool,
    pub tasks: bool,
    pub mail: bool,
}

impl Allowed {
    pub fn read(scope: &str) -> Allowed {
        let has = |s: &str| scope.split(' ').any(|w| w == s);
        Allowed { calendar: has(CALENDAR), calendars: has(CALENDARS), tasks: has(TASKS), mail: has(MAIL) }
    }
    pub fn any(self) -> bool {
        self.calendar || self.tasks || self.mail
    }
}

/// Lies on the disk. The token that opens doors for an hour does not.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub refresh: Secret,
    pub allowed: Allowed,
}

/// Good for about an hour, and only kept in memory.
#[derive(Clone, Debug)]
pub struct Access {
    pub token: Secret,
    pub until: u64,
}

/// Why nobody is signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The person said no, or allowed nothing of it.
    NotAllowed,
    Cancelled,
    /// Nobody answered in the browser. Google also shows some mistakes only there.
    TimedOut,
    /// Google does not know the project any more, or the secret is wrong.
    BadClient,
    Unreachable,
    /// Something else that Google said.
    Failed,
    /// Nothing can be listened to or written here.
    Local,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::NotAllowed => "not_allowed",
            Refusal::Cancelled => "cancelled",
            Refusal::TimedOut => "timed_out",
            Refusal::BadClient => "bad_client",
            Refusal::Unreachable => "unreachable",
            Refusal::Failed => "google",
            Refusal::Local => "local",
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Refusal::NotAllowed => "Nothing was allowed, so nobody is signed in.",
            Refusal::Cancelled => "The sign-in was cancelled.",
            Refusal::TimedOut => "The browser did not come back. Try again.",
            Refusal::BadClient => "Google does not know this client ID and secret.",
            Refusal::Unreachable => "Google cannot be reached.",
            Refusal::Failed => "Google refused the sign-in. Try again.",
            Refusal::Local => "The sign-in could not be prepared on this computer.",
        }
    }
}

impl From<Fail> for Refusal {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Unreachable | Fail::Lost => Refusal::Unreachable,
            Fail::BadClient => Refusal::BadClient,
            _ => Refusal::Failed,
        }
    }
}

fn sha256(bytes: &[u8]) -> io::Result<[u8; 32]> {
    let mut out = [0u8; 32];
    // SAFETY: both buffers are ours and outlive the call.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) }.ok()?;
    Ok(out)
}

/// Base64 for addresses, without the signs at its end.
fn base64url(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        for i in 0..=three.len() {
            out.push(SIGNS[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

/// What goes ahead of the verifier. Only who has the one can show the other.
pub fn challenge(verifier: &str) -> io::Result<String> {
    Ok(base64url(&sha256(verifier.as_bytes())?))
}

type Heard = Result<String, Refusal>;

/// A sign-in that waits for the browser.
pub struct Ask {
    pub url: String,
    listener: TcpListener,
    at: SocketAddr,
    state: String,
    verifier: String,
    redirect: String,
    tell: Sender<Heard>,
    heard: Receiver<Heard>,
}

/// Ends the wait from elsewhere.
#[derive(Clone)]
pub struct Cancel(Sender<Heard>, u16);
impl Cancel {
    pub fn cancel(&self) {
        let _ = self.0.send(Err(Refusal::Cancelled));
    }
    /// Of the same sign-in. Two that wait have different ports.
    pub fn same(&self, other: &Cancel) -> bool {
        self.1 == other.1
    }
}

/// What the browser brought, to be changed into tokens once.
pub struct Code {
    code: String,
    verifier: String,
    redirect: String,
}

impl Ask {
    pub fn new(places: &Places, client: &Client) -> io::Result<Ask> {
        // Only this computer can reach it, and Windows chooses a port that is free.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let at = listener.local_addr()?;
        let (state, verifier) = (base64url(&random::<32>()?), base64url(&random::<32>()?));
        let redirect = format!("http://127.0.0.1:{}", at.port());
        let q = query(&[
            ("client_id", &client.id),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
            ("scope", &[CALENDAR, CALENDARS, TASKS, MAIL].join(" ")),
            ("code_challenge", &challenge(&verifier)?),
            ("code_challenge_method", "S256"),
            ("state", &state),
        ]);
        let (tell, heard) = channel();
        Ok(Ask { url: format!("{}?{q}", places.auth), listener, at, state, verifier, redirect, tell, heard })
    }

    pub fn canceller(&self) -> Cancel {
        Cancel(self.tell.clone(), self.at.port())
    }

    /// Sleeps until the browser comes back.
    pub fn wait(self, within: Duration) -> Result<Code, Refusal> {
        let over = Arc::new(AtomicBool::new(false));
        let (done, listener, tell, state) = (over.clone(), self.listener, self.tell, self.state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if done.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                // Browsers open connections ahead and leave them empty, so none may hold up the others.
                let (tell, state) = (tell.clone(), state.clone());
                std::thread::spawn(move || {
                    if let Some(heard) = visit(stream, &state) {
                        let _ = tell.send(heard);
                    }
                });
            }
        });
        let heard = self.heard.recv_timeout(within);
        over.store(true, Ordering::SeqCst);
        // Wakes the thread that listens, and with it the port is free.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_secs(1));
        match heard {
            Ok(Ok(code)) => Ok(Code { code, verifier: self.verifier, redirect: self.redirect }),
            Ok(Err(why)) => Err(why),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Err(Refusal::TimedOut),
        }
    }
}

/// One visit of a browser, or of anybody else on this computer: only somebody with our state counts.
fn visit(mut stream: TcpStream, state: &str) -> Option<Heard> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut head = Vec::new();
    let mut part = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut part) {
            Ok(n) if n > 0 && head.len() < 16 * 1024 => head.extend_from_slice(&part[..n]),
            _ => return None,
        }
    }
    let line = head.split(|b| *b == b'\r').next().and_then(|l| std::str::from_utf8(l).ok()).unwrap_or("");
    let fields = line.strip_prefix("GET /?").and_then(|l| l.split(' ').next()).map(read_query).unwrap_or_default();
    let field = |name: &str| fields.iter().find(|f| f.0 == name).map(|f| f.1.as_str());
    let heard = if field("state") != Some(state) {
        None
    } else {
        match (field("code"), field("error")) {
            (Some(code), None) if !code.is_empty() => Some(Ok(code.to_string())),
            (_, Some("access_denied")) => Some(Err(Refusal::NotAllowed)),
            _ => Some(Err(Refusal::Failed)),
        }
    };
    let (status, text) = match heard {
        Some(Ok(_)) => ("200 OK", "Mantel has the answer. You can close this page."),
        Some(Err(_)) => ("200 OK", "Mantel was not signed in. You can close this page."),
        None => ("404 Not Found", "There is nothing here."),
    };
    let page = format!("<!doctype html><meta charset=utf-8><title>Mantel</title><body style=\"font:16px system-ui;margin:4em\">{text}");
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(page.as_bytes()));
    heard
}

fn form(url: &str, pairs: &[(&str, &str)]) -> Request {
    Request { method: Method::Post, url: url.into(), headers: vec![("Content-Type", "application/x-www-form-urlencoded".into())], body: query(pairs).into_bytes() }
}

fn ask_token(web: &dyn Web, places: &Places, pairs: &[(&str, &str)], now: u64) -> Result<(Value, Access), Fail> {
    let v = outcome(web.send(&form(&places.token, pairs)), now)?;
    let token = v["access_token"].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic())).ok_or(Fail::Odd)?;
    let seconds = v["expires_in"].as_u64().unwrap_or(3600);
    let access = Access { token: Secret::new(token), until: now + (seconds * 1000).min(DAY) };
    Ok((v, access))
}

/// Changes what the browser brought into tokens.
pub fn exchange(web: &dyn Web, places: &Places, client: &Client, code: Code, now: u64) -> Result<(Account, Access), Refusal> {
    let pairs = [
        ("client_id", client.id.as_str()),
        ("client_secret", client.secret.show()),
        ("code", &code.code),
        ("code_verifier", &code.verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &code.redirect),
    ];
    let (v, access) = ask_token(web, places, &pairs, now)?;
    let allowed = Allowed::read(v["scope"].as_str().unwrap_or(""));
    if !allowed.any() {
        return Err(Refusal::NotAllowed);
    }
    let refresh = v["refresh_token"].as_str().filter(|t| !t.is_empty()).ok_or(Refusal::Failed)?;
    Ok((Account { refresh: Secret::new(refresh), allowed }, access))
}

/// A new token for the next hour. With it may come a new one for the time after.
pub fn renew(web: &dyn Web, places: &Places, client: &Client, refresh: &Secret, now: u64) -> Result<(Access, Option<Secret>), Fail> {
    let pairs = [("client_id", client.id.as_str()), ("client_secret", client.secret.show()), ("refresh_token", refresh.show()), ("grant_type", "refresh_token")];
    let (v, access) = ask_token(web, places, &pairs, now)?;
    Ok((access, v["refresh_token"].as_str().filter(|t| !t.is_empty()).map(Secret::new)))
}

/// Google forgets the sign-in. True if it surely has, also if it had before.
pub fn revoke(web: &dyn Web, places: &Places, refresh: &Secret) -> bool {
    match outcome(web.send(&form(&places.revoke, &[("token", refresh.show())])), 0) {
        Ok(_) | Err(Fail::Odd) => true,
        Err(Fail::Refused(400, reason)) => reason == "invalid_token",
        Err(_) => false,
    }
}

/// The page of an event, a task or a mail. What Google sends as an address is only opened if it leads to Google.
pub fn is_google(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let plain = url.bytes().all(|b| b.is_ascii_graphic() && !b"\"'<>\\^`{|}".contains(&b));
    plain && (host == "google.com" || host.ends_with(".google.com"))
}

pub fn mail_page(owner: Option<&str>, thread: &str) -> String {
    let who = owner.map(|o| format!("?authuser={}", escape(o))).unwrap_or_default();
    format!("https://mail.google.com/mail/{who}#all/{}", escape(thread))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_the_one_of_the_standard() {
        // The example in RFC 7636, appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(base64url(b"a"), "YQ");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn a_client_is_read_from_the_file_of_google() {
        let text = r#"{"installed":{"client_id":"1-made-up.apps.googleusercontent.com","client_secret":"made-up","redirect_uris":["http://localhost"]}}"#;
        let (id, secret) = Client::from_file(text).unwrap();
        assert!(Client::new(&format!(" {id}\n"), &secret).is_ok());
        assert!(Client::from_file(&text.replace("installed", "web")).is_none(), "only a client for the desktop may come back to 127.0.0.1");
        assert!(Client::new("someone@example.com", "x").is_err());
        assert!(Client::new(&id, " ").is_err());
    }

    #[test]
    fn only_pages_of_google_are_opened() {
        assert!(is_google("https://www.google.com/calendar/event?eid=abc"));
        assert!(is_google(&mail_page(Some("sam@example.com"), "17f")));
        for url in ["http://www.google.com/", "https://google.com.example.com/", "https://notgoogle.com/", "https://www.google.com@example.com/", "https://www.google.com/\" & calc", "file:///c:/x"] {
            assert!(!is_google(url), "{url}");
        }
    }
}
