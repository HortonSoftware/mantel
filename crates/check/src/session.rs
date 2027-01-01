//! One run of the module, with us as Core. It speaks in plain lines and not through `Connection`, because
//! that would put right, or not show, much of what has to be seen here.

use crate::{Module, Report};
use mantel_hub::process::{self, Job};
use mantel_hub::CHANGES_PER_SECOND;
use mantel_protocol::events;
use mantel_protocol::item::{self, Items};
use mantel_protocol::line::{write_line, LineError, LineReader};
use mantel_protocol::message::*;
use mantel_protocol::names;
use mantel_protocol::pipe::{Listener, PipeName, Stopper};
use mantel_protocol::*;
use std::collections::{HashMap, VecDeque};
use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, WaitForSingleObject};

/// As long as Core gives it.
const HELLO: Duration = Duration::from_secs(20);

/// The session cannot go on, and why is in the report already.
pub struct Over;
pub type Go<T> = Result<T, Over>;

enum Heard {
    Came(Ends),
    Line(Vec<u8>),
    /// The connection has ended, with a reason if it was no ordinary end.
    Gone(Option<String>),
}

pub struct Session<'a> {
    pub module: &'a Module<'a>,
    pub report: &'a mut Report,
    child: Child,
    job: Job,
    stop: Stopper,
    hear: Receiver<Heard>,
    tell: Sender<Heard>,
    say: Option<Sender<String>>,
    close: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The connection has ended.
    pub gone: bool,
    topics: HashMap<String, Topic>,
    next_call: u64,
    /// Calls that are not answered yet, and those that are.
    pub answers: HashMap<u64, Option<Outcome>>,
    pub progress: HashMap<u64, u32>,
    /// What it said about our lines.
    pub errors: Vec<ErrorReport>,
    pub closed: Vec<String>,
    /// Its settings, as we told it.
    settings: Value,
    settings_revision: u64,
    follows_settings: bool,
}

#[derive(Default)]
struct Topic {
    revision: Option<u64>,
    data: Value,
    snapshots: u32,
    changes: u32,
    /// When the last ones came.
    recent: VecDeque<Instant>,
}

fn raw(child: &Child) -> HANDLE {
    HANDLE(child.as_raw_handle())
}

/// The code it ended with, or nothing if it still runs.
pub fn exit_within(child: &Child, time: Duration) -> Option<u32> {
    let mut code = 0;
    // SAFETY: the child keeps its handle open.
    unsafe {
        let ended = WaitForSingleObject(raw(child), time.as_millis() as u32) == WAIT_OBJECT_0;
        (ended && GetExitCodeProcess(raw(child), &mut code).is_ok()).then_some(code)
    }
}

impl<'a> Session<'a> {
    /// Starts the module and hears its hello. Ours is up to the caller.
    pub fn start(module: &'a Module<'a>, report: &'a mut Report) -> Go<Session<'a>> {
        let name = PipeName::for_test("check");
        let ready = Listener::bind(&name).and_then(|l| Token::random().map(|t| (l, t)));
        let (mut listener, token) = ready.map_err(|e| {
            report.error("check", format!("the pipe for the check cannot be made: {e}"));
            Over
        })?;
        let id = &module.manifest.id;
        let launch = Launch { module: id.clone(), token: token.clone(), pipe: name.as_str().into(), data: module.data.to_string_lossy().into_owned() };
        let (child, job) = process::start(&module.program, &module.folder, Some(&launch)).map_err(|e| {
            report.error("manifest", format!("the program cannot be started: {e}"));
            Over
        })?;

        let stop = listener.stopper();
        let (tell, hear) = channel();
        let came = tell.clone();
        std::thread::spawn(move || {
            while let Ok(ends) = listener.accept().and_then(|s| s.ends()) {
                if came.send(Heard::Came(ends)).is_err() {
                    break;
                }
            }
        });
        let settings = module.manifest.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        let mut s = Session {
            module,
            report,
            child,
            job,
            stop,
            hear,
            tell,
            say: None,
            close: None,
            gone: false,
            topics: HashMap::new(),
            next_call: 0,
            answers: HashMap::new(),
            progress: HashMap::new(),
            errors: Vec::new(),
            closed: Vec::new(),
            settings: Value::Object(settings),
            settings_revision: 1,
            follows_settings: false,
        };
        s.hello(&token)?;
        Ok(s)
    }

    fn hello(&mut self, token: &Token) -> Go<()> {
        let until = Instant::now() + HELLO;
        loop {
            // In short steps, only to notice an end before its time. This is a tool that runs for seconds.
            match self.hear.recv_timeout(Duration::from_millis(50)) {
                Ok(Heard::Came(ends)) if self.say.is_none() => self.listen(ends),
                Ok(Heard::Came(_)) => {}
                Ok(Heard::Gone(_)) => {
                    self.report.error("no_hello", "it connects and hangs up without a hello");
                    return Err(Over);
                }
                Ok(Heard::Line(line)) => return self.check_hello(&line, token),
                Err(_) => {
                    if let Some(code) = exit_within(&self.child, Duration::ZERO) {
                        self.report.error("crash", format!("it ends with code {code} before its hello"));
                        return Err(Over);
                    }
                    if Instant::now() >= until {
                        self.report.error("no_hello", format!("no hello within {} seconds", HELLO.as_secs()));
                        return Err(Over);
                    }
                }
            }
        }
    }

    fn check_hello(&mut self, line: &[u8], token: &Token) -> Go<()> {
        let manifest = &self.module.manifest;
        let hello = match Message::decode(line) {
            Ok(Message::Hello(h)) => h,
            Ok(_) => {
                self.report.error("wrong_hello", "its first line is no hello");
                return Err(Over);
            }
            Err(bad) => {
                self.report.error("wrong_hello", format!("its first line cannot be read: {}", bad.report.message));
                return Err(Over);
            }
        };
        let wrong = match &hello.role {
            Role::Module { module, .. } if *module != manifest.id => "it says hello as another module",
            Role::Module { token: t, .. } if t != token => "it does not say hello with the token from its launch line",
            Role::Module { .. } if hello.protocol.major != PROTOCOL.major => "it speaks another major version of the protocol",
            Role::Module { .. } => "",
            _ => "it does not say hello as a module",
        };
        if !wrong.is_empty() {
            self.report.error("wrong_hello", wrong);
            return Err(Over);
        }
        if hello.version != manifest.version {
            self.report.warning("wrong_hello", format!("it says that it is version {}, and its manifest says {}", hello.version, manifest.version));
        }
        Ok(())
    }

    /// Each way has a thread, so that a module that does not read or write holds up only those.
    fn listen(&mut self, ends: Ends) {
        let Ends { read, mut write, close } = ends;
        let (say, said) = channel::<String>();
        std::thread::spawn(move || while said.recv().is_ok_and(|line| write_line(&mut write, &line).is_ok()) {});
        let tell = self.tell.clone();
        std::thread::spawn(move || {
            let mut lines = LineReader::new(read);
            loop {
                let heard = match lines.next_line() {
                    Ok(Some(line)) => Heard::Line(line),
                    Ok(None) | Err(LineError::Io(_)) => Heard::Gone(None),
                    Err(LineError::TooLong) => Heard::Gone(Some("a line is longer than 1048576 bytes".into())),
                };
                let last = matches!(heard, Heard::Gone(_));
                if tell.send(heard).is_err() || last {
                    return;
                }
            }
        });
        self.say = Some(say);
        self.close = Some(close);
    }

    pub fn say_raw(&mut self, line: String) {
        if let Some(say) = &self.say {
            let _ = say.send(line);
        }
    }
    pub fn say(&mut self, message: &Message) {
        if let Some(line) = message.encode() {
            self.say_raw(line);
        }
    }

    pub fn call(&mut self, command: &str, input: Value) -> u64 {
        self.next_call += 1;
        let id = self.next_call;
        self.answers.insert(id, None);
        self.say(&Message::Call(Call { id, from: "tool".into(), ..Call::new(&self.module.manifest.id, command, input).confirmed() }));
        id
    }

    pub fn answer(&self, id: u64) -> Option<&Outcome> {
        self.answers.get(&id)?.as_ref()
    }

    pub fn snapshots(&self, topic: &str) -> u32 {
        self.topics.get(topic).map_or(0, |t| t.snapshots)
    }
    /// Changes of all topics since the start.
    pub fn changes(&self) -> u32 {
        self.topics.values().map(|t| t.changes).sum()
    }
    pub fn items(&self) -> Option<Items> {
        self.topics.get(&names::topic(&self.module.manifest.id, names::ITEMS)).and_then(|t| serde_json::from_value(t.data.clone()).ok())
    }

    /// Processor time so far.
    pub fn busy(&self) -> Duration {
        let mut t = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut t;
        // SAFETY: the handle is open and the four are ours.
        let _ = unsafe { GetProcessTimes(raw(&self.child), made, ended, kernel, user) };
        let ticks = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
        Duration::from_nanos((ticks(t[2]) + ticks(t[3])) * 100)
    }

    /// Listens until `done`. False if that does not happen in time. An end that nobody expected is a fault and ends the session.
    pub fn until(&mut self, time: Duration, done: impl Fn(&Self) -> bool) -> Go<bool> {
        let end = Instant::now() + time;
        while !done(self) {
            if !self.hear_one(end) {
                return Ok(false);
            }
            if self.gone && !done(self) {
                return Err(self.lost());
            }
        }
        Ok(true)
    }

    pub fn listen_for(&mut self, time: Duration) -> Go<()> {
        self.until(time, |_| false).map(|_| ())
    }

    fn lost(&mut self) -> Over {
        match exit_within(&self.child, Duration::from_secs(2)) {
            Some(code) => self.report.error("crash", format!("it ends by itself with code {code}")),
            None => self.report.error("hangs_up", "it ends the conversation by itself and runs on"),
        }
        Over
    }

    /// The conversation is over or has to end now, and with it the process.
    pub fn ends_within(&mut self, time: Duration, after: &str) -> Go<()> {
        let end = Instant::now() + time;
        while !self.gone && self.hear_one(end) {}
        match exit_within(&self.child, end.saturating_duration_since(Instant::now())) {
            Some(0) => Ok(()),
            Some(code) if after == "stop" => {
                self.report.warning("stays", format!("after {after} it ends with code {code}, which looks like a crash"));
                Ok(())
            }
            Some(_) => Ok(()),
            None => {
                self.report.error("stays", format!("after {after} it still runs {:.0} seconds later", time.as_secs_f32()));
                Err(Over)
            }
        }
    }

    pub fn hang_up(&mut self) {
        // The thread that writes holds the pipe too, and ends with this.
        self.say = None;
        if let Some(close) = &self.close {
            close();
        }
    }

    /// False if nothing came until `end`.
    fn hear_one(&mut self, end: Instant) -> bool {
        match self.hear.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Heard::Came(_)) => self.report.error("connects_twice", "it opens a second connection; its token is good for one"),
            Ok(Heard::Gone(why)) => {
                self.gone = true;
                if let Some(why) = why {
                    self.report.error("bad_lines", why);
                }
            }
            Ok(Heard::Line(line)) => match Message::decode(&line) {
                Ok(m) => self.take(m),
                Err(bad) => self.report.error("bad_lines", format!("a line of it cannot be used: {}", bad.report.message)),
            },
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return false,
        }
        true
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Result(a) => match self.answers.get_mut(&a.id) {
                Some(open @ None) => *open = Some(a.outcome),
                Some(_) => self.report.error("two_replies", "it answers a call twice"),
                None => self.report.error("two_replies", "it answers a call that nobody made"),
            },
            Message::Progress(p) => {
                *self.progress.entry(p.id).or_default() += 1;
                if p.share.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
                    self.report.error("progress", "how far it is has to be from 0 to 1");
                }
                if self.answers.get(&p.id).is_some_and(|a| a.is_some()) {
                    self.report.error("progress", "it reports progress of a call that it has answered");
                }
            }
            Message::Snapshot { topic, revision, data } => self.topic(topic, revision, data, true),
            Message::Change { topic, revision, data } => self.topic(topic, revision, data, false),
            Message::Closed { topic, .. } => self.closed.push(topic),
            Message::Error(e) => self.errors.push(e),
            // We are a Core without other modules.
            Message::Call(c) => self.say(&Message::Result(Answer { id: c.id, outcome: Outcome::unavailable("There is nobody else in this check.") })),
            Message::Cancel { .. } => {}
            Message::Subscribe { topic } if topic == names::settings_topic(&self.module.manifest.id) => {
                self.follows_settings = true;
                self.say(&Message::Snapshot { topic, revision: self.settings_revision, data: self.settings.clone() });
            }
            Message::Subscribe { topic } if topic == names::MODULES => {
                let m = &self.module.manifest;
                let data = json!({ m.id.as_str(): { "state": "on", "name": m.name, "version": m.version } });
                self.say(&Message::Snapshot { topic, revision: 1, data });
            }
            Message::Subscribe { topic } if topic == names::LOOK => {
                let data = json!({ "theme": "dark", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true, "corners": 100 });
                self.say(&Message::Snapshot { topic, revision: 1, data });
            }
            Message::Subscribe { topic } => self.say(&Message::Closed { topic, code: code::UNKNOWN_TOPIC.into(), message: "There is no such topic in this check.".into() }),
            Message::Unsubscribe { topic } => {
                if topic == names::settings_topic(&self.module.manifest.id) {
                    self.follows_settings = false;
                }
            }
            Message::Hello(_) | Message::Refused(_) => self.report.error("bad_lines", "it says hello in the middle of the conversation"),
            Message::Visible { .. } | Message::Stop(_) => self.report.error("bad_lines", "it says something that only Core or the bar say"),
        }
    }

    fn topic(&mut self, topic: String, revision: u64, data: Value, whole: bool) {
        let manifest = &self.module.manifest;
        let declared = names::split_topic(&topic).is_some_and(|(id, event)| id == manifest.id && manifest.events.iter().any(|e| e.name == event));
        if !declared {
            return self.report.error("topics", "it sends a topic that its manifest does not name");
        }
        let t = self.topics.entry(topic.clone()).or_default();
        if whole {
            t.snapshots += 1;
            t.data = data;
        } else {
            t.changes += 1;
            if t.revision.is_none_or(|r| r + 1 != revision) {
                self.report.error("gap", format!("the changes of {topic} are not numbered one after the other"));
            }
            events::apply(&mut t.data, &data);
        }
        t.revision = Some(revision);
        let now = Instant::now();
        t.recent.push_back(now);
        while t.recent.front().is_some_and(|at| now - *at > Duration::from_secs(1)) {
            t.recent.pop_front();
        }
        if t.recent.len() as u32 > CHANGES_PER_SECOND {
            self.report.error("flood", format!("{topic} changes more than {CHANGES_PER_SECOND} times a second"));
        }
        if !t.data.is_object() {
            return self.report.error("topics", format!("{topic} is no object"));
        }
        if topic.ends_with(&format!("/{}", names::ITEMS)) {
            match serde_json::from_value::<Items>(t.data.clone()) {
                Ok(items) => {
                    for f in item::check(&items, manifest) {
                        let text = if f.at.is_empty() { f.text } else { format!("{}: {}", f.at, f.text) };
                        self.report.add(crate::Fault { name: "items", error: f.error, text });
                    }
                }
                Err(e) => self.report.error("items", format!("the items cannot be read: {e}")),
            }
        }
    }

    /// As if the person had changed one. False if the module does not follow its settings.
    pub fn change_setting(&mut self, key: &str, value: Value) -> bool {
        if self.follows_settings {
            self.settings[key] = value.clone();
            self.settings_revision += 1;
            let topic = names::settings_topic(&self.module.manifest.id);
            self.say(&Message::Change { topic, revision: self.settings_revision, data: json!({ key: value }) });
        }
        self.follows_settings
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.stop.stop();
        self.hang_up();
        self.job.end();
        // Its files are ours again only after that.
        let _ = self.child.wait();
    }
}
