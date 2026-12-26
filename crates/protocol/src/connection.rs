//! One conversation, the same for both sides. Each has a thread that reads and one that writes; both
//! sleep while nothing is said. Sending never waits for the other side.

use crate::ends::Ends;
use crate::events::{self, Hub};
use crate::hello;
use crate::launch::Token;
use crate::line::{write_line, LineError, LineReader, MAX_LINE};
use crate::lock;
use crate::message::*;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// So many changes of one topic may wait for a listener; then it gets a snapshot instead.
pub const MAX_CHANGES: usize = 32;
/// What may wait in all, in bytes. Somebody who lets more pile up is not reading any more, and is let go.
pub const MAX_WAITING: usize = 16 * MAX_LINE;
/// How long [`Connection::close`] waits for what is still to be sent.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// What a side does with what it is told. Everything runs on the thread that reads, one after the other: hand work
/// that takes time to another thread, and never wait for a [`Pending`] in here, because its answer comes over the same thread.
#[allow(unused_variables)]
pub trait Handler: Send + Sync + 'static {
    /// Both hellos are through. Before anything else.
    fn started(&self, conn: &Connection) {}
    /// The reply can be taken elsewhere and answered at any time.
    fn call(&self, conn: &Connection, call: Call, reply: Reply) {
        reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "There are no commands here."));
    }
    /// Usually `hub.subscribe`, and `closed_topic` if that knows none.
    fn subscribe(&self, conn: &Connection, topic: &str) {
        conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {}
    /// A topic we subscribed to, all of it, after a snapshot or a change. Gaps are dealt with before.
    fn changed(&self, conn: &Connection, topic: &str, revision: u64, data: &Arc<Value>) {}
    fn topic_closed(&self, conn: &Connection, topic: &str, code: &str, message: &str) {}
    fn visible(&self, conn: &Connection, items: Vec<ItemRef>) {}
    fn stop(&self, conn: &Connection, stop: Stop) {}
    /// The other side could not use a line of ours. A mistake in one of the two programs.
    fn complaint(&self, conn: &Connection, report: ErrorReport) {}
    /// Exactly once, and the last. Every open call has its outcome by then.
    fn ended(&self, conn: &Connection, why: Ended) {}
}

/// For a side that only asks.
impl Handler for () {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// By us.
    Closed,
    /// The other side closed it or died.
    Left,
    /// It could not go on.
    Broken(String),
}

#[derive(Debug)]
pub enum OpenError {
    /// By the other side, or by us because it cannot be talked to.
    Refused(Refused),
    TimedOut,
    Io(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Refused(r) => f.write_str(&r.message),
            Self::TimedOut => f.write_str("the other side did not say hello in time"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for OpenError {}

/// What becomes of a call. Progress any number of times, then one outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Progress(Progress),
    Done(Outcome),
}

/// Revision and data.
type State = (u64, Arc<Value>);
type Waiter = Arc<Mutex<dyn FnMut(Update) + Send>>;

/// A handle; copies are the same conversation. It goes on until one side closes it, even if no handle is left.
#[derive(Clone)]
pub struct Connection(Arc<Inner>);

struct Inner {
    id: u64,
    peer: Hello,
    minor: u32,
    close: Arc<dyn Fn() + Send + Sync>,
    /// Our calls that have no outcome yet. Locked before `out`.
    calls: Mutex<HashMap<u64, Waiter>>,
    next_call: AtomicU64,
    /// Calls of the other side that we are working on.
    running: Mutex<HashMap<u64, Arc<Cancel>>>,
    /// Topics we subscribed to. Nothing in there means that a snapshot is on its way.
    follows: Mutex<HashMap<String, Option<State>>>,
    out: Mutex<Out>,
    /// Something is in the queue, or all is over.
    wake: Condvar,
    /// The thread that writes has stopped.
    quiet: Condvar,
}

#[derive(Default)]
struct Out {
    queue: VecDeque<Entry>,
    /// Of the lines in the queue; changes are counted apart, because they can be dropped.
    bytes: usize,
    change_bytes: usize,
    /// Topics with a snapshot in the queue. Their changes are left out, the snapshot will have them.
    snapshots: HashSet<String>,
    /// Nothing more is taken.
    shut: bool,
    written: bool,
    ended: Option<Ended>,
}

enum Entry {
    /// With the id, if it is a call.
    Line(String, Option<u64>),
    Progress(u64, String),
    Change(String, Arc<str>),
    /// Filled in when its turn comes, so that it is never old.
    Snapshot(String, Hub),
    Last,
}

enum Push {
    Done,
    Shut,
    Full,
}

impl Connection {
    /// Says hello and waits for one. Blocks for `timeout` at the longest.
    pub fn open(ends: Ends, ours: &Hello, handler: Arc<dyn Handler>, timeout: Duration) -> Result<Connection, OpenError> {
        start(ends, ours, timeout, true, |_| Ok(handler))
    }

    /// The side that is called up. `admit` sees who it is and gives the handler, or refuses. After `admit` has said yes, `ended` is sure to come.
    pub fn accept(ends: Ends, ours: &Hello, timeout: Duration, admit: impl FnOnce(&Hello) -> Result<Arc<dyn Handler>, Refused>) -> Result<Connection, OpenError> {
        start(ends, ours, timeout, false, admit)
    }

    /// Not the same for any two conversations of this process.
    pub fn id(&self) -> u64 {
        self.0.id
    }
    /// The hello of the other side, with the token taken out.
    pub fn peer(&self) -> &Hello {
        &self.0.peer
    }
    /// The minor version that both know.
    pub fn minor(&self) -> u32 {
        self.0.minor
    }
    /// Why it is over, if it is.
    pub fn ended(&self) -> Option<Ended> {
        lock(&self.0.out).ended.clone()
    }

    /// Sends a call and gives a place to wait for its outcome. The id is filled in.
    pub fn call(&self, call: Call) -> Pending {
        let (tx, updates) = mpsc::channel();
        let id = self.call_then(call, move |u| drop(tx.send(u)));
        Pending { conn: self.clone(), id, updates }
    }

    /// The same without a thread that waits. `then` runs on the thread that reads, or right here if nothing can be sent. It must not wait.
    pub fn call_then(&self, mut call: Call, then: impl FnMut(Update) + Send + 'static) -> u64 {
        let id = self.0.next_call.fetch_add(1, Ordering::Relaxed);
        call.id = id;
        let then: Waiter = Arc::new(Mutex::new(then));
        let Some(line) = Message::Call(call).encode() else {
            tell(&then, Update::Done(Outcome::failed(code::TOO_LONG, format!("The call is longer than {MAX_LINE} bytes. Large data goes as the path of a file."))));
            return id;
        };
        // Both locks at once, or the end could come in between and call it uncertain although it was never sent.
        let push = {
            let mut calls = lock(&self.0.calls);
            let push = self.push(Entry::Line(line, Some(id)));
            if matches!(push, Push::Done) {
                calls.insert(id, then.clone());
            }
            push
        };
        if !matches!(push, Push::Done) {
            tell(&then, Update::Done(Outcome::unavailable("The connection has ended.")));
        }
        self.after(push);
        id
    }

    /// Asks for a call of ours to stop. It ends with its outcome as ever, which is `ok` if it was done already.
    pub fn cancel(&self, id: u64) {
        self.say(&Message::Cancel { id });
    }

    /// The handler gets `changed` with all of it, first soon and then with every change.
    pub fn subscribe(&self, topic: &str) {
        lock(&self.0.follows).insert(topic.into(), None);
        self.say(&Message::Subscribe { topic: topic.into() });
    }

    pub fn unsubscribe(&self, topic: &str) {
        if lock(&self.0.follows).remove(topic).is_some() {
            self.say(&Message::Unsubscribe { topic: topic.into() });
        }
    }

    pub fn visible(&self, items: Vec<ItemRef>) {
        self.say(&Message::Visible { items });
    }

    pub fn stop(&self, stop: Stop) {
        self.say(&Message::Stop(stop));
    }

    /// Tells a listener that there is no such topic, or no longer.
    pub fn closed_topic(&self, topic: &str, code: &str, message: &str) {
        self.say(&Message::Closed { topic: topic.into(), code: code.into(), message: message.into() });
    }

    /// Sends what is waiting, for two seconds at the most, and ends the conversation.
    pub fn close(&self) {
        self.last_words();
        self.finish(Ended::Closed);
    }

    // --- sending ---

    fn say(&self, message: &Message) {
        // Only calls, answers and topics can grow over the cap, and those are looked at where they are made.
        if let Some(line) = message.encode() {
            let push = self.push(Entry::Line(line, None));
            self.after(push);
        }
    }

    fn push(&self, entry: Entry) -> Push {
        let mut out = lock(&self.0.out);
        if out.shut {
            return Push::Shut;
        }
        if let Entry::Line(text, _) | Entry::Progress(_, text) = &entry {
            if out.bytes + text.len() > MAX_WAITING {
                return Push::Full;
            }
            out.bytes += text.len();
        }
        out.queue.push_back(entry);
        self.0.wake.notify_one();
        Push::Done
    }

    /// Not while a lock is held: the end runs code of others.
    fn after(&self, push: Push) {
        if matches!(push, Push::Full) {
            self.finish(Ended::Broken("The other side does not read what it is sent.".into()));
        }
    }

    /// Progress that nobody has seen yet is replaced: only the last counts.
    fn push_progress(&self, id: u64, line: String) {
        {
            let mut out = lock(&self.0.out);
            let out = &mut *out;
            if let Some(Entry::Progress(_, old)) = out.queue.iter_mut().rev().find(|e| matches!(e, Entry::Progress(i, _) if *i == id)) {
                out.bytes = out.bytes - old.len() + line.len();
                *old = line;
                return;
            }
        }
        let push = self.push(Entry::Progress(id, line));
        self.after(push);
    }

    /// With the hub locked. No line means that the change is too long for one. Returns false once there is nobody to send to.
    pub(crate) fn push_change(&self, topic: &str, line: Option<Arc<str>>, hub: &Hub) -> bool {
        let mut out = lock(&self.0.out);
        if out.shut {
            return false;
        }
        if out.snapshots.contains(topic) {
            return true;
        }
        let waiting = out.queue.iter().filter(|e| matches!(e, Entry::Change(t, _) if t == topic)).count();
        match line {
            Some(line) if waiting < MAX_CHANGES && out.change_bytes + line.len() <= MAX_LINE => {
                out.change_bytes += line.len();
                out.queue.push_back(Entry::Change(topic.into(), line));
            }
            _ => out.snapshot(topic, hub),
        }
        self.0.wake.notify_one();
        true
    }

    /// With the hub locked.
    pub(crate) fn push_snapshot(&self, topic: &str, hub: &Hub) -> bool {
        let mut out = lock(&self.0.out);
        if out.shut {
            return false;
        }
        out.snapshot(topic, hub);
        self.0.wake.notify_one();
        true
    }

    pub(crate) fn snapshot_taken(&self, topic: &str) {
        lock(&self.0.out).snapshots.remove(topic);
    }

    pub(crate) fn forget_topic(&self, topic: &str) {
        lock(&self.0.out).forget(topic);
    }

    /// Nothing more is taken; what is waiting goes out, if the other side reads it in time.
    fn last_words(&self) {
        let mut out = lock(&self.0.out);
        if !out.shut {
            out.shut = true;
            out.queue.push_back(Entry::Last);
            self.0.wake.notify_one();
        }
        let until = Instant::now() + LAST_WORDS;
        while !out.written && out.ended.is_none() {
            let Some(left) = until.checked_duration_since(Instant::now()) else { return };
            out = self.0.quiet.wait_timeout(out, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// The end, whoever finds it first. Every call gets its outcome.
    fn finish(&self, why: Ended) {
        let (calls, unsent) = {
            let mut calls = lock(&self.0.calls);
            let mut out = lock(&self.0.out);
            if out.ended.is_some() {
                return;
            }
            out.shut = true;
            out.ended = Some(why);
            let unsent: HashSet<u64> = out.queue.iter().filter_map(|e| if let Entry::Line(_, id) = e { *id } else { None }).collect();
            out.queue.clear();
            out.snapshots.clear();
            (std::mem::take(&mut *calls), unsent)
        };
        self.0.wake.notify_all();
        self.0.quiet.notify_all();
        (self.0.close)();
        // Nobody will cancel any more. What waits for it may hold its own reply, and with it this connection.
        let running = std::mem::take(&mut *lock(&self.0.running));
        running.values().for_each(|c| drop(lock(&c.hook).take()));
        for (id, waiter) in calls {
            let outcome =
                if unsent.contains(&id) { Outcome::unavailable("The connection ended before the call was sent.") } else { Outcome::uncertain("The connection ended before the answer came.") };
            tell(&waiter, Update::Done(outcome));
        }
    }

    fn write_all(&self, mut to: Box<dyn Write + Send>) {
        loop {
            let entry = {
                let mut out = lock(&self.0.out);
                loop {
                    if out.ended.is_some() {
                        return;
                    }
                    if let Some(e) = out.queue.pop_front() {
                        match &e {
                            Entry::Line(text, _) | Entry::Progress(_, text) => out.bytes -= text.len(),
                            Entry::Change(_, text) => out.change_bytes -= text.len(),
                            _ => {}
                        }
                        break e;
                    }
                    out = self.0.wake.wait(out).unwrap_or_else(|e| e.into_inner());
                }
            };
            let result = match entry {
                Entry::Line(text, _) | Entry::Progress(_, text) => write_line(&mut to, &text),
                Entry::Change(_, text) => write_line(&mut to, &text),
                Entry::Snapshot(topic, hub) => match hub.snapshot_for(&topic, self) {
                    Some((revision, data)) => {
                        // Like `Message::Snapshot`, without a copy of the data.
                        #[derive(Serialize)]
                        struct Line<'a> {
                            kind: &'a str,
                            topic: &'a str,
                            revision: u64,
                            data: &'a Value,
                        }
                        serde_json::to_string(&Line { kind: "snapshot", topic: &topic, revision, data: &data }).map_err(io::Error::from).and_then(|l| write_line(&mut to, &l))
                    }
                    None => Ok(()),
                },
                Entry::Last => {
                    lock(&self.0.out).written = true;
                    self.0.quiet.notify_all();
                    return;
                }
            };
            if result.is_err() {
                // The end is left to the side that reads: there may still be a line that says why.
                let mut out = lock(&self.0.out);
                out.shut = true;
                out.written = true;
                self.0.quiet.notify_all();
                return;
            }
        }
    }

    // --- receiving ---

    fn read_all(&self, mut lines: LineReader<Box<dyn Read + Send>>, handler: &dyn Handler) -> Ended {
        handler.started(self);
        loop {
            let bad = match lines.next_line() {
                Ok(Some(line)) => match Message::decode(&line) {
                    Ok(message) => {
                        self.take(message, handler);
                        continue;
                    }
                    Err(bad) => bad,
                },
                Ok(None) => return Ended::Left,
                Err(LineError::Io(e)) => return if e.kind() == io::ErrorKind::BrokenPipe { Ended::Left } else { Ended::Broken(e.to_string()) },
                Err(LineError::TooLong) => Bad { report: ErrorReport { id: None, code: code::TOO_LONG.into(), message: format!("The line is longer than {MAX_LINE} bytes.") }, kind: None, id: None },
            };
            let fatal = [code::TOO_LONG, code::BROKEN_JSON].contains(&bad.report.code.as_str());
            let why = bad.report.message.clone();
            self.say(&Message::Error(bad.report));
            if fatal {
                // It could have been an answer or a call, and somebody would wait for it forever.
                self.last_words();
                return Ended::Broken(why);
            }
            if let (Some("result"), Some(id)) = (bad.kind.as_deref(), bad.id) {
                self.done(id, Outcome::uncertain("The answer could not be read."));
            }
        }
    }

    fn done(&self, id: u64, outcome: Outcome) {
        let waiter = lock(&self.0.calls).remove(&id);
        if let Some(w) = waiter {
            tell(&w, Update::Done(outcome));
        }
    }

    fn take(&self, message: Message, handler: &dyn Handler) {
        let complain = |code: &str, message: &str| self.say(&Message::Error(ErrorReport { id: None, code: code.into(), message: message.into() }));
        match message {
            Message::Hello(_) | Message::Refused(_) => complain(code::BAD_MESSAGE, "That is only said at the beginning."),
            Message::Error(report) => match report.id.filter(|id| lock(&self.0.calls).contains_key(id)) {
                Some(id) => self.done(id, Outcome::Failed { code: report.code, message: report.message }),
                None => handler.complaint(self, report),
            },
            Message::Call(call) => {
                let cancel = Arc::new(Cancel::default());
                let id = call.id;
                {
                    let mut running = lock(&self.0.running);
                    if running.contains_key(&id) {
                        drop(running);
                        return complain(code::BAD_MESSAGE, "Bad call: another one with this id is still running.");
                    }
                    running.insert(id, cancel.clone());
                }
                handler.call(self, call, Reply { conn: self.clone(), id, cancel, open: true });
            }
            Message::Progress(p) => {
                let waiter = lock(&self.0.calls).get(&p.id).cloned();
                if let Some(w) = waiter {
                    tell(&w, Update::Progress(p));
                }
            }
            Message::Result(a) => self.done(a.id, a.outcome),
            Message::Cancel { id } => {
                let cancel = lock(&self.0.running).get(&id).cloned();
                if let Some(c) = cancel {
                    c.set();
                }
            }
            Message::Subscribe { topic } => handler.subscribe(self, &topic),
            Message::Unsubscribe { topic } => handler.unsubscribe(self, &topic),
            Message::Snapshot { topic, revision, data } => {
                let data = Arc::new(data);
                {
                    let mut follows = lock(&self.0.follows);
                    let Some(f) = follows.get_mut(&topic) else { return };
                    *f = Some((revision, data.clone()));
                }
                handler.changed(self, &topic, revision, &data);
            }
            Message::Change { topic, revision, data: patch } => {
                let now = {
                    let mut follows = lock(&self.0.follows);
                    match follows.get_mut(&topic) {
                        // Not ours any more, or a snapshot is coming that has it.
                        None | Some(None) => return,
                        Some(f) => match f {
                            Some((last, data)) if last.checked_add(1) == Some(revision) => {
                                events::apply(Arc::make_mut(data), &patch);
                                *last = revision;
                                Some(data.clone())
                            }
                            _ => {
                                *f = None;
                                None
                            }
                        },
                    }
                };
                match now {
                    Some(data) => handler.changed(self, &topic, revision, &data),
                    None => self.say(&Message::Subscribe { topic }),
                }
            }
            Message::Closed { topic, code, message } => {
                if lock(&self.0.follows).remove(&topic).is_some() {
                    handler.topic_closed(self, &topic, &code, &message);
                }
            }
            Message::Visible { items } => handler.visible(self, items),
            Message::Stop(stop) => handler.stop(self, stop),
        }
    }
}

impl Out {
    fn forget(&mut self, topic: &str) {
        let mut dropped = 0;
        self.queue.retain(|e| match e {
            Entry::Change(t, text) if t == topic => {
                dropped += text.len();
                false
            }
            Entry::Snapshot(t, _) => t != topic,
            _ => true,
        });
        self.change_bytes -= dropped;
        self.snapshots.remove(topic);
    }

    /// In place of everything that waits for this topic.
    fn snapshot(&mut self, topic: &str, hub: &Hub) {
        self.forget(topic);
        self.snapshots.insert(topic.into());
        self.queue.push_back(Entry::Snapshot(topic.into(), hub.clone()));
    }
}

fn tell(waiter: &Waiter, update: Update) {
    lock(&**waiter)(update);
}

fn start(ends: Ends, ours: &Hello, timeout: Duration, first: bool, admit: impl FnOnce(&Hello) -> Result<Arc<dyn Handler>, Refused>) -> Result<Connection, OpenError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let Ends { read, mut write, close } = ends;
    let our_line = Message::Hello(ours.clone()).encode().ok_or_else(|| OpenError::Io(io::ErrorKind::InvalidInput.into()))?;

    // The thread that will write everything also writes the first line, because even that can wait for the other side.
    let (first_tx, first_rx) = mpsc::channel();
    let (written_tx, written_rx) = mpsc::channel();
    let writer = std::thread::Builder::new().name("mantel write".into()).spawn(move || {
        for next in first_rx {
            match next {
                // If it fails, the other side may have said why before it left, so reading goes on.
                First::Line(line) => {
                    let _ = write_line(&mut write, &line);
                    let _ = written_tx.send(());
                }
                First::Go(conn) => return conn.write_all(write),
            }
        }
    });
    writer.map_err(OpenError::Io)?;
    if first {
        let _ = first_tx.send(First::Line(our_line.clone()));
    }

    // The thread that will read everything also reads the hello, so that waiting for it can be given up.
    let (hello_tx, hello_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<(Connection, Arc<dyn Handler>)>();
    let reader = std::thread::Builder::new().name("mantel read".into()).spawn(move || {
        let mut lines = LineReader::new(read);
        if hello_tx.send(lines.next_line()).is_err() {
            return;
        }
        let Ok((conn, handler)) = go_rx.recv() else { return };
        // A handler that panics ends its own conversation and nothing else.
        let run = std::panic::AssertUnwindSafe(|| conn.read_all(lines, &*handler));
        let why = std::panic::catch_unwind(run).unwrap_or_else(|_| Ended::Broken("The handler panicked.".into()));
        conn.finish(why.clone());
        handler.ended(&conn, conn.ended().unwrap_or(why));
    });
    if let Err(e) = reader {
        close();
        return Err(OpenError::Io(e));
    }

    let answer = match hello_rx.recv_timeout(timeout) {
        Ok(line) => hello::read(line, ours).and_then(|(peer, minor)| admit(&peer).map(|handler| (peer, minor, handler))),
        Err(_) => {
            close();
            return Err(OpenError::TimedOut);
        }
    };
    let (mut peer, minor, handler) = match answer {
        Ok(a) => a,
        Err(refused) => {
            if !first {
                if let Some(line) = Message::Refused(refused.clone()).encode() {
                    let _ = first_tx.send(First::Line(line));
                    let _ = written_rx.recv_timeout(LAST_WORDS);
                }
            }
            close();
            return Err(OpenError::Refused(refused));
        }
    };
    if let Role::Module { token, .. } = &mut peer.role {
        *token = Token::from_text("");
    }

    let conn = Connection(Arc::new(Inner {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        peer,
        minor,
        close,
        calls: Mutex::default(),
        next_call: AtomicU64::new(1),
        running: Mutex::default(),
        follows: Mutex::default(),
        out: Mutex::default(),
        wake: Condvar::new(),
        quiet: Condvar::new(),
    }));
    if !first {
        conn.push(Entry::Line(our_line, None));
    }
    let _ = first_tx.send(First::Go(conn.clone()));
    let _ = go_tx.send((conn.clone(), handler));
    Ok(conn)
}

enum First {
    Line(String),
    Go(Connection),
}

/// A call of ours that is on its way. Dropping it does not stop the call.
pub struct Pending {
    conn: Connection,
    pub id: u64,
    updates: mpsc::Receiver<Update>,
}

impl Pending {
    /// Waits for the next thing to happen; nothing after the outcome.
    pub fn next(&self) -> Option<Update> {
        self.updates.recv().ok()
    }

    /// Waits for the outcome, however long it takes, and passes over progress.
    pub fn wait(&self) -> Outcome {
        loop {
            match self.next() {
                Some(Update::Done(o)) => return o,
                Some(Update::Progress(_)) => {}
                None => return Outcome::uncertain("The outcome was asked for twice."),
            }
        }
    }

    /// The same with a limit. Nothing means that it is still running.
    pub fn wait_for(&self, time: Duration) -> Option<Outcome> {
        let until = Instant::now() + time;
        loop {
            if let Update::Done(o) = self.updates.recv_timeout(until.saturating_duration_since(Instant::now())).ok()? {
                return Some(o);
            }
        }
    }

    pub fn cancel(&self) {
        self.conn.cancel(self.id);
    }
}

#[derive(Default)]
struct Cancel {
    asked: AtomicBool,
    hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Cancel {
    fn set(&self) {
        let hook = {
            let mut hook = lock(&self.hook);
            self.asked.store(true, Ordering::SeqCst);
            hook.take()
        };
        if let Some(f) = hook {
            f();
        }
    }
}

/// Where the answer to a call goes. If it is dropped without one, for example by a panic, the caller hears `uncertain`.
/// That the caller is gone cancels nothing.
pub struct Reply {
    conn: Connection,
    id: u64,
    cancel: Arc<Cancel>,
    open: bool,
}

impl Reply {
    pub fn finish(mut self, outcome: Outcome) {
        self.send(outcome);
    }

    pub fn progress(&self, share: Option<f64>, text: Option<&str>) {
        if let Some(line) = Message::Progress(Progress { id: self.id, share, text: text.map(Into::into) }).encode() {
            self.conn.push_progress(self.id, line);
        }
    }

    /// The caller has asked to stop. Whoever does finishes with `Outcome::Cancelled`.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.asked.load(Ordering::SeqCst)
    }

    /// Runs once, on the thread that reads, when the caller asks to stop; at once if it has already.
    pub fn on_cancel(&self, f: impl FnOnce() + Send + 'static) {
        {
            let mut hook = lock(&self.cancel.hook);
            if !self.is_cancelled() {
                *hook = Some(Box::new(f));
                return;
            }
        }
        f();
    }

    fn send(&mut self, outcome: Outcome) {
        if !std::mem::replace(&mut self.open, false) {
            return;
        }
        // Before the answer is on its way: the caller may use the id again right after.
        lock(&self.conn.0.running).remove(&self.id);
        drop(lock(&self.cancel.hook).take());
        let line = Message::Result(Answer { id: self.id, outcome }).encode().or_else(|| {
            // It was done, so this is not a plain failure that could be tried again.
            let outcome = Outcome::uncertain(format!("It was done, but the answer is longer than {MAX_LINE} bytes."));
            Message::Result(Answer { id: self.id, outcome }).encode()
        });
        if let Some(line) = line {
            let push = self.conn.push(Entry::Line(line, None));
            self.conn.after(push);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.send(Outcome::uncertain("The command ended without an answer."));
    }
}
