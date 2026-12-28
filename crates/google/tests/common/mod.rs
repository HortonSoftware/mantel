//! A made-up Google on 127.0.0.1, and an engine that talks to it through the real WinHTTP. Time is a number that the tests
//! set, so nothing waits for a clock.
#![allow(dead_code)]

use mantel_google::alarm::Alarm;
use mantel_google::engine::{Engine, World};
use mantel_google::http::{read_query, Method, Request, Web, WinHttp};
use mantel_google::module::run_by;
use mantel_google::pictures::{self, Picture, Refused};
use mantel_google::sign::{challenge, Places};
use mantel_google::when::{now, read_time, write_time, Zone};
use mantel_protocol::item::{self, Item, Items, Notice, Part, Row, Section};
use mantel_protocol::{json, Hub, Manifest, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const CLIENT: &str = "1-made-up.apps.googleusercontent.com";
pub const SECRET: &str = "made-up-secret";
pub const OWNER: &str = "robin@example.com";
pub const ALL: &str =
    "https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/tasks https://www.googleapis.com/auth/gmail.modify";

pub enum How {
    /// This instead of doing it.
    Say(u16, Vec<(&'static str, String)>, Value),
    /// Does it, and the answer is lost.
    DoAndLose,
    /// The request is lost.
    Lose,
    /// Does it, and answers so many milliseconds later.
    Slow(u64),
}
pub struct Fault {
    pub method: &'static str,
    /// A part of the path and query.
    pub path: &'static str,
    pub how: How,
}

pub struct Mail {
    pub thread: String,
    pub labels: BTreeSet<String>,
    pub subject: String,
    pub time: u64,
    pub from: String,
    /// What is in it: a part with parts.
    pub payload: Value,
}

/// A part of a mail with this in it.
pub fn part(kind: &str, text: &str) -> Value {
    json!({ "mimeType": kind, "filename": "", "headers": [], "body": { "data": encoded(text.as_bytes()) } })
}
/// As Gmail writes bytes.
pub fn encoded(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let sign = |c: &[u8]| {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        (0..=c.len()).map(move |i| SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char).collect::<String>()
    };
    bytes.chunks(3).map(sign).collect()
}

pub struct Google {
    pub now: Arc<AtomicU64>,
    pub owner: String,
    /// Counts every change of anything.
    pub version: u64,
    pub scope: String,
    /// Of the sign-in that is under way.
    code: Option<(String, String, String)>,
    pub refresh: BTreeSet<String>,
    pub access: BTreeSet<String>,
    given: u64,
    pub events: BTreeMap<String, (u64, Value)>,
    /// Besides the main one. An event with the id of one of them as its `calendar` is in there.
    pub calendars: Vec<Value>,
    /// Sync tokens below this are too old.
    pub events_from: u64,
    pub tasks: BTreeMap<String, Value>,
    pub mails: BTreeMap<String, Mail>,
    pub history: Vec<(u64, Value)>,
    pub history_from: u64,
    pub page: usize,
    /// The same for lists of mails.
    pub mail_page: usize,
    pub faults: VecDeque<Fault>,
    /// "GET /path?query" of everything that was asked.
    pub log: Vec<String>,
    /// Slow answers that are under way.
    pub slow: usize,
    /// What is kept apart from its mail.
    pub apart: BTreeMap<String, Vec<u8>>,
    /// Pictures in the web. In the log they are "WEB address".
    pub web: BTreeMap<String, Vec<u8>>,
}

type Reply = (u16, Value);

impl Google {
    fn next(&mut self) -> u64 {
        self.version += 1;
        self.version
    }
    fn stamp(&self) -> String {
        write_time(self.now.load(Ordering::SeqCst))
    }

    // --- what somebody does elsewhere ---

    /// Times of today, such as "16:00".
    pub fn event(&mut self, id: &str, title: &str, from: &str, to: &str) {
        let at = |t: &str| json!({ "dateTime": format!("2026-12-27T{t}:00Z") });
        self.put_event(id, json!({ "summary": title, "start": at(from), "end": at(to), "status": "confirmed", "reminders": { "useDefault": true }, "htmlLink": format!("https://www.google.com/calendar/event?eid={id}") }));
    }
    pub fn put_event(&mut self, id: &str, change: Value) {
        let v = self.next();
        let e = self.events.entry(id.into()).or_insert((0, json!({ "id": id })));
        mantel_protocol::events::apply(&mut e.1, &change);
        e.1["etag"] = json!(format!("\"{v}\""));
        e.0 = v;
    }
    pub fn put_task(&mut self, id: &str, change: Value) {
        let (v, stamp) = (self.next(), self.stamp());
        let t = self.tasks.entry(id.into()).or_insert(json!({ "id": id, "status": "needsAction" }));
        mantel_protocol::events::apply(t, &change);
        t["updated"] = json!(stamp);
        t["etag"] = json!(format!("\"{v}\""));
    }
    pub fn mail(&mut self, id: &str, subject: &str) {
        self.reply(id, &format!("t-{id}"), subject);
    }
    /// A mail in a conversation.
    pub fn reply(&mut self, id: &str, thread: &str, subject: &str) {
        let v = self.next();
        let labels = ["INBOX", "UNREAD"].map(String::from).into();
        self.mails.insert(
            id.into(),
            Mail { thread: thread.into(), labels, subject: subject.into(), time: self.now.load(Ordering::SeqCst), from: "\"Sam Reed\" <sam@example.com>".into(), payload: Value::Null },
        );
        self.history.push((v, json!({ "id": v.to_string(), "messagesAdded": [{ "message": { "id": id, "threadId": thread } }] })));
    }
    /// The same, with something in it.
    pub fn write(&mut self, id: &str, thread: &str, from: &str, payload: Value) {
        self.reply(id, thread, "Harbour plan");
        let m = self.mails.get_mut(id).unwrap();
        (m.from, m.payload) = (from.into(), payload);
    }
    pub fn label(&mut self, id: &str, add: &[&str], remove: &[&str]) {
        let v = self.next();
        let m = self.mails.get_mut(id).unwrap();
        m.labels.extend(add.iter().map(|l| l.to_string()));
        m.labels.retain(|l| !remove.contains(&l.as_str()));
        self.history.push((v, json!({ "id": v.to_string(), "labelsRemoved": [{ "message": { "id": id }, "labelIds": remove }], "labelsAdded": [{ "message": { "id": id }, "labelIds": add }] })));
    }
    pub fn unread(&self, id: &str) -> bool {
        self.mails[id].labels.contains("UNREAD")
    }

    pub fn fault(&mut self, method: &'static str, path: &'static str, how: How) {
        self.faults.push_back(Fault { method, path, how });
    }
    pub fn error(&mut self, method: &'static str, path: &'static str, status: u16, reason: &str) {
        self.fault(method, path, How::Say(status, vec![], json!({ "error": { "code": status, "errors": [{ "reason": reason }] } })));
    }
    /// How often something was asked since the last time.
    pub fn count(&self, start: &str) -> usize {
        self.log.iter().filter(|l| l.starts_with(start)).count()
    }

    fn message(&self, id: &str, format: Option<&str>) -> Value {
        let m = &self.mails[id];
        let mut v = json!({ "id": id, "threadId": m.thread, "labelIds": m.labels, "internalDate": m.time.to_string(), "snippet": "Tides &amp; boats" });
        if format != Some("minimal") {
            v["payload"] = json!({ "headers": [{ "name": "From", "value": m.from }, { "name": "Subject", "value": m.subject }] });
        }
        if format == Some("full") {
            mantel_protocol::events::apply(&mut v["payload"], &m.payload);
            v["payload"]["headers"] = json!([{ "name": "From", "value": m.from }, { "name": "Subject", "value": m.subject }]);
        }
        v
    }

    // --- the interface ---

    fn answer(&mut self, method: &str, path: &str, q: &[(String, String)], head: &str, body: &[u8]) -> Reply {
        let get = |k: &str| q.iter().find(|p| p.0 == k).map(|p| p.1.as_str());
        let error = |status: u16, reason: &str| (status, json!({ "error": { "code": status, "errors": [{ "reason": reason }] } }));
        if path == "/token" || path == "/revoke" {
            return self.token(path, &read_query(std::str::from_utf8(body).unwrap()));
        }
        let header = |name: &str| head.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1));
        if !header("authorization").and_then(|h| h.strip_prefix("Bearer ")).is_some_and(|t| self.access.contains(t)) {
            return error(401, "authError");
        }
        let body: Value = if body.is_empty() { Value::Null } else { serde_json::from_slice(body).unwrap() };
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        // Pages of so many, with the place of the next as the token.
        let size = self.page;
        let page = |all: Vec<Value>, name: &str| {
            let from: usize = get("pageToken").map_or(0, |t| t.parse().unwrap());
            let mut v = json!({ name: all.iter().skip(from).take(size).cloned().collect::<Vec<_>>() });
            let last = from + size >= all.len();
            if !last {
                v["nextPageToken"] = json!((from + size).to_string());
            }
            (v, last)
        };
        match (method, &parts[..]) {
            ("GET", ["gmail", "v1", "users", "me", "profile"]) => (200, json!({ "emailAddress": self.owner, "historyId": self.version.to_string() })),
            ("GET", ["gmail", "v1", "users", "me", "history"]) => {
                let from: u64 = get("startHistoryId").unwrap().parse().unwrap();
                if from < self.history_from {
                    return error(404, "notFound");
                }
                let mut v = page(self.history.iter().filter(|h| h.0 > from).map(|h| h.1.clone()).collect(), "history").0;
                v["historyId"] = json!(self.version.to_string());
                (200, v)
            }
            ("GET", ["gmail", "v1", "users", "me", "labels", "INBOX"]) => {
                let n = self.mails.values().filter(|m| m.labels.contains("INBOX") && m.labels.contains("UNREAD")).count();
                (200, json!({ "id": "INBOX", "messagesUnread": n }))
            }
            ("GET", ["gmail", "v1", "users", "me", "messages"]) => {
                let want: Vec<&str> = q.iter().filter(|p| p.0 == "labelIds").map(|p| p.1.as_str()).collect();
                let mut all: Vec<_> = self.mails.iter().filter(|m| want.iter().all(|l| m.1.labels.contains(*l))).collect();
                all.sort_by_key(|m| std::cmp::Reverse(m.1.time));
                let most: usize = get("maxResults").unwrap().parse().unwrap();
                let (from, size) = (get("pageToken").map_or(0, |t| t.parse().unwrap()), most.min(self.mail_page));
                let mut v = json!({ "messages": all.iter().skip(from).take(size).map(|m| json!({ "id": m.0, "threadId": m.1.thread })).collect::<Vec<_>>() });
                if from + size < all.len() {
                    v["nextPageToken"] = json!((from + size).to_string());
                }
                (200, v)
            }
            ("GET", ["gmail", "v1", "users", "me", "messages", id]) => match self.mails.contains_key(*id) {
                false => error(404, "notFound"),
                true => (200, self.message(id, get("format"))),
            },
            ("GET", ["gmail", "v1", "users", "me", "messages", _, "attachments", id]) => match self.apart.get(*id) {
                None => error(404, "notFound"),
                Some(b) => (200, json!({ "size": b.len(), "data": encoded(b) })),
            },
            ("GET", ["gmail", "v1", "users", "me", "threads", id]) => {
                let all: Vec<Value> = self.mails.iter().filter(|m| m.1.thread == *id).map(|m| self.message(m.0, get("format"))).collect();
                if all.is_empty() {
                    return error(404, "notFound");
                }
                (200, json!({ "id": id, "messages": all }))
            }
            ("POST", ["gmail", "v1", "users", "me", "messages", "batchModify"]) => {
                let list = |k: &str| body[k].as_array().into_iter().flatten().map(|v| v.as_str().unwrap()).collect::<Vec<_>>();
                list("ids").iter().for_each(|i| self.label(i, &list("addLabelIds"), &list("removeLabelIds")));
                (204, Value::Null)
            }
            ("POST", ["gmail", "v1", "users", "me", kind @ ("messages" | "threads"), id, "modify"]) => {
                let ids: Vec<String> = self.mails.iter().filter(|m| if *kind == "messages" { m.0 == id } else { m.1.thread == *id }).map(|m| m.0.clone()).collect();
                if ids.is_empty() {
                    return error(404, "notFound");
                }
                let list = |k: &str| body[k].as_array().into_iter().flatten().map(|v| v.as_str().unwrap()).collect::<Vec<_>>();
                ids.iter().for_each(|i| self.label(i, &list("addLabelIds"), &list("removeLabelIds")));
                (200, json!({ "id": id }))
            }
            ("GET", ["tasks", "v1", "users", "@me", "lists"]) => (200, json!({ "items": [{ "id": "list-1", "title": "My tasks" }] })),
            ("GET", ["tasks", "v1", "lists", "list-1", "tasks"]) => {
                let yes = |k: &str, or: bool| get(k).map_or(or, |v| v == "true");
                let since = get("updatedMin").map_or(0, |t| read_time(t).unwrap());
                let shown = |t: &&Value| {
                    let done = t["status"] == "completed";
                    // Those that were ticked in the app of Google are hidden as well.
                    (yes("showDeleted", false) || t["deleted"] != true)
                        && (!done || (yes("showCompleted", true) && yes("showHidden", false)))
                        && read_time(t["updated"].as_str().unwrap()).unwrap() >= since
                };
                (200, page(self.tasks.values().filter(shown).cloned().collect(), "items").0)
            }
            ("POST", ["tasks", "v1", "lists", "list-1", "tasks"]) => {
                let id = format!("task-{}", self.version + 1);
                self.put_task(&id, body);
                (200, self.tasks[&id].clone())
            }
            (_, ["tasks", "v1", "lists", "list-1", "tasks", id]) => {
                if !self.tasks.contains_key(*id) {
                    return error(404, "notFound");
                }
                match method {
                    "PATCH" => self.put_task(id, body),
                    "DELETE" => self.put_task(id, json!({ "deleted": true })),
                    _ => {}
                }
                if method == "DELETE" {
                    (204, Value::Null)
                } else {
                    (200, self.tasks[*id].clone())
                }
            }
            ("GET", ["calendar", "v3", "users", "me", "calendarList"]) => {
                let mut all = vec![
                    json!({ "id": OWNER, "summary": OWNER, "primary": true, "accessRole": "owner", "defaultReminders": [{ "method": "popup", "minutes": 10 }, { "method": "email", "minutes": 60 }] }),
                    json!({ "id": "hidden@example.com", "accessRole": "reader" }),
                ];
                all.extend(self.calendars.iter().cloned());
                (200, json!({ "items": all }))
            }
            ("GET", ["calendar", "v3", "users", "me", "calendarList", "primary"]) => (200, json!({ "id": self.owner })),
            ("GET", ["calendar", "v3", "calendars", calendar, "events"]) => {
                let here = |e: &&(u64, Value)| e.1["calendar"].as_str().map_or(!self.calendars.iter().any(|c| c["id"] == *calendar), |c| c == *calendar);
                let all: Vec<Value> = match get("syncToken") {
                    Some(t) => {
                        // Google refuses these together.
                        if get("timeMin").or(get("timeMax")).is_some() {
                            return error(400, "badRequest");
                        }
                        let from: u64 = t.parse().unwrap();
                        if from < self.events_from {
                            return error(410, "fullSyncRequired");
                        }
                        self.events.values().filter(here).filter(|e| e.0 > from).map(|e| e.1.clone()).collect()
                    }
                    None => {
                        assert!(get("timeMin").is_some() && get("timeMax").is_some());
                        self.events.values().filter(here).filter(|e| e.1["status"] != "cancelled").map(|e| e.1.clone()).collect()
                    }
                };
                let (mut v, last) = page(all, "items");
                if last {
                    v["nextSyncToken"] = json!(self.version.to_string());
                }
                (200, v)
            }
            ("POST", ["calendar", "v3", "calendars", _, "events"]) => {
                assert_eq!(get("sendUpdates"), Some("none"));
                let id = body["id"].as_str().unwrap().to_string();
                assert!(id.len() >= 5 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'v')), "Google takes only these letters");
                if self.events.contains_key(&id) {
                    return error(409, "duplicate");
                }
                self.put_event(&id, body);
                (200, self.events[&id].1.clone())
            }
            (_, ["calendar", "v3", "calendars", _, "events", id]) => {
                let Some(e) = self.events.get(*id) else { return error(404, "notFound") };
                if method != "GET" {
                    if e.1["status"] == "cancelled" {
                        return error(410, "deleted");
                    }
                    if header("if-match").is_some_and(|m| e.1["etag"] != m) {
                        return error(412, "conditionNotMet");
                    }
                    self.put_event(id, if method == "DELETE" { json!({ "status": "cancelled" }) } else { body });
                    if method == "DELETE" {
                        return (204, Value::Null);
                    }
                }
                (200, self.events[*id].1.clone())
            }
            _ => panic!("the engine asked for something that Google does not have: {method} {path}"),
        }
    }

    fn token(&mut self, path: &str, form: &[(String, String)]) -> Reply {
        let get = |k: &str| form.iter().find(|p| p.0 == k).map_or("", |p| p.1.as_str());
        if path == "/revoke" {
            // With the one all others go, too.
            return if self.refresh.remove(get("token")) {
                self.access.clear();
                (200, json!({}))
            } else {
                (400, json!({ "error": "invalid_token" }))
            };
        }
        if (get("client_id"), get("client_secret")) != (CLIENT, SECRET) {
            return (401, json!({ "error": "invalid_client", "error_description": "words" }));
        }
        self.given += 1;
        let (access, refresh) = (format!("access-{}", self.given), format!("refresh-{}", self.given));
        let mut v = json!({ "access_token": access, "expires_in": 3599, "scope": self.scope, "token_type": "Bearer" });
        match get("grant_type") {
            "authorization_code" => {
                // A code is good for one time.
                let Some((code, chal, redirect)) = self.code.take() else { return (400, json!({ "error": "invalid_grant" })) };
                if get("code") != code || challenge(get("code_verifier")).unwrap() != chal || get("redirect_uri") != redirect {
                    return (400, json!({ "error": "invalid_grant" }));
                }
                self.refresh.insert(refresh.clone());
                v["refresh_token"] = json!(refresh);
            }
            _ if !self.refresh.contains(get("refresh_token")) => return (400, json!({ "error": "invalid_grant", "error_description": "Token has been expired or revoked." })),
            _ => {}
        }
        self.access.insert(access);
        (200, v)
    }
}

fn serve(google: &Mutex<Google>, mut stream: TcpStream) {
    let (mut data, mut part) = (Vec::new(), [0u8; 4096]);
    let split = |d: &[u8]| d.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = loop {
        match stream.read(&mut part) {
            Ok(n) if n > 0 => data.extend_from_slice(&part[..n]),
            _ => return,
        }
        let Some(at) = split(&data) else { continue };
        let head = String::from_utf8(data[..at].to_vec()).unwrap();
        let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(|n| n.parse().unwrap())).unwrap_or(0);
        if data.len() >= at + 4 + length {
            break (head, data[at + 4..at + 4 + length].to_vec());
        }
    };
    let mut words = head.lines().next().unwrap().split(' ');
    let (method, url) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
    let (path, q) = url.split_once('?').unwrap_or((&url, ""));
    let path = read_query(&format!("x={}", path.replace('+', "%2B"))).remove(0).1;
    let mut g = google.lock().unwrap();
    g.log.push(format!("{method} {url}"));
    let fault = g.faults.iter().position(|f| f.method == method && url.contains(f.path)).and_then(|i| g.faults.remove(i));
    let (status, headers, body) = match fault.map(|f| f.how) {
        Some(How::Lose) => return,
        Some(How::Say(s, h, v)) => (s, h, v),
        how => {
            let (s, v) = g.answer(&method, &path, &read_query(q), &head, &body);
            match how {
                Some(How::Slow(ms)) => {
                    g.slow += 1;
                    drop(g);
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    g = google.lock().unwrap();
                    g.slow -= 1;
                }
                Some(_) => return,
                None => {}
            }
            (s, vec![], v)
        }
    };
    drop(g);
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let more: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{more}Connection: close\r\n\r\n{body}", body.len());
}

/// What the person does in the browser.
#[derive(Clone, Copy, PartialEq)]
pub enum Person {
    Agrees,
    Refuses,
    /// Closes the page.
    Leaves,
    /// Somebody else on this computer knocks first, and then the person agrees.
    AgreesAfterAStranger,
}

pub struct Test {
    pub google: Arc<Mutex<Google>>,
    pub places: Places,
    pub now: Arc<AtomicU64>,
    pub engine: Arc<Engine>,
    pub folder: PathBuf,
    pub person: Arc<Mutex<Person>>,
    pub opened: Arc<Mutex<Vec<String>>>,
}

fn browser(url: &str, google: &Arc<Mutex<Google>>, person: Person) {
    let q = read_query(url.split_once('?').unwrap().1);
    let get = |k: &str| q.iter().find(|p| p.0 == k).unwrap().1.clone();
    let (redirect, state) = (get("redirect_uri"), get("state"));
    assert_eq!((get("response_type").as_str(), get("code_challenge_method").as_str(), get("client_id").as_str()), ("code", "S256", CLIENT));
    let visit = |tail: String| {
        let r = WinHttp::default().send(&Request { method: Method::Get, url: format!("{redirect}/?{tail}"), headers: vec![], body: vec![] }).unwrap();
        (r.status, String::from_utf8(r.body).unwrap())
    };
    match person {
        Person::Leaves => return,
        Person::Refuses => return drop(visit(format!("error=access_denied&state={state}"))),
        Person::AgreesAfterAStranger => {
            // An empty connection, as browsers open them ahead, must not hold up the others.
            let _idle = TcpStream::connect(redirect.strip_prefix("http://").unwrap()).unwrap();
            assert_eq!(visit("code=stolen&state=guessed".into()).0, 404);
            assert_eq!(visit("error=access_denied".into()).0, 404);
        }
        Person::Agrees => {}
    }
    google.lock().unwrap().code = Some(("4/made-up code".into(), get("code_challenge"), redirect.clone()));
    let (status, page) = visit(format!("state={state}&code=4%2Fmade-up%20code&scope=x"));
    assert!(status == 200 && page.contains("close this page") && !page.contains("made-up"));
}

impl Test {
    /// 27 December 2026, 3:00 PM in Greenwich, which is also where the test is.
    pub fn new(name: &str) -> Test {
        let now = Arc::new(AtomicU64::new(read_time("2026-12-27T15:00:00Z").unwrap()));
        let google = Google {
            now: now.clone(),
            owner: OWNER.into(),
            version: 100,
            scope: ALL.into(),
            code: None,
            refresh: BTreeSet::new(),
            access: BTreeSet::new(),
            given: 0,
            events: BTreeMap::new(),
            calendars: Vec::new(),
            events_from: 0,
            tasks: BTreeMap::new(),
            mails: BTreeMap::new(),
            history: Vec::new(),
            history_from: 0,
            page: 100,
            mail_page: 500,
            faults: VecDeque::new(),
            log: Vec::new(),
            slow: 0,
            apart: BTreeMap::new(),
            web: BTreeMap::new(),
        };
        let google = Arc::new(Mutex::new(google));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let places = Places::local(listener.local_addr().unwrap().port());
        let g = google.clone();
        // It ends with the test program.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let g = g.clone();
                std::thread::spawn(move || serve(&g, stream));
            }
        });
        let folder = std::env::temp_dir().join(format!("mantel-google-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let person = Arc::new(Mutex::new(Person::Agrees));
        let opened = Arc::default();
        let engine = Arc::new(Engine::new(world(&google, &places, &now, &folder, &person, &opened)));
        Test { google, places, now, engine, folder, person, opened }
    }
    /// Signed in, and everything looked at once.
    pub fn signed_in(name: &str) -> Test {
        let t = Test::new(name);
        t.engine.set_client(CLIENT, SECRET).unwrap();
        t.sign_in().unwrap();
        t
    }
    pub fn sign_in(&self) -> Result<(), mantel_google::sign::Refusal> {
        self.engine.sign_in(std::time::Duration::from_secs(20), |_| ())
    }
    /// The program ends without a word and is started again.
    pub fn restart(&mut self) {
        self.engine = Arc::new(Engine::new(self.world()));
    }
    fn world(&self) -> World {
        world(&self.google, &self.places, &self.now, &self.folder, &self.person, &self.opened)
    }
    /// Started again by the real clock and with the threads of the program, which end with the test program.
    pub fn live(&mut self) {
        self.now.store(now(), Ordering::SeqCst);
        let (alarm, clock) = (Arc::new(Alarm::new().unwrap()), Arc::new(Alarm::new().unwrap()));
        let (bell, both, wound) = (alarm.clone(), clock.clone(), clock.clone());
        let wake = move || {
            bell.ring();
            both.ring();
        };
        self.engine = Arc::new(Engine::new(World { now: Box::new(now), wake: Box::new(wake), wound: Box::new(move || wound.ring()), ..self.world() }));
        run_by(self.engine.clone(), alarm, clock);
    }
    /// Started again where nobody answers.
    pub fn unplugged(&mut self) {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        self.places = Places::local(port);
        self.restart();
    }
    pub fn g(&self) -> MutexGuard<'_, Google> {
        self.google.lock().unwrap()
    }
    // Each of these lets go of the lock at once, so that two of them fit into one line.
    pub fn count(&self, start: &str) -> usize {
        self.g().count(start)
    }
    pub fn asked(&self) -> usize {
        self.g().log.len()
    }
    pub fn unread(&self, id: &str) -> bool {
        self.g().unread(id)
    }
    pub fn task(&self, id: &str, field: &str) -> Value {
        self.g().tasks[id][field].clone()
    }
    pub fn events(&self) -> usize {
        self.g().events.len()
    }
    pub fn pass(&self, seconds: u64) {
        self.now.fetch_add(seconds * 1000, Ordering::SeqCst);
    }
    pub fn time(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
    /// So much later everything is due, and the engine takes a turn.
    pub fn later(&self, seconds: u64) -> Option<u64> {
        self.pass(seconds);
        self.engine.turn()
    }
    /// What the bar gets, checked against the manifest every time.
    pub fn items(&self) -> Items {
        let v = self.engine.world.hub.get("google/items").unwrap().1;
        let items: Items = serde_json::from_value((*v).clone()).unwrap();
        let (manifest, findings) = Manifest::read(mantel_google::module::MANIFEST).unwrap();
        assert!(findings.is_empty(), "{findings:?}");
        let found = item::check(&items, &manifest);
        assert!(found.is_empty(), "{found:?}");
        items
    }
    /// What the calendar of the bar gets.
    pub fn days(&self) -> mantel_protocol::days::Days {
        let v = self.engine.world.hub.get("google/days").unwrap().1;
        serde_json::from_value((*v).clone()).unwrap()
    }
    fn whole_panel(&self) -> Vec<Part> {
        match self.items().remove("panel") {
            Some(Item::Panel(p)) => p.parts,
            _ => panic!("no panel"),
        }
    }
    pub fn sections(&self) -> Vec<Section> {
        self.whole_panel().into_iter().filter_map(|p| if let Part::Section(s) = p { Some(s) } else { None }).collect()
    }
    /// The one that the panel is for.
    pub fn main(&self) -> Section {
        self.sections().into_iter().find(|s| s.main).expect("no main section")
    }
    /// What is in the panel, without the sections: first the day, then the mail.
    pub fn panel(&self) -> Vec<Part> {
        self.whole_panel().into_iter().rev().flat_map(|p| if let Part::Section(s) = p { s.parts } else { vec![p] }).collect()
    }
    /// The button with this label in the main section is clicked.
    pub fn click(&self, label: &str) -> Value {
        let press = self.main().parts.into_iter().find_map(|p| if let Part::Button { label: l, press, .. } = p { (l == label).then_some(press) } else { None });
        let Some(item::Press::Action(a)) = press else { panic!("no button {label}") };
        self.ok(&a.command, a.input)
    }
    /// The conversation is clicked, and its text is there when this returns.
    pub fn open(&self, id: &str) {
        self.ok("open_letter", json!({ "id": id }));
        self.engine.read_letter();
    }
    /// All that can be read of the open mails.
    pub fn text(&self) -> String {
        self.main().parts.into_iter().filter_map(|p| if let Part::Prose { text, .. } = p { Some(text) } else { None }).collect()
    }
    pub fn rows(&self) -> Vec<Row> {
        self.panel().into_iter().filter_map(|p| if let Part::Row(r) = p { Some(r) } else { None }).filter(|r| r.id != "account").collect()
    }
    pub fn titles(&self) -> Vec<String> {
        self.rows().into_iter().map(|r| r.title).collect()
    }
    pub fn notes(&self) -> Vec<String> {
        self.panel().into_iter().filter_map(|p| if let Part::Note { text, .. } = p { Some(text) } else { None }).collect()
    }
    pub fn island(&self) -> Vec<String> {
        match self.items().remove("island") {
            Some(Item::Island(i)) => i.parts.into_iter().filter_map(|p| if let Part::Text { text, .. } = p { Some(text) } else { None }).collect(),
            _ => panic!("no island"),
        }
    }
    pub fn notices(&self) -> BTreeMap<String, Notice> {
        self.items().into_iter().filter_map(|(id, i)| if let Item::Notice(n) = i { Some((id, n)) } else { None }).collect()
    }
    pub fn command(&self, name: &str, input: Value) -> mantel_protocol::Outcome {
        let (manifest, _) = Manifest::read(mantel_google::module::MANIFEST).unwrap();
        manifest.command(name).unwrap().check_input(&input).unwrap();
        mantel_google::module::command(&self.engine, name, &input).unwrap()
    }
    pub fn ok(&self, name: &str, input: Value) -> Value {
        match self.command(name, input) {
            mantel_protocol::Outcome::Ok { value } => value,
            o => panic!("{name}: {o:?}"),
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn world(google: &Arc<Mutex<Google>>, places: &Places, now: &Arc<AtomicU64>, folder: &std::path::Path, person: &Arc<Mutex<Person>>, opened: &Arc<Mutex<Vec<String>>>) -> World {
    let (n, g, p, o) = (now.clone(), google.clone(), person.clone(), opened.clone());
    let web = google.clone();
    World {
        web: Box::new(WinHttp::default()),
        places: places.clone(),
        folder: folder.into(),
        hub: Hub::new(),
        zone: Zone::Fixed(0),
        now: Box::new(move || n.load(Ordering::SeqCst)),
        chance: Box::new(|| 0.5),
        open: Box::new(move |url| {
            if url.starts_with("http://127.0.0.1") {
                let (url, g, p) = (url.to_string(), g.clone(), *p.lock().unwrap());
                std::thread::spawn(move || browser(&url, &g, p));
            } else {
                o.lock().unwrap().push(url.into());
            }
            Ok(())
        }),
        picture: Box::new(move |address, over| {
            web.lock().unwrap().log.push(format!("WEB {address}"));
            if address.contains("silent") {
                // It takes what it is asked and says nothing, until the time is up.
                let from = std::time::Instant::now();
                while !over() && from.elapsed().as_secs() < 10 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                return Err(Refused::Time);
            }
            let g = web.lock().unwrap();
            let bytes = g.web.get(address).cloned().ok_or(Refused::Answer)?;
            Ok(Picture { kind: pictures::kind(&bytes).ok_or(Refused::Kind)?, bytes })
        }),
        wake: Box::new(|| ()),
        wound: Box::new(|| ()),
    }
}
