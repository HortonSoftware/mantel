//! Which modules run. One thread decides everything, one thing after the other, and sleeps in between; only
//! while a deadline is near does it wake up by itself. Each process has a thread that waits for its end.

use crate::keyboard::Keyboard;
use crate::process::{self, Job};
use crate::relay::Shared;
use crate::shortcuts::{ChooseError, Shortcuts};
use crate::store::Memory;
use mantel_protocol::manifest::FILE;
use mantel_protocol::message::{Stop, StopReason};
use mantel_protocol::names::{ModuleState, ShortcutInput};
use mantel_protocol::{Launch, Manifest, Outcome, Reply, Token};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So many failures in a row, and Core waits for a person.
const TRIES: u32 = 3;

#[derive(Clone, Debug)]
pub struct Times {
    /// From the start to the hello. A module gets ready before it says hello.
    pub hello: Duration,
    /// To tidy up after a `stop`.
    pub stop: Duration,
    /// To end by itself after its connection has ended.
    pub alone: Duration,
    /// Before the second and the third try.
    pub waits: [Duration; TRIES as usize - 1],
    /// Whoever ran this long is not failing in quick succession.
    pub steady: Duration,
}

impl Default for Times {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self { hello: s(20), stop: s(5), alone: s(3), waits: [s(1), s(5)], steady: s(60) }
    }
}

pub(crate) enum Ask {
    /// Everything listens now: start what is to be on.
    Begin,
    On(String, Reply),
    /// Answered once the process has ended.
    Off(String, Reply),
    Scan(Reply),
    Quit(Option<Reply>),
    Shortcut(ShortcutInput, Reply),
    /// Somebody else has heard the keys. Answered before the command has done anything.
    Press(ShortcutInput, Reply),
    /// Try those again that others had.
    Shortcuts(Reply),
    /// The keys with this number.
    Pressed(u32),
    Hello {
        module: String,
        run: u64,
    },
    /// The connection has ended, not yet the process.
    Left {
        module: String,
        run: u64,
        why: Option<String>,
    },
    Exited {
        module: String,
        run: u64,
        code: Option<i32>,
    },
    Log(String),
}

#[derive(Default)]
struct Module {
    /// None if the manifest is no good.
    manifest: Option<Arc<Manifest>>,
    run: Option<Run>,
    /// The person wants it.
    wanted: bool,
    fails: u32,
    retry: Option<Instant>,
    on: Vec<Switched>,
    off: Vec<Switched>,
}

/// Whoever switched a module, and whether that is on the disk.
struct Switched {
    reply: Reply,
    written: io::Result<()>,
}

impl Switched {
    /// It is done. After a restart of Core it would not be, and that must not come as a surprise.
    fn done(self, value: serde_json::Value) {
        self.reply.finish(match self.written {
            Ok(()) => Outcome::ok(value),
            Err(e) => Outcome::failed("disk", format!("It is done, but only until Core starts again, because it could not be written down: {e}")),
        });
    }
}

struct Run {
    number: u64,
    process: u32,
    job: Job,
    started: Instant,
    /// When the job is ended if nothing has happened until then.
    deadline: Option<Instant>,
    /// We asked it to end, so its end is no failure.
    asked: bool,
    /// Its connection has ended before that.
    left: bool,
    /// What we know about its failure before it has ended.
    why: Option<String>,
}

struct Supervisor {
    shared: Arc<Shared>,
    tell: Sender<Ask>,
    pipe: String,
    times: Times,
    memory: Memory,
    shortcuts: Shortcuts,
    modules: BTreeMap<String, Module>,
    runs: u64,
    /// Core is to end, and these want to know when all is done.
    quitting: Option<Vec<Reply>>,
}

pub(crate) fn start(shared: Arc<Shared>, told: Receiver<Ask>, keyboard: Box<dyn Keyboard>, pipe: String, times: Times) -> io::Result<std::thread::JoinHandle<()>> {
    let memory = Memory::open(shared.home.memory(), || shared.log.line("core.json could not be read and is put aside; every module is on"))?;
    let shortcuts = Shortcuts::open(shared.home.shortcuts(), keyboard, || shared.log.line("shortcuts.json could not be read and is put aside; every shortcut has its default keys"))?;
    let mut s = Supervisor { tell: shared.teller(), shared, pipe, times, memory, shortcuts, modules: BTreeMap::new(), runs: 0, quitting: None };
    s.scan();
    std::thread::Builder::new().name("mantel modules".into()).spawn(move || s.run(told))
}

/// Reads the manifest and looks at the disk. The text is for a person.
fn look(folder: &Path, id: &str) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(folder.join(FILE)).map_err(|e| format!("{FILE} cannot be read: {e}"))?;
    let (manifest, _) = Manifest::read(&text).map_err(|found| {
        let errors: Vec<String> = found.iter().filter(|f| f.error).map(|f| if f.at.is_empty() { f.text.clone() } else { format!("{}: {}", f.at, f.text) }).collect();
        format!("{FILE}: {}", errors.join("; "))
    })?;
    if manifest.id != id {
        // This is also what keeps two folders from being the same module.
        return Err(format!("this is the module \"{0}\", so its folder has to be called {0}", manifest.id));
    }
    if !folder.join(&manifest.program).is_file() {
        return Err(format!("{} is missing", manifest.program));
    }
    Ok(manifest)
}

impl Supervisor {
    fn run(mut self, told: Receiver<Ask>) {
        loop {
            if self.quitting.is_some() && self.modules.values().all(|m| m.run.is_none()) {
                for r in self.quitting.take().unwrap_or_default() {
                    r.finish(Outcome::ok(serde_json::Value::Null));
                }
                return;
            }
            let next = self.modules.values().flat_map(|m| [m.retry, m.run.as_ref().and_then(|r| r.deadline)]).flatten().min();
            let ask = match next {
                None => told.recv().ok(),
                Some(at) => match told.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(ask) => Some(ask),
                    Err(RecvTimeoutError::Timeout) => {
                        self.time_is_up();
                        self.say_shortcuts();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => None,
                },
            };
            let Some(ask) = ask else { return };
            self.take(ask);
            self.say_shortcuts();
            // A crowd of questions must not hold up a deadline.
            if next.is_some_and(|at| at <= Instant::now()) {
                self.time_is_up();
            }
        }
    }

    fn say(&self, id: &str, text: &str) {
        self.shared.log.line(&format!("{id}: {text}"));
    }

    /// The same again reaches nobody.
    fn say_shortcuts(&self) {
        self.shared.shortcuts(&self.shortcuts.all());
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Shortcut(i, reply) => reply.finish(match self.shortcuts.choose(&i.module, &i.shortcut, i.keys.as_deref()) {
                Ok(()) => {
                    // Before the answer, so that whoever asked finds it done.
                    self.say_shortcuts();
                    Outcome::ok(serde_json::Value::Null)
                }
                Err(ChooseError::Unknown) => Outcome::failed("no_shortcut", "There is no such shortcut."),
                Err(ChooseError::Unfit(why)) => Outcome::failed("bad_input", format!("These keys cannot be used: {why}.")),
                Err(ChooseError::Io(e)) => Outcome::failed("disk", format!("It could not be written: {e}")),
            }),
            Ask::Press(i, reply) => {
                let press = self.shortcuts.press(&i.module, &i.shortcut);
                reply.finish(match press.map(|p| self.shared.press(p)) {
                    Some(_) => Outcome::ok(serde_json::Value::Null),
                    None => Outcome::failed("no_shortcut", "There is no such shortcut, or it has no keys now."),
                });
            }
            Ask::Shortcuts(reply) => {
                self.shortcuts.retry();
                self.say_shortcuts();
                reply.finish(Outcome::ok(serde_json::Value::Null));
            }
            Ask::Pressed(number) => {
                if let Some(press) = self.shortcuts.pressed(number) {
                    self.shared.press(press);
                }
            }
            Ask::Begin => self.start_wanted(),
            Ask::On(id, reply) => self.switch_on(id, reply),
            Ask::Off(id, reply) => self.switch_off(id, reply),
            Ask::Scan(reply) => {
                self.scan();
                if self.quitting.is_none() {
                    self.start_wanted();
                }
                reply.finish(serde_json::to_value(self.shared.modules()).map_or_else(|e| Outcome::failed("internal", e.to_string()), Outcome::ok));
            }
            Ask::Quit(reply) => {
                self.quitting.get_or_insert_default().extend(reply);
                for id in self.modules.keys().cloned().collect::<Vec<_>>() {
                    self.stop(&id, StopReason::Shutdown);
                }
            }
            Ask::Hello { module, run } => {
                let Some(r) = self.current(&module, run) else { return };
                if r.asked {
                    // It was asked to end before it could be told.
                    let left = r.deadline.map_or(Duration::ZERO, |d| d.saturating_duration_since(Instant::now()));
                    let reason = if self.quitting.is_some() { StopReason::Shutdown } else { StopReason::Off };
                    self.tell_stop(&module, reason, left);
                } else {
                    r.deadline = None;
                    let process = r.process;
                    self.shared.set_state(&module, ModuleState::On, None);
                    self.shortcuts.on(&module, process);
                    // Whoever waits for the module can count on its keys.
                    self.say_shortcuts();
                    self.say(&module, "on");
                    self.answer_on(&module);
                }
            }
            Ask::Left { module, run, why } => {
                let alone = self.times.alone;
                let Some(r) = self.current(&module, run).filter(|r| !r.asked) else { return };
                r.left = true;
                r.deadline = Some(Instant::now() + alone);
                // Without a reason the code it ends with says more.
                r.why = why.map(|w| format!("the connection broke: {w}"));
                let why = r.why.clone();
                self.shortcuts.rest(&module);
                self.shared.set_state(&module, ModuleState::Stopping, why);
            }
            Ask::Exited { module, run, code } => self.exited(&module, run, code),
            Ask::Log(line) => self.shared.log.line(&line),
        }
    }

    fn current(&mut self, id: &str, run: u64) -> Option<&mut Run> {
        self.modules.get_mut(id)?.run.as_mut().filter(|r| r.number == run)
    }

    // --- the folder ---

    fn folder(&self, id: &str) -> PathBuf {
        self.shared.home.module(id)
    }

    fn scan(&mut self) {
        let mut there: Vec<String> = Vec::new();
        for e in self.shared.home.modules().flat_map(std::fs::read_dir).flatten().flatten() {
            if let (true, Ok(name)) = (e.path().join(FILE).is_file(), e.file_name().into_string()) {
                there.push(name);
            }
        }
        // What runs keeps what it was started with, even if its folder is gone.
        let gone: Vec<String> = self.modules.iter().filter(|(id, m)| m.run.is_none() && !there.contains(id)).map(|(id, _)| id.clone()).collect();
        for id in gone {
            self.modules.remove(&id);
            self.shared.uninstall(&id);
            self.shortcuts.know(&id, None);
            self.say(&id, "removed");
        }
        there.sort();
        there.dedup();
        for id in there {
            self.read(&id);
        }
    }

    /// Reads the manifest of a module that does not run. Afterwards it is known, good or not.
    fn read(&mut self, id: &str) {
        if self.modules.get(id).is_some_and(|m| m.run.is_some()) {
            return;
        }
        let wanted = !self.memory.of(id).off;
        let found = look(&self.folder(id), id);
        let known = self.modules.contains_key(id);
        let m = self.modules.entry(id.into()).or_insert_with(|| Module { wanted, ..Module::default() });
        match found {
            Ok(manifest) => {
                let manifest = Arc::new(manifest);
                if m.manifest.as_ref() == Some(&manifest) {
                    return;
                }
                let first = m.manifest.replace(manifest.clone()).is_none();
                let why = if first { None } else { self.shared.status(id).and_then(|s| s.why) };
                self.shortcuts.know(id, Some(&manifest));
                self.shared.install(id, Some(manifest), why);
                if first && known {
                    // It was held for its manifest.
                    self.shared.set_state(id, ModuleState::Off, None);
                }
            }
            Err(why) => {
                m.manifest = None;
                m.retry = None;
                if self.shared.status(id).is_none_or(|s| s.why.as_ref() != Some(&why)) {
                    // The text can have words from the file in it, so it is for the bar and not for the log.
                    self.shared.log.line("a module folder has a manifest that cannot be used");
                }
                self.shortcuts.know(id, None);
                self.shared.install(id, None, Some(why));
            }
        }
    }

    // --- on and off ---

    /// Those that nobody has tried yet, or that were off for a reason that is gone.
    fn start_wanted(&mut self) {
        let off = |id: &str| self.shared.status(id).is_some_and(|s| s.state == ModuleState::Off);
        let all: Vec<String> = self.modules.iter().filter(|(id, m)| m.wanted && m.manifest.is_some() && m.run.is_none() && off(id)).map(|(id, _)| id.clone()).collect();
        self.shortcuts.want(&all);
        all.iter().for_each(|id| self.start(id));
    }

    fn switch_on(&mut self, id: String, reply: Reply) {
        if self.quitting.is_some() {
            return reply.finish(Outcome::unavailable("Core is ending."));
        }
        // The name came from outside; as a folder it must not lead anywhere else.
        let plain = id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if self.modules.contains_key(&id) || plain && self.folder(&id).join(FILE).is_file() {
            self.read(&id);
        }
        if !self.modules.contains_key(&id) {
            return reply.finish(Outcome::failed("no_module", "There is no such module."));
        }
        let written = self.memory.change(&id, |r| r.off = false);
        if written.is_err() {
            self.say(&id, "that it is on could not be written down");
        }
        if let Some(m) = self.modules.get_mut(&id) {
            m.wanted = true;
            m.on.push(Switched { reply, written });
        }
        let m = &self.modules[&id];
        match &m.run {
            Some(r) if r.asked || r.left => {} // Started again once it has ended.
            Some(_) if self.shared.status(&id).is_some_and(|s| s.state == ModuleState::On) => self.answer_on(&id),
            Some(_) => {}
            None => {
                if let Some(m) = self.modules.get_mut(&id) {
                    m.fails = 0;
                }
                self.start(&id);
            }
        }
    }

    fn switch_off(&mut self, id: String, reply: Reply) {
        if !self.modules.contains_key(&id) {
            return reply.finish(Outcome::failed("no_module", "There is no such module."));
        }
        let written = self.memory.change(&id, |r| r.off = true);
        if written.is_err() {
            self.say(&id, "that it is off could not be written down");
        }
        if let Some(m) = self.modules.get_mut(&id) {
            m.wanted = false;
            m.off.push(Switched { reply, written });
        }
        self.stop(&id, StopReason::Off);
    }

    fn answer_on(&mut self, id: &str) {
        let Some(m) = self.modules.get_mut(id) else { return };
        let status = self.shared.status(id);
        let good = status.as_ref().is_some_and(|s| s.state == ModuleState::On);
        for s in m.on.drain(..) {
            match (&status, good) {
                (Some(now), true) => s.done(serde_json::to_value(now).unwrap_or_default()),
                (now, _) => s.reply.finish(Outcome::failed("not_started", now.as_ref().and_then(|s| s.why.clone()).unwrap_or_else(|| "It was switched off.".into()))),
            }
        }
    }

    fn hold(&mut self, id: &str, why: String) {
        self.shortcuts.unwant(id);
        self.shared.set_state(id, ModuleState::Held, Some(why));
        self.say(id, "held");
        self.answer_on(id);
    }

    fn start(&mut self, id: &str) {
        let Some(m) = self.modules.get_mut(id) else { return };
        m.retry = None;
        // Trying again would not change any of the first ones.
        let Some(manifest) = m.manifest.clone() else {
            return self.answer_on(id);
        };
        let written = self.memory.of(id).data_version;
        if manifest.data_version < written {
            return self.hold(id, format!("a newer version has written its data (version {written}, and this one reads {})", manifest.data_version));
        }
        let data = self.shared.home.data(id);
        // Before it runs: afterwards could be too late.
        let ready = std::fs::create_dir_all(&data).and_then(|()| self.memory.change(id, |r| r.data_version = manifest.data_version)).and_then(|()| Token::random());
        let token = match ready {
            Ok(t) => t,
            Err(e) => return self.hold(id, format!("its data folder cannot be used: {e}")),
        };

        self.shortcuts.want(&[id.to_owned()]);
        self.runs += 1;
        let number = self.runs;
        self.shared.expect(token.clone(), id, number);
        self.shared.set_state(id, ModuleState::Starting, None);
        let folder = self.folder(id);
        let launch = Launch { module: id.into(), token, pipe: self.pipe.clone(), data: data.to_string_lossy().into_owned() };
        let started = process::start(&folder.join(&manifest.program), &self.shared.home.workplace(&folder), Some(&launch)).and_then(|(mut child, job)| {
            let (tell, module, process) = (self.tell.clone(), id.to_owned(), child.id());
            let wait = move || {
                let code = child.wait().ok().and_then(|s| s.code());
                let _ = tell.send(Ask::Exited { module, run: number, code });
            };
            // If that fails, the job goes, and the process with it.
            std::thread::Builder::new().name("mantel module".into()).spawn(wait).map(|_| (job, process))
        });
        match started {
            Ok((job, process)) => {
                let now = Instant::now();
                if let Some(m) = self.modules.get_mut(id) {
                    m.run = Some(Run { number, process, job, started: now, deadline: Some(now + self.times.hello), asked: false, left: false, why: None });
                }
            }
            Err(e) => {
                self.shared.forget_token(id, number);
                self.failed(id, format!("it could not be started: {e}"), Duration::ZERO);
            }
        }
    }

    fn tell_stop(&self, id: &str, reason: StopReason, within: Duration) {
        if let Some(c) = self.shared.connection(id) {
            c.stop(Stop { reason, within_ms: within.as_millis() as u64 });
        }
    }

    fn stop(&mut self, id: &str, reason: StopReason) {
        let Some(m) = self.modules.get_mut(id) else { return };
        m.retry = None;
        match &mut m.run {
            None => self.at_rest(id),
            Some(r) if r.asked => {}
            Some(r) => {
                r.asked = true;
                r.deadline = Some(Instant::now() + self.times.stop);
                self.shortcuts.rest(id);
                self.shared.set_state(id, ModuleState::Stopping, None);
                // One that has not said hello yet is told when it does.
                self.tell_stop(id, reason, self.times.stop);
                self.answer_on(id);
            }
        }
    }

    /// Nothing of it runs, and nobody wants it to.
    fn at_rest(&mut self, id: &str) {
        self.shortcuts.unwant(id);
        if self.shared.status(id).is_some_and(|s| s.state != ModuleState::Off) && self.modules.get(id).is_some_and(|m| m.manifest.is_some()) {
            self.shared.set_state(id, ModuleState::Off, None);
            self.say(id, "off");
        }
        self.answer_on(id);
        if let Some(m) = self.modules.get_mut(id) {
            m.off.drain(..).for_each(|s| s.done(serde_json::Value::Null));
        }
    }

    // --- the end of a process ---

    fn time_is_up(&mut self) {
        let now = Instant::now();
        for id in self.modules.keys().cloned().collect::<Vec<_>>() {
            let Some(m) = self.modules.get_mut(&id) else { continue };
            if m.retry.is_some_and(|at| at <= now) {
                // Other files may be there since it was started.
                self.read(&id);
                self.start(&id);
            } else if let Some(r) = m.run.as_mut().filter(|r| r.deadline.is_some_and(|d| d <= now)) {
                r.deadline = None;
                if !r.asked {
                    let late = if r.left { "it hung up and did not end" } else { "it did not say hello in time" };
                    r.why.get_or_insert_with(|| late.into());
                }
                r.job.end();
                self.say(&id, "did not do in time what it had to, and is ended");
            }
        }
    }

    fn exited(&mut self, id: &str, run: u64, code: Option<i32>) {
        if self.current(id, run).is_none() {
            return;
        }
        self.shared.forget_token(id, run);
        // Before anybody hears that it is off.
        self.shared.let_go(id);
        self.shortcuts.rest(id);
        let Some(m) = self.modules.get_mut(id) else { return };
        let Some(r) = m.run.take() else { return };
        // What it has started and left behind.
        r.job.end();
        if !r.asked {
            let code = match code {
                Some(c) if (0..1000).contains(&c) => format!("code {c}"),
                Some(c) => format!("code 0x{c:08X}"),
                None => "no code".into(),
            };
            let why = r.why.unwrap_or_else(|| format!("it ended by itself with {code}"));
            return self.failed(id, why, r.started.elapsed());
        }
        if m.wanted && self.quitting.is_none() {
            // Switched on again meanwhile.
            m.off.drain(..).for_each(|s| s.done(serde_json::Value::Null));
            self.shared.set_state(id, ModuleState::Off, None);
            self.read(id);
            self.start(id);
        } else {
            self.at_rest(id);
        }
    }

    fn failed(&mut self, id: &str, why: String, ran: Duration) {
        let Some(m) = self.modules.get_mut(id) else { return };
        if ran >= self.times.steady {
            m.fails = 0;
        }
        m.fails += 1;
        self.shared.log.line(&format!("{id}: failed, {} in a row: {why}", m.fails));
        match self.times.waits.get(m.fails as usize - 1) {
            Some(wait) => {
                m.retry = Some(Instant::now() + *wait);
                self.shared.set_state(id, ModuleState::Failed, Some(why));
                self.answer_on(id);
            }
            None => self.hold(id, why),
        }
    }
}
